//! Signed, portable releases. Invoked by Rune in a short-lived child.
//! No updater HTTP endpoint, shell commands, remote paths or executable scripts.
use super::*;
use reqwest::blocking::Client;
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::os::windows::{
    ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle, process::CommandExt,
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek},
    process::{Command, Stdio},
};
#[cfg(windows)]
use std::fs::OpenOptions;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        QueryFullProcessImageNameW, WaitForSingleObject,
    },
};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/Hqzdev/BloodCode/releases/latest";
const DOWNLOAD: &str = "https://github.com/Hqzdev/BloodCode/releases/download";
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::Process;
#[cfg(target_os = "macos")]
pub use macos::run;
#[cfg(target_os = "macos")]
const SERVER: &str = "bloodcode-server";
#[cfg(target_os = "macos")]
const TARGET: &str = "macOS-arm64";
#[cfg(windows)]
const TARGET: &str = "Windows-x64";
#[cfg(windows)]
const SERVER: &str = "bloodcode-server.exe";
#[cfg(windows)]
const DESKTOP: &str = "BloodCode.exe";
#[cfg(windows)]
const STAMP: &str = "bloodcode-server.version";
#[cfg(windows)]
const FILES: &str = include_str!("../scripts/windows-files.txt");

fn version(s: &str) -> Result<[u32; 3]> {
    let mut parts = s.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let p = parts.next().context("Invalid version")?;
        *n = p.parse()?;
        ensure!(n.to_string() == p, "Invalid version");
    }
    ensure!(parts.next().is_none(), "Invalid version");
    Ok(out)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: String,
    size: u64,
    sha256: String,
    signature: String,
}

impl Manifest {
    fn parse(bytes: &[u8], expected: &str) -> Result<Self> {
        let m: Self = serde_json::from_slice(bytes)?;
        ensure!(
            m.version == expected && version(expected)? > version(CURRENT)?,
            "Expected a newer release"
        );
        ensure!(
            (1..=300 * 1024 * 1024).contains(&m.size)
                && m.sha256.len() == 64
                && m.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid update metadata"
        );
        let msg = format!(
            "BloodCode-{TARGET}\n{}\n{}\n{}\n",
            m.version, m.size, m.sha256
        );
        UnparsedPublicKey::new(
            &RSA_PKCS1_2048_8192_SHA256,
            include_bytes!("update-key.der"),
        )
        .verify(msg.as_bytes(), &STANDARD.decode(&m.signature)?)
        .map_err(|_| anyhow::anyhow!("Invalid BloodCode release signature"))?;
        Ok(m)
    }
    fn archive(&self, cache: &Path) -> PathBuf {
        cache.join(format!("{}.zip", self.version))
    }
    fn verify(&self, file: &mut File) -> Result<()> {
        ensure!(file.metadata()?.len() == self.size, "Incomplete update");
        file.rewind()?;
        let mut sha = Sha256::new();
        io::copy(&mut *file, &mut sha)?;
        ensure!(
            format!("{:x}", sha.finalize()) == self.sha256,
            "Update SHA-256 mismatch"
        );
        file.rewind()?;
        Ok(())
    }
    fn download(&self, cache: &Path) -> Result<()> {
        let path = self.archive(cache);
        if let Ok(mut f) = File::open(&path)
            && self.verify(&mut f).is_ok()
        {
            return Ok(());
        }
        let v = &self.version;
        let mut response = github(900)?
            .get(format!(
                "{DOWNLOAD}/v{v}-native/BloodCode-{v}-native-{TARGET}.zip"
            ))
            .send()?
            .error_for_status()?
            .take(self.size + 1);
        let mut tmp = tempfile::NamedTempFile::new_in(cache)?;
        let mut buf = vec![0; 128 * 1024];
        let mut done = 0u64;
        let mut last = 0;
        loop {
            let n = response.read(&mut buf)?;
            if n == 0 {
                break;
            }
            done += n as u64;
            ensure!(done <= self.size, "Oversized update");
            tmp.write_all(&buf[..n])?;
            if done - last >= 1024 * 1024 || done == self.size {
                println!("progress {done} {}", self.size);
                last = done;
            }
        }
        println!("verify");
        tmp.as_file().sync_all()?;
        self.verify(tmp.as_file_mut())?;
        tmp.persist(path)?;
        Ok(())
    }
    #[cfg(windows)]
    fn extract(&self, cache: &Path, dest: &Path) -> Result<()> {
        // Keep the verified handle open without write/delete sharing through extraction.
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(self.archive(cache))?;
        self.verify(&mut file)?;
        let mut zip = zip::ZipArchive::new(file)?;
        let mut expected = FILES.lines().collect::<std::collections::HashSet<_>>();
        ensure!(zip.len() == expected.len(), "Unexpected file count");
        let mut remaining = 768 * 1024 * 1024u64;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            ensure!(
                entry.is_file() && !entry.is_symlink() && expected.remove(entry.name()),
                "Invalid update entry"
            );
            let size = entry.size();
            remaining = remaining.checked_sub(size).context("Update too large")?;
            let mut out = File::create_new(dest.join(entry.name()))?;
            ensure!(
                io::copy(&mut (&mut entry).take(size + 1), &mut out)? == size,
                "Damaged ZIP entry"
            );
            out.sync_all()?;
        }
        ensure!(
            fs::read_to_string(dest.join(STAMP))?.trim() == format!("{}-native", self.version),
            "Wrong update version"
        );
        Ok(())
    }
}

fn github(seconds: u64) -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(seconds))
        .user_agent(format!("BloodCode/{CURRENT}"))
        .build()?)
}

fn bounded(reader: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Oversized metadata");
    Ok(bytes)
}

fn check(cache: &Path) -> Result<String> {
    let client = github(25)?;
    let bytes = bounded(client.get(LATEST).send()?.error_for_status()?, 1024 * 1024)?;
    let release: V = serde_json::from_slice(&bytes)?;
    ensure!(
        release["draft"] == false && release["prerelease"] == false,
        "Not a stable release"
    );
    let v = release["tag_name"]
        .as_str()
        .and_then(|s| s.strip_prefix('v'))
        .and_then(|s| s.strip_suffix("-native"))
        .context("Unexpected GitHub release tag")?;
    if version(v)? <= version(CURRENT)? {
        return Ok("current".into());
    }
    let name = if cfg!(windows) {
        "BloodCode-update.json"
    } else {
        "BloodCode-macOS-arm64-update.json"
    };
    if cfg!(target_os = "macos")
        && !release["assets"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["name"] == name))
    {
        return Ok("current".into());
    }
    let url = format!("{DOWNLOAD}/v{v}-native/{name}");
    let bytes = bounded(client.get(url).send()?.error_for_status()?, 65536)?;
    Manifest::parse(&bytes, v)?;
    let mut tmp = tempfile::NamedTempFile::new_in(cache)?;
    tmp.write_all(&bytes)?;
    tmp.persist(cache.join(format!("{v}.json")))?;
    Ok(format!("update {v}"))
}

#[cfg(windows)]
struct Process(HANDLE);
#[cfg(windows)]
impl Process {
    fn open(pid: u32, expected: &Path) -> Result<Self> {
        // SAFETY: query-only handle owned by Process. No termination rights.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        ensure!(!handle.is_null(), "BloodCode process unavailable");
        let process = Process(handle);
        let mut buf = vec![0u16; 32768];
        let mut n = buf.len() as u32;
        // SAFETY: buf has n writable UTF-16 units and the handle remains live.
        ensure!(
            unsafe { QueryFullProcessImageNameW(process.0, 0, buf.as_mut_ptr(), &mut n) } != 0,
            "Cannot check running application"
        );
        let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize]));
        ensure!(
            path.canonicalize()? == expected.canonicalize()?,
            "Another BloodCode installation is running"
        );
        Ok(process)
    }
    fn wait(&self, ms: u32) -> Result<()> {
        // SAFETY: handle is valid until drop.
        ensure!(
            unsafe { WaitForSingleObject(self.0, ms) } == WAIT_OBJECT_0,
            "BloodCode is still in use"
        );
        Ok(())
    }
}
#[cfg(windows)]
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: close the sole owned handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn service(root: &Path, stop: bool) -> Result<()> {
    let path = profile_root()?.join("state/opencode/service.json");
    if !path.try_exists()? {
        return Ok(());
    }
    let reg: V = serde_json::from_slice(&fs::read(path)?)?;
    let pid = u32::try_from(reg["pid"].as_u64().context("Missing PID")?)?;
    let process = Process::open(pid, &root.join(SERVER))?;
    let url = reg["url"].as_str().context("Missing service URL")?;
    let port: u16 = url
        .strip_prefix("http://127.0.0.1:")
        .context("Expected loopback")?
        .parse()?;
    let base = format!("http://127.0.0.1:{port}/api");
    let password = reg["password"]
        .as_str()
        .context("Missing service password")?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()?;
    let send = |req: reqwest::blocking::RequestBuilder| -> Result<_> {
        let r = req.basic_auth("opencode", Some(password)).send()?;
        ensure!(
            r.status().as_u16() != 409,
            "Завершите задачи и закройте терминалы BloodCode перед обновлением"
        );
        ensure!(r.status().is_success(), "Local service refused the update");
        Ok(r)
    };
    let info: V = send(client.get(format!("{base}/info?update=1")))?.json()?;
    ensure!(
        info["pid"] == pid
            && info["product"] == "BloodCode"
            && reg["version"] == VERSION
            && info["version"] == VERSION,
        "Mismatched local service"
    );
    if stop {
        send(client.post(format!("{base}/dispose?update=1")))?;
        process.wait(15000)?;
    }
    Ok(())
}

#[cfg(windows)]
fn command(path: &Path) -> Command {
    let mut c = Command::new(path);
    c.creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

#[cfg(windows)]
fn handoff(root: &Path, v: &str, pid: &str) -> Result<()> {
    let dir = tempfile::Builder::new()
        .prefix(".bloodcode-update-")
        .tempdir_in(root)
        .context("Для обновления нужна запись в папку BloodCode")?;
    let helper = dir.path().join("install.exe");
    fs::copy(env::current_exe()?, &helper)?;
    let mut child = command(&helper)
        .args(["--bloodcode-update", "apply", v, pid])
        .current_dir(root)
        .stdout(Stdio::piped())
        .spawn()?;
    let mut response = String::new();
    BufReader::new(child.stdout.take().context("Missing installer channel")?)
        .read_line(&mut response)?;
    if response.trim() != "accepted" {
        let _ = child.wait();
        bail!(
            "{}",
            response
                .trim()
                .strip_prefix("error ")
                .unwrap_or("Installer could not start")
        );
    }
    // The detached installer owns this directory until the next launch.
    let _ = dir.keep();
    Ok(())
}

#[cfg(windows)]
fn launch(root: &Path) -> Result<()> {
    command(&root.join(DESKTOP))
        .current_dir(root)
        .arg("--live")
        .spawn()?;
    Ok(())
}

#[cfg(windows)]
fn swap(root: &Path, fresh: &Path, backup: &Path) -> Result<()> {
    let mut saved = Vec::new();
    let mut installed = Vec::new();
    let result = (|| -> Result<()> {
        for name in FILES.lines() {
            let old = root.join(name);
            if old.try_exists()? {
                ensure!(
                    old.is_file() && !old.is_symlink(),
                    "Unexpected installation entry"
                );
                fs::rename(&old, backup.join(name))?;
                saved.push(name);
            }
            fs::rename(fresh.join(name), &old)?;
            installed.push(name);
        }
        launch(root)
    })();
    if let Err(err) = result {
        let mut restored = true;
        for name in installed.into_iter().rev() {
            restored &= fs::rename(root.join(name), fresh.join(name)).is_ok();
        }
        for name in saved.into_iter().rev() {
            restored &= fs::rename(backup.join(name), root.join(name)).is_ok();
        }
        ensure!(restored, "Recovery files in {}", backup.display());
        return Err(err);
    }
    Ok(())
}

#[cfg(windows)]
fn apply(dir: &Path, m: &Manifest, cache: &Path, pid: u32) -> Result<()> {
    ensure!(
        dir.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with(".bloodcode-update-")),
        "Bad installer path"
    );
    let root = dir.parent().context("Missing installation")?;
    let gui = Process::open(pid, &root.join(DESKTOP))?;
    // One installer per installation, even with multiple profiles.
    let _lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(root.join(".bloodcode-update.lock"))
        .context("Update already in progress")?;
    let check_version = || -> Result<()> {
        ensure!(
            fs::read_to_string(root.join(STAMP))?.trim() == VERSION,
            "Installation version changed"
        );
        Ok(())
    };
    check_version()?;
    let fresh = tempfile::Builder::new().prefix("new-").tempdir_in(dir)?;
    let backup = tempfile::Builder::new().prefix("backup-").tempdir_in(dir)?;
    m.extract(cache, fresh.path())?;
    service(root, false)?;
    fs::write(
        cache.join("installer"),
        dir.file_name().unwrap().to_string_lossy().as_bytes(),
    )?;
    println!("accepted");
    io::stdout().flush()?;
    // Do not replace running images or forcibly terminate another window.
    if gui.wait(90000).is_err() {
        fs::write(
            cache.join("last-error"),
            "BloodCode is still running. Close other windows and retry.",
        )?;
        return Ok(());
    }
    let result = (|| -> Result<()> {
        check_version()?;
        service(root, true)?;
        for file in [DESKTOP, SERVER] {
            let mut tries = 0;
            while OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(root.join(file))
                .is_err()
            {
                ensure!(
                    tries < 100,
                    "Close other BloodCode profiles before installing"
                );
                std::thread::sleep(Duration::from_millis(100));
                tries += 1;
            }
        }
        swap(root, fresh.path(), backup.path())
    })();
    if let Err(e) = result {
        if !backup
            .path()
            .read_dir()
            .is_ok_and(|mut d| d.next().is_none())
        {
            let _ = backup.keep();
        }
        let _ = fs::write(cache.join("last-error"), e.to_string());
        let _ = launch(root);
    } else {
        let _ = fs::remove_file(m.archive(cache));
        let _ = fs::remove_file(cache.join(format!("{}.json", m.version)));
    }
    Ok(())
}

#[cfg(windows)]
fn cleanup(root: &Path, cache: &Path) {
    if let Ok(name) = fs::read_to_string(cache.join("installer"))
        && let Some(id) = name.strip_prefix(".bloodcode-update-")
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        let dir = root.join(name);
        if !dir.is_symlink() && fs::remove_file(dir.join("install.exe")).is_ok() {
            let _ = fs::remove_dir(dir); // Never recursively delete recovery data.
            let _ = fs::remove_file(cache.join("installer"));
        }
    }
}

#[cfg(windows)]
pub fn run(args: &[String]) -> Result<()> {
    // Redirection alone still lets Windows inherit copies of the parent's pipes.
    // Rune reads to EOF before quitting, while the installer waits for Rune to quit.
    for handle in [
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
        io::stdin().as_raw_handle(),
    ] {
        if !handle.is_null() && handle != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            // SAFETY: standard streams stay open. Only clear the inheritance flag.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0
                && handle == io::stdout().as_raw_handle()
                && args.first().is_some_and(|a| a == "handoff")
            {
                return Err(io::Error::last_os_error().into());
            }
        }
    }
    let exe = env::current_exe()?;
    let root = exe.parent().context("Missing application directory")?;
    let cache = profile_root()?.join("cache/bloodcode-updates");
    fs::create_dir_all(&cache)?;
    let reply = match args {
        [op] if op == "check" => {
            cleanup(root, &cache);
            if let Ok(err) = fs::read_to_string(cache.join("last-error")) {
                let _ = fs::remove_file(cache.join("last-error"));
                bail!("Update failed: {err}");
            }
            check(&cache)?
        }
        [op, v, rest @ ..] => {
            ensure!(version(v)? > version(CURRENT)?, "Expected a newer release");
            let file =
                File::open(cache.join(format!("{v}.json"))).context("Check for updates again")?;
            let m = Manifest::parse(&bounded(file, 65536)?, v)?;
            match (op.as_str(), rest) {
                ("stage", []) => {
                    m.download(&cache)?;
                    "ready".into()
                }
                ("handoff", [pid]) => {
                    handoff(root, v, pid)?;
                    "accepted".into()
                }
                ("apply", [pid]) => return apply(root, &m, &cache, pid.parse()?),
                _ => bail!("Invalid update request"),
            }
        }
        _ => bail!("Invalid update request"),
    };
    let _ = fs::write(cache.join("status"), &reply);
    println!("{reply}");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_versions_are_canonical_and_numeric() {
        assert!(version("0.10.0").unwrap() > version("0.9.99").unwrap());
        for bad in [
            "v0.3.1",
            "0.3",
            "0.3.1/",
            "0.03.1",
            "+1.2.3",
            "0.3.0-beta",
            "0.3.0.0",
            "../0.3.1",
        ] {
            assert!(version(bad).is_err());
        }
    }
    #[test]
    fn rejects_untrusted_metadata_and_changed_bytes() -> Result<()> {
        let bytes = serde_json::to_vec(
            &json!({"version":"999.0.0","size":3,"sha256":"a".repeat(64),"signature":"AAAA"}),
        )?;
        assert!(Manifest::parse(&bytes, "999.0.0").is_err());
        let mut file = tempfile::tempfile()?;
        file.write_all(b"abc")?;
        let m = Manifest {
            version: "999.0.0".into(),
            size: 3,
            sha256: format!("{:x}", Sha256::digest(b"abc")),
            signature: String::new(),
        };
        m.verify(&mut file)?;
        file.write_all(b"x")?;
        assert!(m.verify(&mut file).is_err());
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn failed_swap_restores_originals_and_preserves_extras() -> Result<()> {
        let app = tempfile::tempdir()?;
        let fresh = tempfile::tempdir_in(app.path())?;
        let backup = tempfile::tempdir_in(app.path())?;
        fs::write(app.path().join("personal.txt"), "keep")?;
        for name in FILES.lines() {
            fs::write(app.path().join(name), "old")?;
            if name != DESKTOP {
                fs::write(fresh.path().join(name), "new")?;
            }
        }
        assert!(swap(app.path(), fresh.path(), backup.path()).is_err());
        for name in FILES.lines() {
            assert_eq!(fs::read_to_string(app.path().join(name))?, "old");
        }
        assert_eq!(fs::read_to_string(app.path().join("personal.txt"))?, "keep");
        Ok(())
    }
}
