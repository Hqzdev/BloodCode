//! macOS updates share the release key and busy-service check with the Windows host.
//! Only archives signed for this exact target are eligible. Never elevate privileges.
use super::*;
use std::{ffi::CString, os::unix::ffi::OsStrExt, time::Instant};

pub(super) struct Process(i32);
impl Process {
    pub(super) fn open(pid: u32, expected: &Path) -> Result<Self> {
        let pid = i32::try_from(pid)?;
        ensure!(pid > 1, "Invalid PID");
        let mut buf = [0u8; 4096];
        // SAFETY: proc_pidpath writes at most the supplied number of bytes.
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        ensure!(n > 0, "BloodCode process unavailable");
        let path = std::ffi::CStr::from_bytes_until_nul(&buf)?;
        ensure!(
            Path::new(std::ffi::OsStr::from_bytes(path.to_bytes())).canonicalize()?
                == expected.canonicalize()?,
            "Different BloodCode installation"
        );
        Ok(Self(pid))
    }
    pub(super) fn wait(&self, ms: u32) -> Result<()> {
        let start = Instant::now();
        loop {
            // SAFETY: signal zero only probes for existence.
            if unsafe { libc::kill(self.0, 0) } != 0
                && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
            {
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_millis(ms.into()),
                "BloodCode is still running"
            );
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

fn exchange(old: &Path, new: &Path) -> Result<()> {
    let a = CString::new(old.as_os_str().as_bytes())?;
    let b = CString::new(new.as_os_str().as_bytes())?;
    // SAFETY: both names are NUL-terminated, valid for this call, on the same volume.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
fn relaunch(app: &Path) -> Result<()> {
    ensure!(
        Command::new("/usr/bin/open")
            .arg("-n")
            .arg(app)
            .status()?
            .success(),
        "Could not reopen BloodCode"
    );
    Ok(())
}
fn verify_app(app: &Path, m: &Manifest) -> Result<()> {
    ensure!(app.is_dir() && !app.is_symlink(), "Missing application");
    for name in [
        "MacOS/BloodCode",
        "MacOS/bloodcode-server",
        "Helpers/bloodcode",
    ] {
        let path = app.join("Contents").join(name);
        ensure!(
            path.is_file()
                && !path.is_symlink()
                && path.canonicalize()?.starts_with(app.canonicalize()?),
            "Missing or invalid executable"
        );
    }
    let plist = app.join("Contents/Info.plist");
    for (k, v) in [
        ("CFBundleIdentifier", "dev.bloodcode.desktop"),
        ("CFBundleShortVersionString", m.version.as_str()),
    ] {
        let out = Command::new("/usr/bin/plutil")
            .args(["-extract", k, "raw", "-o", "-"])
            .arg(&plist)
            .output()?;
        ensure!(
            out.status.success() && std::str::from_utf8(&out.stdout)?.trim() == v,
            "Unexpected bundle identity or version"
        );
    }
    ensure!(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app)
            .status()?
            .success(),
        "Invalid application signature"
    );
    Ok(())
}
fn apply(root: &Path, cache: &Path, m: &Manifest, pid: u32) -> Result<()> {
    let app = root
        .parent()
        .and_then(Path::parent)
        .context("Missing bundle")?;
    ensure!(
        app.file_name().is_some_and(|name| name == "BloodCode.app")
            && root == app.join("Contents/MacOS"),
        "Use a writable Applications folder"
    );
    let gui = Process::open(pid, &root.join("BloodCode"))?;
    service(root, false)?;
    let tmp = tempfile::Builder::new()
        .prefix(".bloodcode-update-")
        .tempdir_in(app.parent().context("Applications directory")?)?;
    let staged = tmp.path().join("BloodCode.app");
    let archive = tmp.path().join("release.zip");
    fs::copy(m.archive(cache), &archive)?;
    m.verify(&mut File::open(&archive)?)?;
    ensure!(
        Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(&archive)
            .arg(tmp.path())
            .status()?
            .success(),
        "Cannot unpack update"
    );
    verify_app(&staged, m)?;
    println!("prepared");
    io::stdout().flush()?;
    gui.wait(60000)?;
    let result = (|| -> Result<()> {
        service(root, true)?;
        exchange(app, &staged)?;
        if let Err(e) = relaunch(app) {
            if let Err(failure) = exchange(app, &staged) {
                let backup = tmp.keep();
                bail!(
                    "Rollback failed ({failure}). Previous app at {}",
                    backup.display()
                );
            }
            return Err(e);
        }
        Ok(())
    })();
    if let Err(e) = &result {
        let _ = fs::write(cache.join("last-error"), e.to_string());
        let _ = relaunch(app);
    }
    result
}
pub fn run(args: &[String]) -> Result<()> {
    let exe = env::current_exe()?;
    let root = exe.parent().context("Missing MacOS directory")?;
    let cache = profile_root()?.join("cache/bloodcode-updates-macOS-arm64");
    platform::private_dir(&cache)?;
    let reply = match args {
        [op] if op == "check" => {
            if let Ok(error) = fs::read_to_string(cache.join("last-error")) {
                let _ = fs::remove_file(cache.join("last-error"));
                bail!("Update failed. {error}");
            }
            check(&cache)?
        }
        [op, v, rest @ ..] => {
            ensure!(version(v)? > version(CURRENT)?, "Expected a newer version");
            let m = Manifest::parse(
                &bounded(File::open(cache.join(format!("{v}.json")))?, 65536)?,
                v,
            )?;
            match (op.as_str(), rest) {
                ("stage", []) => {
                    m.download(&cache)?;
                    "ready".into()
                }
                ("handoff", [pid]) => {
                    let mut child = Command::new(&exe)
                        .args(["--bloodcode-update", "apply", v, pid])
                        .stdin(Stdio::null())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .spawn()?;
                    let mut line = String::new();
                    BufReader::new(child.stdout.take().context("Missing update pipe")?)
                        .read_line(&mut line)?;
                    ensure!(
                        line.trim() == "prepared",
                        "Close active tasks and terminals, then check the bundle and folder permissions"
                    );
                    "accepted".into()
                }
                ("apply", [pid]) => return apply(root, &cache, &m, pid.parse()?),
                _ => bail!("Invalid update operation"),
            }
        }
        _ => bail!("Invalid update request"),
    };
    println!("{reply}");
    Ok(())
}
