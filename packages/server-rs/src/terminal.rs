use super::*;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use portable_pty::{CommandBuilder, MasterPty, PtySize};
use std::{collections::VecDeque, io::Read, time::Instant};
struct Terminal {
    info: Mutex<V>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    tx: broadcast::Sender<Bytes>,
    history: Mutex<(u64, VecDeque<u8>)>,
    stop: CancellationToken,
    d: String,
}
#[derive(Default)]
pub struct Registry {
    terms: Mutex<HashMap<String, Arc<Terminal>>>,
    tickets: Mutex<HashMap<String, (String, Instant)>>,
}
impl Registry {
    pub fn busy(&self) -> bool {
        self.terms
            .lock()
            .unwrap()
            .values()
            .any(|t| t.info.lock().unwrap()["status"] == "running")
    }
}
fn start(a: &Shared, d: &str, v: &V) -> Result<Arc<Terminal>> {
    let cwd = v["cwd"].as_str().unwrap_or(d);
    ensure!(
        Path::new(cwd).is_absolute() && Path::new(cwd).is_dir(),
        "Invalid working directory"
    );
    let default = platform::shell();
    let shell = v["command"]
        .as_str()
        .filter(|c| !c.is_empty())
        .unwrap_or(&default);
    let args = v["args"].as_array().cloned().unwrap_or_default();
    let mut cmd = CommandBuilder::new(shell);
    cmd.cwd(cwd);
    #[cfg(unix)]
    {
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        if env::var_os("LANG").is_none() {
            cmd.env("LANG", "en_US.UTF-8");
        }
        if args.is_empty()
            && matches!(
                Path::new(shell).file_name().and_then(|v| v.to_str()),
                Some("zsh" | "bash" | "sh" | "fish")
            )
        {
            cmd.arg("-l");
        }
    }
    for arg in &args {
        cmd.arg(arg.as_str().context("Invalid argument")?)
    }
    if let Some(vars) = v["env"].as_object() {
        for (k, val) in vars {
            if let Some(s) = val.as_str() {
                cmd.env(k, s)
            }
        }
    }
    let p = portable_pty::native_pty_system().openpty(PtySize {
        rows: 30,
        cols: 110,
        pixel_width: 0,
        pixel_height: 0,
    })?;
    let mut read = p.master.try_clone_reader()?;
    let writer = p.master.take_writer()?;
    let mut child = p.slave.spawn_command(cmd)?;
    let key = id("pty");
    let info = json!({"id":key,"pid":child.process_id().unwrap_or_default(),"title":v["title"].as_str().unwrap_or(shell),"status":"running","command":shell,"args":args,"cwd":cwd});
    let term = Arc::new(Terminal {
        info: Mutex::new(info.clone()),
        master: Mutex::new(p.master),
        writer: Mutex::new(writer),
        killer: Mutex::new(child.clone_killer()),
        tx: broadcast::channel(256).0,
        history: Default::default(),
        stop: a.stop.child_token(),
        d: d.to_owned(),
    });
    let t = term.clone();
    std::thread::spawn(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = read.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut h = t.history.lock().unwrap();
            h.0 += n as u64;
            h.1.extend(&buf[..n]);
            #[cfg(any(target_os = "macos", feature = "blood-core"))]
            let discard = blood::discard(h.1.len());
            #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
            let discard = h.1.len().saturating_sub(128 * 1024);
            h.1.drain(..discard);
            let _ = t.tx.send(Bytes::copy_from_slice(&buf[..n]));
        }
    });
    let t = term.clone();
    let app = Arc::downgrade(a);
    std::thread::spawn(move || {
        let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
        {
            let mut info = t.info.lock().unwrap();
            info["status"] = json!("exited");
            info["exitCode"] = json!(code)
        }
        if let Some(app) = app.upgrade() {
            app.notify("pty.exited", &t.d, json!({"id":key,"exitCode":code}))
        }
        t.stop.cancel();
    });
    a.notify("pty.created", d, json!({"info":info}));
    Ok(term)
}
pub fn handle(a: &Shared, m: &str, path: &[&str], d: &str, v: &V) -> Result<V> {
    let mut map = a.terminals.terms.lock().unwrap();
    let data = match (m, path) {
        ("GET", []) => V::Array(
            map.values()
                .filter(|t| t.d == d)
                .map(|t| t.info.lock().unwrap().clone())
                .collect(),
        ),
        ("POST", []) => {
            ensure!(map.len() < 32, "Too many terminals");
            let t = start(a, d, v)?;
            let info = t.info.lock().unwrap().clone();
            map.insert(info["id"].as_str().unwrap().to_owned(), t);
            info
        }
        ("DELETE", [key]) => {
            if let Some(t) = map.remove(*key) {
                t.stop.cancel();
                let _ = t.killer.lock().unwrap().kill();
                a.notify("pty.removed", &t.d, json!({"id":key}))
            }
            return Ok(V::Null);
        }
        ("POST", [key, "connect-token"]) => {
            ensure!(map.contains_key(*key), "Missing terminal");
            let ticket = id("ticket");
            let mut tickets = a.terminals.tickets.lock().unwrap();
            tickets.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(30));
            ensure!(tickets.len() < 512, "Too many tickets");
            tickets.insert(ticket.clone(), (key.to_string(), Instant::now()));
            json!({"ticket":ticket,"expires_in":30})
        }
        ("PUT" | "GET", [key]) => {
            let t = map.get(*key).context("Missing terminal")?;
            let mut info = t.info.lock().unwrap();
            if m == "PUT" {
                if v["size"].is_object() {
                    let size = |k: &str| {
                        let value = v["size"][k].as_u64().unwrap_or(80);
                        #[cfg(any(target_os = "macos", feature = "blood-core"))]
                        return blood::dimension(value);
                        #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
                        {
                            value.clamp(1, 1000) as u16
                        }
                    };
                    t.master.lock().unwrap().resize(PtySize {
                        rows: size("rows"),
                        cols: size("cols"),
                        pixel_width: 0,
                        pixel_height: 0,
                    })?;
                }
                if v["title"].is_string() {
                    info["title"] = v["title"].clone()
                }
                a.notify("pty.updated", d, json!({"info":*info}));
            }
            info.clone()
        }
        _ => bail!("Unsupported terminal request"),
    };
    Ok(scoped(d, data))
}
pub async fn connect(
    State(a): State<Shared>,
    axum::extract::Path(key): axum::extract::Path<String>,
    uri: Uri,
    h: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let q = query(&uri);
    let ticket = q
        .get("ticket")
        .and_then(|k| a.terminals.tickets.lock().unwrap().remove(k))
        .is_some_and(|(id, time)| {
            #[cfg(any(target_os = "macos", feature = "blood-core"))]
            return blood::ticket(id == key, time.elapsed());
            #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
            {
                id == key && time.elapsed() < Duration::from_secs(30)
            }
        });
    if !allowed(&a, &h) && !ticket {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(t) = a.terminals.terms.lock().unwrap().get(&key).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cursor = q.get("cursor").and_then(|s| s.parse().ok()).unwrap_or(0i64);
    ws.max_message_size(1024 * 1024)
        .on_upgrade(move |socket| serve(t, socket, cursor))
}
async fn serve(t: Arc<Terminal>, mut ws: WebSocket, cursor: i64) {
    let (mut rx, bytes, pos) = {
        let h = t.history.lock().unwrap();
        #[cfg(any(target_os = "macos", feature = "blood-core"))]
        let n = blood::replay(h.0, h.1.len(), cursor);
        #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
        let n = if cursor < 0 {
            0
        } else {
            (h.0.saturating_sub(cursor as u64) as usize).min(h.1.len())
        };
        (
            t.tx.subscribe(),
            h.1.iter().skip(h.1.len() - n).copied().collect::<Vec<_>>(),
            h.0,
        )
    };
    if !bytes.is_empty() && ws.send(Message::Binary(bytes.into())).await.is_err() {
        return;
    }
    let _ = ws
        .send(Message::Binary(
            format!("\0{}", json!({"cursor":pos})).into_bytes().into(),
        ))
        .await;
    loop {
        tokio::select! {
            _=t.stop.cancelled()=>break,
            out=rx.recv()=>if let Ok(b)=out{if ws.send(Message::Binary(b)).await.is_err(){break}}else{break},
            input=ws.recv()=>{
                let data=match input{Some(Ok(Message::Text(s)))=>s.as_bytes().to_vec(),Some(Ok(Message::Binary(b)))=>b.to_vec(),Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,_=>break};
                let term=t.clone();
                if !matches!(tokio::task::spawn_blocking(move||term.writer.lock().unwrap().write_all(&data)).await,Ok(Ok(()))){break}
            }
        }
    }
}
pub fn close_all(a: &App) {
    for t in a.terminals.terms.lock().unwrap().values() {
        let _ = t.killer.lock().unwrap().kill();
    }
}
fn persistent_info(t: &Terminal) -> V {
    let mut info = t.info.lock().unwrap().clone();
    let h = t.history.lock().unwrap();
    info["output"] = json!({"head":h.0-h.1.len()as u64,"tail":h.0});
    info
}
pub fn session_terminal(
    a: &Shared,
    m: &str,
    sid: &str,
    tail: &[&str],
    v: &V,
    q: &Query,
) -> Result<V> {
    let d = store::key(
        &storage::session(&a.db.lock().unwrap(), sid)?["location"],
        "directory",
    )?;
    if m == "POST" && tail.is_empty() {
        let created = handle(a, "POST", &[], &d, v)?;
        let k = store::key(&created["data"], "id")?;
        let t = a
            .terminals
            .terms
            .lock()
            .unwrap()
            .get(&k)
            .cloned()
            .context("Missing terminal")?;
        {
            let mut info = t.info.lock().unwrap();
            info["sessionID"] = json!(sid);
            info["userTitle"] = V::Null;
            info["foregroundProcess"] = V::Null;
            info["size"] = v
                .get("size")
                .cloned()
                .unwrap_or_else(|| json!({"cols":110,"rows":30}));
        }
        if v["size"].is_object() {
            handle(a, "PUT", &[&k], &d, v)?;
        }
        return Ok(store::data(persistent_info(&t)));
    }
    ensure!(m == "GET", "Unsupported terminal action");
    let terms = a.terminals.terms.lock().unwrap();
    let mut rows = terms
        .values()
        .filter(|t| t.info.lock().unwrap()["sessionID"] == sid)
        .collect::<Vec<_>>();
    rows.sort_by_key(|t| t.info.lock().unwrap()["id"].as_str().unwrap().to_owned());
    if tail == ["read"] {
        let Some(t) = rows.last() else {
            return Ok(store::data(V::Null));
        };
        let info = persistent_info(t);
        let text = screen(t);
        let lines = q.get("lines").and_then(|n| n.parse().ok()).unwrap_or(100);
        let output = text
            .lines()
            .skip(text.lines().count().saturating_sub(lines))
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(store::data(
            json!({"ptyID":info["id"],"title":info["title"],"cwd":info["cwd"],"foregroundProcess":null,"screen":{"text":output,"cols":info["size"]["cols"],"rows":info["size"]["rows"],"cursor":cursor(&output)}}),
        ));
    }
    Ok(store::data(V::Array(
        rows.into_iter().map(|t| persistent_info(t)).collect(),
    )))
}
fn cursor(text: &str) -> V {
    json!({"x":text.rsplit('\n').next().unwrap_or("").chars().count(),"y":text.lines().count().saturating_sub(1)})
}
fn screen(t: &Terminal) -> String {
    let mut h = t.history.lock().unwrap();
    String::from_utf8_lossy(h.1.make_contiguous()).to_string()
}
pub fn persistent(a: &Shared, m: &str, p: &[&str], v: &V) -> Result<V> {
    if m == "POST" && p == ["shutdown"] {
        let keys: Vec<_> = a
            .terminals
            .terms
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(k, t)| {
                t.info.lock().unwrap()["sessionID"]
                    .is_string()
                    .then_some(k.clone())
            })
            .collect();
        for k in keys {
            handle(a, "DELETE", &[&k], "", v)?;
        }
        return Ok(V::Null);
    }
    if m == "POST" && p == ["handoff"] {
        return Ok(json!({"handoff":null}));
    }
    let k = p.first().context("Missing terminal")?;
    let term = a
        .terminals
        .terms
        .lock()
        .unwrap()
        .get(*k)
        .cloned()
        .context("Missing terminal")?;
    ensure!(
        term.info.lock().unwrap()["sessionID"].is_string(),
        "Not a session terminal"
    );
    match (m, p) {
        ("POST", [_, "connect-token"]) => {
            return Ok(store::data(handle(a, m, p, &term.d, v)?["data"].clone()));
        }
        ("GET", [_, "snapshot"]) => {
            let text = screen(&term);
            return Ok(store::data(
                json!({"info":persistent_info(&term),"cursor":cursor(&text),"text":text,"checkpoint":STANDARD.encode(&text)}),
            ));
        }
        ("DELETE", [_]) => return handle(a, m, p, &term.d, v),
        ("PUT", [_]) => {
            handle(a, m, p, &term.d, v)?;
            let mut info = term.info.lock().unwrap();
            if v["size"].is_object() {
                info["size"] = v["size"].clone()
            }
            if v.get("title").is_some() {
                info["userTitle"] = v["title"].clone()
            }
        }
        ("GET", [_]) => {}
        _ => bail!("Unsupported session terminal request"),
    }
    Ok(store::data(persistent_info(&term)))
}
