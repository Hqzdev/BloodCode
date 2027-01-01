//! The local BloodCode bundle does not adopt a globally installed OpenCode service.
#[path = "../../../../blood-macos/bridge.rs"]
mod blood;
use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    process::{Command, Stdio},
};

pub fn start() -> Result<(), String> {
    let root = blood::profile()?;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&root)
        .map_err(|e| e.to_string())?;
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let server = exe.with_file_name("bloodcode-server");
    if !server.is_file() {
        return Err("Missing BloodCode service".into());
    }
    let mut paths = vec![
        exe.parent()
            .ok_or("Missing application directory")?
            .join("../Helpers"),
    ];
    paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    for bin in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ] {
        if !paths.iter().any(|path| path == std::path::Path::new(bin)) {
            paths.push(bin.into());
        }
    }
    let path = env::join_paths(paths).map_err(|e| e.to_string())?;
    // SAFETY: main calls this before starting workers or initializing Rune.
    unsafe {
        env::set_var("PATH", path);
        env::set_var("OPENCODE_NATIVE_PROFILE", &root);
        env::set_var("RUNE_DIRS_ROOT", root.join("rune"));
        for dir in ["state", "config", "data", "cache"] {
            env::set_var(format!("XDG_{}_HOME", dir.to_uppercase()), root.join(dir));
        }
        env::set_var("OPENCODE_DISABLE_TELEMETRY", "1");
    }
    let local = env::args_os()
        .skip(1)
        .all(|a| a == "--live" || a.to_string_lossy().starts_with("-psn_"));
    let plan = blood::boot(&root, local);
    if plan & 4 == 0 {
        return Err("BloodCode startup failed".into());
    }
    if plan & 1 != 0 {
        let restore = Command::new(&server)
            .args(["--bloodcode-profile", "restore"])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if !restore.status.success() {
            return Err(String::from_utf8_lossy(&restore.stderr).into_owned());
        }
    }
    if plan & 2 != 0 {
        let _ = std::thread::Builder::new()
            .name("native-service-launch".into())
            .spawn(move || {
                let _ = Command::new(server)
                    .args(["serve", "--service"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            });
    }
    Ok(())
}
