//! Authenticated local API for explicit user commands. Agent commands use tools::run instead.
use super::*;
use std::{
    io::{Read, Seek, SeekFrom},
    process::Stdio,
};
struct Command {
    info: V,
    cancel: CancellationToken,
}
#[derive(Default)]
pub struct Registry(Mutex<HashMap<String, Command>>);
impl Registry {
    pub fn busy(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .values()
            .any(|c| c.info["status"] == "running")
    }
}
fn output(info: &V, q: &Query) -> Result<V> {
    let mut file = fs::File::open(info["file"].as_str().context("Missing log")?)?;
    let size = file.metadata()?.len();
    let start = q
        .get("cursor")
        .and_then(|x| x.parse::<u64>().ok())
        .unwrap_or(0)
        .min(size);
    let limit = q
        .get("limit")
        .and_then(|x| x.parse::<u64>().ok())
        .unwrap_or(65536)
        .min(1024 * 1024);
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    file.take(limit).read_to_end(&mut buf)?;
    let end = start + buf.len() as u64;
    Ok(
        json!({"output":String::from_utf8_lossy(&buf),"cursor":end,"size":size,"truncated":end<size}),
    )
}
fn session_update(a: &App, sid: &str, mid: &str, d: &str, info: &V, complete: bool) -> Result<()> {
    storage::transaction(a, |db, events| {
        let mut msg = json!({"shellID":info["id"],"command":info["command"],"status":info["status"],"time":{"created":info["time"]["started"]}});
        if complete {
            let result = output(info, &Query::new())?;
            msg["time"]["completed"] = info["time"]["completed"].clone();
            msg["output"] = result.clone();
            if info["exit"].is_number() {
                msg["exit"] = info["exit"].clone()
            }
            db.execute(
                "UPDATE session_message SET data=?,time_updated=? WHERE session_id=? AND id=?",
                params![msg.to_string(), now(), sid, mid],
            )?;
            events.add(
                db,
                sid,
                d,
                "session.shell.ended",
                json!({"shell":info,"output":result}),
            )?;
        } else {
            msg["id"] = json!(mid);
            msg["type"] = json!("shell");
            storage::insert(db, sid, &msg)?;
            events.add(db, sid, d, "session.shell.started", json!({"shell":info}))?;
        }
        db.execute(
            "UPDATE session_v2 SET time_updated=? WHERE id=?",
            params![now(), sid],
        )?;
        Ok(())
    })
}
pub fn handle(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    m: &str,
    path: &[&str],
    d: &str,
    q: &Query,
    v: &V,
) -> Result<V> {
    let _entered = rt.enter();
    let mut map = a.shells.0.lock().unwrap();
    match (m, path) {
        ("GET", ["shell"]) => {
            return Ok(scoped(
                d,
                V::Array(
                    map.values()
                        .filter(|p| p.info["cwd"] == d)
                        .map(|p| p.info.clone())
                        .collect(),
                ),
            ));
        }
        ("GET", ["shell", id]) => {
            return Ok(scoped(
                d,
                map.get(*id).context("Missing shell")?.info.clone(),
            ));
        }
        ("GET", ["shell", id, "output"]) => {
            return Ok(scoped(
                d,
                output(&map.get(*id).context("Missing shell")?.info, q)?,
            ));
        }
        ("DELETE", ["shell", id]) => {
            let p = map.get(*id).context("Missing shell")?;
            if p.info["status"] == "running" {
                p.cancel.cancel()
            } else {
                let _ = fs::remove_file(p.info["file"].as_str().context("Missing log")?);
                map.remove(*id);
                a.notify("shell.deleted", d, json!({"id":id}))
            }
            return Ok(V::Null);
        }
        ("POST", ["shell"] | ["session", _, "shell"]) => {}
        _ => bail!("Unsupported shell request"),
    }
    if map.len() >= 64 {
        let oldest = map
            .iter()
            .filter(|(_, c)| c.info["status"] != "running")
            .min_by_key(|(_, p)| p.info["time"]["started"].as_i64())
            .map(|(id, _)| id.clone())
            .context("Too many shells")?;
        if let Some(done) = map.remove(&oldest) {
            let _ = fs::remove_file(done.info["file"].as_str().unwrap());
        }
    }
    let session = if let ["session", sid, "shell"] = path {
        Some(sid.to_string())
    } else {
        None
    };
    let dir = if let Some(sid) = &session {
        storage::session(&a.db.lock().unwrap(), sid)?["location"]["directory"]
            .as_str()
            .context("Missing directory")?
            .to_string()
    } else {
        v["cwd"].as_str().unwrap_or(d).to_string()
    };
    ensure!(
        Path::new(&dir).is_absolute() && Path::new(&dir).is_dir(),
        "Invalid directory"
    );
    let command = v["command"].as_str().context("Missing command")?;
    let mid = v["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| id("msg"));
    let key = id("sh");
    let file = a.root.join("cache/tmp").join(format!("{key}.log"));
    let stdout = fs::File::create_new(&file)?;
    let stderr = stdout.try_clone()?;
    let mut cmd = tokio::process::Command::new("powershell.exe");
    if let Some(sid) = &session
        && let Some(env) = store::get(&a.db.lock().unwrap(), "env", sid)?
    {
        if let Some(vars) = env.as_object() {
            for (k, val) in vars {
                if let Some(s) = val.as_str() {
                    cmd.env(k, s);
                }
            }
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let script = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8\n{command}");
    let mut child = cmd
        .current_dir(&dir)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .kill_on_drop(true)
        .spawn()?;
    let cancel = a.stop.child_token();
    let mut info = json!({"id":key,"command":command,"shell":"powershell.exe","pid":child.id(),"cwd":dir,"file":file,"status":"running","time":{"started":now()},"metadata":v.get("metadata").cloned().unwrap_or_else(||json!({}))});
    if let Some(sid) = &session {
        session_update(a, sid, &mid, &dir, &info, false)?
    }
    if let Some(sid) = &session {
        info["sessionID"] = json!(sid)
    }
    let ret = if session.is_some() {
        V::Null
    } else {
        scoped(d, info.clone())
    };
    a.notify("shell.created", &dir, json!({"info":info}));
    map.insert(
        key.clone(),
        Command {
            info: info.clone(),
            cancel: cancel.clone(),
        },
    );
    let timeout = Duration::from_millis(v["timeout"].as_u64().unwrap_or(300000).clamp(1, 3600000));
    let app = a.clone();
    rt.spawn(async move{
        let status=tokio::select!{
            exit=child.wait()=>{if let Ok(exit)=exit&&let Some(code)=exit.code(){info["exit"]=json!(code)}"exited"},
            _=cancel.cancelled()=>"killed",
            _=tokio::time::sleep(timeout)=>"timeout"
        };
        if status!="exited"{let _=child.kill().await;}
        let _=tokio::task::spawn_blocking(move||{
            info["status"]=json!(status);info["time"]["completed"]=json!(now());
            if let Some(sid)=session&&let Err(err)=session_update(&app,&sid,&mid,&dir,&info,true){eprintln!("Session shell: {err}")}
            if let Some(p)=app.shells.0.lock().unwrap().get_mut(&key){p.info=info.clone()}
            app.notify("shell.exited",&dir,storage::clean(json!({"id":key,"status":status,"exit":info["exit"]})));
        }).await;
    });
    Ok(ret)
}
pub fn jobs(a: &App, q: &Query, id: Option<&str>) -> Result<V> {
    let map = a.shells.0.lock().unwrap();
    if let Some(id) = id {
        let p = map.get(id).context("Missing job")?;
        p.cancel.cancel();
        return Ok(V::Null);
    }
    let mut rows = Vec::new();
    for (key, cmd) in map.iter() {
        let x = &cmd.info;
        let Some(sid) = x["sessionID"].as_str() else {
            continue;
        };
        let status = match x["status"].as_str() {
            Some("running") => "running",
            Some("killed") => "cancelled",
            Some("exited") if x["exit"] == 0 => "completed",
            _ => "error",
        };
        if q.get("sessionID").is_some_and(|v| sid != v)
            || q.get("kind").is_some_and(|v| v != "shell")
            || q.get("status").is_some_and(|v| v != status)
        {
            continue;
        }
        rows.push(json!({"id":key,"kind":"shell","sessionID":sid,"shellID":key,"command":x["command"],"status":status,"time":x["time"]}));
    }
    Ok(json!({"data":rows}))
}
