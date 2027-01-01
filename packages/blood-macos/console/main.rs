//! Console I/O and authenticated transport for the shared Blood command interpreter.
#[path = "../bridge.rs"]
mod blood;
use anyhow::{Context, Result, bail, ensure};
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

#[derive(Deserialize, Default)]
struct Action {
    kind: String,
    text: String,
    agent: String,
    access: String,
    effort: String,
    model: String,
    session: String,
}
fn parse(args: &[&str]) -> Result<Action> {
    Ok(serde_json::from_str(
        &blood::request(args).map_err(anyhow::Error::msg)?,
    )?)
}
fn printable(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}
fn field<'a>(v: &'a V, name: &str) -> Result<&'a str> {
    v[name].as_str().with_context(|| format!("Missing {name}"))
}
fn valid_id(s: &str, prefix: &str) -> bool {
    s.starts_with(prefix)
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn server() -> Result<PathBuf> {
    let exe = env::current_exe()?.canonicalize()?;
    let next = exe.with_file_name(format!("bloodcode-server{}", env::consts::EXE_SUFFIX));
    if next.is_file() {
        return Ok(next);
    }
    let bundled = exe
        .parent()
        .context("CLI directory")?
        .join("../MacOS/bloodcode-server");
    ensure!(bundled.is_file(), "BloodCode server missing from bundle");
    Ok(bundled)
}
struct Api {
    http: Client,
    url: String,
    password: String,
    dir: String,
}
impl Api {
    fn connect() -> Result<Self> {
        let root = blood::profile().map_err(anyhow::Error::msg)?;
        let registration = root.join("state/opencode/service.json");
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_millis(350))
            .timeout(Duration::from_secs(10))
            .build()?;
        let dir = env::current_dir()?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Directory must be UTF-8"))?;
        let start = Instant::now();
        let mut launched = false;
        loop {
            if let Ok(bytes) = fs::read(&registration)
                && let Ok(reg) = serde_json::from_slice::<V>(&bytes)
            {
                let url = field(&reg, "url")?;
                ensure!(
                    url.strip_prefix("http://127.0.0.1:")
                        .and_then(|p| p.parse::<u16>().ok())
                        .is_some_and(|p| p > 0),
                    "Invalid service URL"
                );
                if let Ok(reply) = client
                    .get(format!("{url}/api/info"))
                    .basic_auth("opencode", Some(field(&reg, "password")?))
                    .send()
                    && let Ok(info) = reply.json::<V>()
                    && info["product"] == "BloodCode"
                    && info["pid"] == reg["pid"]
                {
                    ensure!(
                        info["version"] == concat!(env!("CARGO_PKG_VERSION"), "-native"),
                        "Close the other BloodCode version before using this CLI"
                    );
                    return Ok(Self {
                        http: client,
                        url: url.into(),
                        password: field(&reg, "password")?.into(),
                        dir,
                    });
                }
            }
            if !launched {
                let mut cmd = Command::new(server()?);
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    cmd.process_group(0);
                }
                cmd.args(["serve", "--service"])
                    .env("BLOODCODE_PROFILE", &root)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                let mut child = cmd.spawn()?;
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                launched = true;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(30),
                "BloodCode did not start. Check the profile and service log"
            );
            sleep(Duration::from_millis(30));
        }
    }
    fn call(&self, path: &str, body: Option<V>) -> Result<V> {
        let url = format!("{}/api/{path}", self.url);
        let req = match body {
            Some(v) => self.http.post(url).json(&v),
            None => self.http.get(url),
        };
        let res = req
            .query(&[("directory", &self.dir)])
            .basic_auth("opencode", Some(&self.password))
            .send()?;
        let status = res.status();
        let bytes = res.bytes()?;
        ensure!(
            status.is_success(),
            "{status} {}",
            printable(&String::from_utf8_lossy(&bytes))
        );
        if bytes.is_empty() {
            return Ok(V::Null);
        }
        let mut reply: V = serde_json::from_slice(&bytes)?;
        if reply.get("data").is_some() {
            return Ok(reply["data"].take());
        }
        Ok(reply)
    }
    fn list(&self, kind: &str) -> Result<()> {
        let models = kind == "models";
        let rows = self.call(
            if models {
                "model"
            } else {
                "session?parentID=null&limit=100"
            },
            None,
        )?;
        for row in rows.as_array().context("Expected list")? {
            let id = field(row, "id")?;
            if models {
                println!(
                    "{}",
                    printable(&format!("{}/{id}", field(row, "providerID")?))
                );
            } else {
                println!(
                    "{}",
                    printable(&format!("{id}  {}", row["title"].as_str().unwrap_or("")))
                );
            }
        }
        Ok(())
    }
    fn answer(&self, options: &mut Action, text: &str) -> Result<()> {
        let previous = if !options.session.is_empty() {
            ensure!(valid_id(&options.session, "ses_"), "Invalid session");
            let p = self.call(&format!("session/{}", options.session), None)?;
            ensure!(
                p["location"]["directory"] == self.dir,
                "Run the command from the session directory"
            );
            p
        } else {
            V::Null
        };
        let agent = if options.agent.is_empty() {
            previous["agent"].as_str().unwrap_or("agents")
        } else {
            &options.agent
        };
        let mut model = previous["model"].clone();
        if !options.model.is_empty() || !model.is_object() {
            let models = self.call("model", None)?;
            let entry = models
                .as_array()
                .context("Missing models")?
                .iter()
                .find(|m| {
                    options.model.is_empty()
                        || options.model
                            == format!(
                                "{}/{}",
                                m["providerID"].as_str().unwrap_or(""),
                                m["id"].as_str().unwrap_or("")
                            )
                })
                .context("Unknown model. Try bloodcode models")?;
            model = json!({"id":entry["id"],"providerID":entry["providerID"]});
        }
        if !options.effort.is_empty() {
            model["variant"] = json!(options.effort);
        }
        if options.session.is_empty() {
            let result=self.call("session",Some(json!({"location":{"directory":self.dir},"agent":agent,"model":model,"title":text.chars().take(72).collect::<String>()})))?;
            options.session = field(&result, "id")?.into();
            eprintln!("BloodCode · {}", options.session);
        } else {
            if previous["agent"] != agent {
                self.call(
                    &format!("session/{}/agent", options.session),
                    Some(json!({"agent":agent})),
                )?;
            }
            if model != previous["model"] {
                self.call(
                    &format!("session/{}/model", options.session),
                    Some(json!({"model":model})),
                )?;
            }
        }
        let base = format!("session/{}", options.session);
        let turn = self.call(
            &format!("{base}/prompt"),
            Some(json!({"text":text,"pcAccess":options.access})),
        )?;
        let start = Instant::now();
        loop {
            let rows = self.call(&format!("{base}/message?order=desc&limit=8"), None)?;
            let rows = rows.as_array().context("Missing messages")?;
            let pos = rows
                .iter()
                .position(|m| m["id"] == turn["id"])
                .context("Prompt no longer in recent messages")?;
            if let Some(msg) = rows[..pos]
                .iter()
                .rev()
                .find(|m| m["type"] == "assistant" && m["time"]["completed"].is_number())
            {
                if !msg["error"].is_null() {
                    bail!("{}", printable(&msg["error"].to_string()))
                }
                for part in msg["content"].as_array().context("Empty response")? {
                    if part["type"] == "text" {
                        println!("{}", printable(field(part, "text")?));
                    }
                }
                return Ok(());
            }
            let pending = self.call(&format!("{base}/permission"), None)?;
            for request in pending.as_array().context("Invalid permission request")? {
                let id = field(request, "id")?;
                ensure!(valid_id(id, "per_"), "Invalid approval");
                eprintln!("{}", printable(&serde_json::to_string_pretty(request)?));
                let mut line = String::new();
                if io::stdin().is_terminal() && io::stderr().is_terminal() {
                    eprint!("Allow once? [y/N] ");
                    io::stderr().flush()?;
                    io::stdin().read_line(&mut line)?;
                }
                let decision = if matches!(line.trim(), "y" | "yes" | "да") {
                    "once"
                } else {
                    "reject"
                };
                self.call(
                    &format!("{base}/permission/{id}/reply"),
                    Some(json!({"decision":decision})),
                )?;
            }
            if start.elapsed() > Duration::from_secs(1800) {
                self.call(&format!("{base}/interrupt"), Some(json!({})))?;
                bail!("Turn timed out")
            }
            sleep(Duration::from_millis(if start.elapsed().as_secs() < 1 {
                25
            } else {
                150
            }));
        }
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut words = vec!["cli"];
    words.extend(args.iter().map(String::as_str));
    let mut opts = parse(&words)?;
    match opts.kind.as_str() {
        "help" => {
            print!("{}", opts.text);
            return Ok(());
        }
        "error" => bail!("{}", printable(&opts.text)),
        "backup" | "verify" => {
            let op = if opts.kind == "backup" {
                "save"
            } else {
                "verify"
            };
            ensure!(
                Command::new(server()?)
                    .args(["--bloodcode-profile", op])
                    .status()?
                    .success(),
                "Backup operation failed"
            );
            return Ok(());
        }
        _ => {}
    }
    if opts.access.is_empty() {
        opts.access = "ask".into();
    }
    let api = Api::connect()?;
    match opts.kind.as_str() {
        "run" => {
            let text = std::mem::take(&mut opts.text);
            return api.answer(&mut opts, &text);
        }
        "models" | "sessions" => return api.list(&opts.kind),
        "chat" => {}
        _ => bail!("Invalid action"),
    }
    let tty = io::stderr().is_terminal();
    if tty {
        eprintln!("\x1b[1;31mBlood\x1b[0mCode   /help  ·  /new  ·  /quit");
    }
    loop {
        if tty {
            let label = |s: &str| {
                if s.is_empty() {
                    "default".to_owned()
                } else {
                    printable(s)
                }
            };
            eprint!(
                "{} · {} · {} \x1b[31m❯\x1b[0m ",
                label(&opts.agent),
                label(&opts.effort),
                opts.access
            );
            io::stderr().flush()?;
        }
        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 {
            break;
        }
        let a = parse(&["chat", &line])?;
        match a.kind.as_str() {
            "help" | "error" => eprintln!("{}", printable(&a.text)),
            "quit" => break,
            "new" => opts.session.clear(),
            "models" | "sessions" => api.list(&a.kind)?,
            "chat" => {
                if !a.agent.is_empty() {
                    opts.agent = a.agent
                }
                if !a.access.is_empty() {
                    opts.access = a.access
                }
                if !a.effort.is_empty() {
                    opts.effort = a.effort
                }
                if !a.model.is_empty() {
                    opts.model = a.model
                }
                if !a.session.is_empty() {
                    opts.session = a.session
                }
            }
            "run" => {
                if let Err(e) = api.answer(&mut opts, &a.text) {
                    if !tty {
                        return Err(e);
                    }
                    eprintln!("{}", printable(&e.to_string()));
                }
            }
            _ => {}
        }
    }
    Ok(())
}
