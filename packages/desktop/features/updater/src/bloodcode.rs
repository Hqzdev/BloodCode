//! Portable Windows client. Rune owns the UI, consent and check cadence.
//! The bundled server's offline CLI owns GitHub, signatures, staging and handoff.
use rune_update::machine::Target;
use rune_update::platform::{Platform, Report, StageStep};
use std::io::{BufRead, BufReader};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

pub(super) fn platform() -> Option<Arc<dyn Platform>> {
    let exe = std::env::current_exe().ok()?;
    let helper = exe.with_file_name(if cfg!(windows) { "bloodcode-server.exe" } else { "bloodcode-server" });
    if !helper.is_file() {
        return None;
    }
    Some(Arc::new(Portable {
        helper,
        candidate: Mutex::default(),
        ready: Mutex::default(),
    }))
}

struct Portable {
    helper: PathBuf,
    candidate: Mutex<Option<String>>,
    ready: Mutex<Option<String>>,
}

impl Portable {
    fn invoke(&self, args: &[&str], report: Option<Report<'_>>) -> Result<String, String> {
        let mut cmd = Command::new(&self.helper);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = cmd
            .arg("--bloodcode-update")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let pipe = child.stdout.take().ok_or("Missing update channel")?;
        let mut reply = String::new();
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            if let Some(payload) = line.strip_prefix("progress ") {
                if let Some(f) = report
                    && let Some((done, total)) = payload.split_once(' ')
                    && let (Ok(n), Ok(size)) = (done.parse(), total.parse())
                {
                    f(StageStep::Downloading { delta: false }, n, size);
                }
            } else if line == "verify" {
                if let Some(f) = report {
                    f(StageStep::Verifying, 0, 0);
                }
            } else {
                reply = line;
            }
        }
        if child.wait().map_err(|e| e.to_string())?.success() {
            return Ok(reply);
        }
        Err(reply
            .strip_prefix("error ")
            .unwrap_or("BloodCode update failed")
            .to_owned())
    }
}

impl Platform for Portable {
    fn version(&self) -> &str {
        crate::build_version()
    }

    fn check(&self) -> Result<Option<Target>, String> {
        let value = self.invoke(&["check"], None)?;
        let target = if value == "current" {
            None
        } else {
            Some(
                value
                    .strip_prefix("update ")
                    .ok_or("Invalid update response")?
                    .to_owned(),
            )
        };
        self.candidate.lock().unwrap().clone_from(&target);
        Ok(target.map(Target::Restart))
    }

    fn stage(&self, report: Report<'_>) -> Result<(), String> {
        let v = self
            .candidate
            .lock()
            .unwrap()
            .clone()
            .ok_or("No update available")?;
        if self.invoke(&["stage", &v], Some(report))? != "ready" {
            return Err("Update was not verified".into());
        }
        *self.ready.lock().unwrap() = Some(v);
        Ok(())
    }

    fn has_staged(&self) -> bool {
        self.ready.lock().unwrap().is_some()
    }

    fn install(&self) -> Result<(), String> {
        let v = self
            .ready
            .lock()
            .unwrap()
            .clone()
            .ok_or("Check for updates again")?;
        if self.invoke(&["handoff", &v, &std::process::id().to_string()], None)? != "accepted" {
            return Err("Could not start BloodCode update".into());
        }
        // Rune quits after a successful handoff. The helper relaunches the same profile.
        Ok(())
    }

    fn stage_allows_external_fallback(&self) -> bool {
        false
    }
}
