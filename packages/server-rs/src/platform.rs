use super::*;

pub fn support() -> Result<PathBuf> {
    #[cfg(windows)]
    return Ok(PathBuf::from(
        env::var_os("LOCALAPPDATA").context("No LOCALAPPDATA")?,
    ));
    #[cfg(not(windows))]
    Ok(PathBuf::from(env::var_os("HOME").context("No HOME")?).join("Library/Application Support"))
}

pub fn private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        let meta = fs::symlink_metadata(path)?;
        ensure!(
            meta.is_dir() && !meta.is_symlink(),
            "Expected a private directory"
        );
        if meta.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    #[cfg(windows)]
    fs::create_dir_all(path)?;
    Ok(())
}

#[cfg(windows)]
pub fn shell() -> String {
    "powershell.exe".into()
}
#[cfg(target_os = "macos")]
pub fn shell() -> String {
    static SHELL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SHELL
        .get_or_init(|| {
            use std::os::unix::fs::PermissionsExt;
            let value = env::var("SHELL").unwrap_or_default();
            let ok = Path::new(&value)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
            blood::request(&["shell", &value, if ok { "1" } else { "0" }])
                .unwrap_or_else(|_| "/bin/zsh".into())
        })
        .clone()
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn shell() -> String {
    "/bin/sh".into()
}

pub fn shells() -> V {
    #[cfg(windows)]
    return json!([{"name":"Windows PowerShell","path":env::var("SystemRoot").unwrap_or_else(|_|"C:\\Windows".to_owned())+"\\System32\\WindowsPowerShell\\v1.0\\powershell.exe","acceptable":true}]);
    #[cfg(unix)]
    {
        let mut paths = vec![shell()];
        for line in fs::read_to_string("/etc/shells")
            .unwrap_or_default()
            .lines()
            .map(str::trim)
        {
            if line.starts_with('/')
                && Path::new(line).is_file()
                && !paths.iter().any(|p| p == line)
            {
                paths.push(line.into())
            }
        }
        V::Array(paths.into_iter().map(|path|json!({"name":Path::new(&path).file_name().unwrap_or_default().to_string_lossy(),"path":path,"acceptable":true})).collect())
    }
}

pub fn command(exe: &str, command: &str, utf8: bool) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(exe);
    #[cfg(windows)]
    {
        let script = if utf8 {
            format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8\n{command}")
        } else {
            command.into()
        };
        cmd.creation_flags(0x08000000)
            .args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    }
    #[cfg(unix)]
    {
        let _ = utf8;
        cmd.args(["-c", command]);
    }
    cmd
}
