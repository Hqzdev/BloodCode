//! Scope the client's MCP tools to the exact workspace that advertised them.
use super::*;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use opencode_ai::ToolDefinition;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    sync::{mpsc, oneshot},
};
struct Call {
    direct: bool,
    method: String,
    args: V,
    reply: oneshot::Sender<Result<String>>,
}
struct Peer {
    name: String,
    dir: Option<String>,
    tools: Vec<V>,
    tx: mpsc::Sender<Call>,
}
#[derive(Default)]
pub struct Registry {
    changes: Mutex<()>,
    generations: Mutex<HashMap<String, CancellationToken>>,
    peers: Mutex<HashMap<String, Peer>>,
    tokens: Mutex<HashMap<String, (String, String, std::time::Instant)>>,
}
fn alias(server: &str, tool: &str) -> String {
    format!("mcp_{server}_{tool}")
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}
impl Registry {
    pub fn list(&self, d: &str) -> V {
        V::Array(
            self.peers
                .lock()
                .unwrap()
                .values()
                .filter(|p| p.dir.as_deref().is_none_or(|v| v == d))
                .map(|p| json!({"name":p.name,"status":{"status":"connected"}}))
                .collect(),
        )
    }
    fn visit(&self, d: &str, mut f: impl FnMut(&Peer, &str, &V)) {
        let mut names = std::collections::HashSet::new();
        for p in self
            .peers
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.dir.as_deref().is_none_or(|v| v == d))
        {
            for t in &p.tools {
                let Some(name) = t["name"].as_str() else {
                    continue;
                };
                let key = alias(&p.name, name);
                if names.insert(key.clone()) {
                    f(p, &key, t)
                }
            }
        }
    }
    pub fn definitions(&self, d: &str) -> Vec<ToolDefinition> {
        let mut defs = vec![];
        self.visit(d, |_, name, t| {
            defs.push(ToolDefinition::new(
                name,
                t["description"].as_str().unwrap_or(name),
                t["inputSchema"].clone(),
            ))
        });
        defs
    }
    pub async fn call(&self, d: &str, name: &str, input: &V) -> Result<String> {
        let mut found = None;
        self.visit(d, |p, key, t| {
            if key == name {
                found = Some((p.tx.clone(), t["name"].as_str().unwrap().to_string()))
            }
        });
        let (tx, method) = found.context("Missing MCP tool")?;
        let (reply, rx) = oneshot::channel();
        tx.send(Call {
            direct: false,
            method,
            args: input.clone(),
            reply,
        })
        .await
        .map_err(|_| anyhow::anyhow!("MCP disconnected"))?;
        Ok(tokio::time::timeout(Duration::from_secs(60), rx)
            .await???
            .chars()
            .take(64000)
            .collect())
    }
    pub fn ticket(&self, q: &Query, d: &str) -> Result<V> {
        let mut tokens = self.tokens.lock().unwrap();
        tokens.retain(|_, (_, _, t)| t.elapsed() < Duration::from_secs(30));
        ensure!(tokens.len() < 512, "Too many tickets");
        let key = id("tkt");
        tokens.insert(
            key.clone(),
            (
                q.get("name").context("Missing name")?.clone(),
                d.to_owned(),
                std::time::Instant::now(),
            ),
        );
        Ok(scoped(d, json!({"ticket":key,"expires_in":30})))
    }
}
enum Transport {
    Http {
        client: reqwest::Client,
        url: url::Url,
        session: Option<String>,
        pending: Option<V>,
    },
    Ws(Box<WebSocket>),
    Stdio {
        _child: Child,
        write: ChildStdin,
        read: tokio::io::Lines<BufReader<ChildStdout>>,
    },
}
impl Transport {
    async fn send(&mut self, v: V) -> Result<()> {
        let mut s = v.to_string();
        match self {
            Self::Http {
                client,
                url,
                session,
                pending,
            } => {
                let mut r = client
                    .post(url.clone())
                    .header("Accept", "application/json, text/event-stream")
                    .json(&v);
                if let Some(s) = session.as_deref() {
                    r = r.header("Mcp-Session-Id", s)
                }
                let res = r.send().await?.error_for_status()?;
                if let Some(k) = res.headers().get("Mcp-Session-Id") {
                    *session = Some(k.to_str()?.to_string())
                }
                if v.get("id").is_some() {
                    ensure!(
                        res.content_length().unwrap_or(0) <= 4194304,
                        "MCP response too large"
                    );
                    let text = res.text().await?;
                    let raw = text
                        .lines()
                        .filter_map(|l| l.strip_prefix("data:"))
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or(&text);
                    *pending = Some(serde_json::from_str(raw)?)
                }
            }
            Self::Ws(ws) => ws.send(Message::Text(s.into())).await?,
            Self::Stdio { write, .. } => {
                s.push('\n');
                write.write_all(s.as_bytes()).await?;
            }
        }
        Ok(())
    }
    async fn receive(&mut self) -> Result<V> {
        loop {
            let text = match self {
                Self::Http { pending, .. } => {
                    return match pending.take() {
                        Some(v) => Ok(v),
                        None => std::future::pending().await,
                    };
                }
                Self::Ws(ws) => match ws.recv().await.context("Disconnected")?? {
                    Message::Text(t) => t.to_string(),
                    Message::Close(_) => bail!("Disconnected"),
                    _ => continue,
                },
                Self::Stdio { read, .. } => read.next_line().await?.context("Closed MCP stream")?,
            };
            ensure!(text.len() <= 4 * 1024 * 1024, "MCP response too large");
            return Ok(serde_json::from_str(&text)?);
        }
    }
    async fn rpc(&mut self, id: u64, method: &str, args: V) -> Result<V> {
        self.send(json!({"jsonrpc":"2.0","method":method,"id":id,"params":args}))
            .await?;
        loop {
            let v = self.receive().await?;
            if v["id"] == id {
                ensure!(v["error"].is_null(), "MCP error: {}", v["error"]["message"]);
                return Ok(v["result"].clone());
            }
        }
    }
}
async fn client(
    a: Shared,
    mut io: Transport,
    name: String,
    d: Option<String>,
    ready: Option<oneshot::Sender<()>>,
) -> Result<()> {
    let tools=tokio::time::timeout(Duration::from_secs(12),async{
        io.rpc(1,"initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"bloodcode-server","version":VERSION}})).await?;
        io.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await?;
        io.rpc(2,"tools/list",json!({})).await
    }).await??;
    let key = id("mcp");
    let (tx, mut rx) = mpsc::channel::<Call>(16);
    let peer = Peer {
        name,
        dir: d,
        tools: tools["tools"]
            .as_array()
            .context("Invalid MCP catalog")?
            .clone(),
        tx,
    };
    if peer.dir.is_none() && !a.mcp.generations.lock().unwrap().contains_key(&peer.name) {
        return Ok(());
    }
    a.mcp.peers.lock().unwrap().insert(key.clone(), peer);
    if let Some(tx) = ready {
        let _ = tx.send(());
    }
    let mut n = 2;
    loop {
        tokio::select! {
            _=a.stop.cancelled()=>break,
            msg=io.receive()=>match msg{
                Ok(v) if v["method"]=="notifications/tools/list_changed"=>{
                    n+=1;
                    if let Ok(Ok(v))=tokio::time::timeout(Duration::from_secs(10),io.rpc(n,"tools/list",json!({}))).await
                        && let Some(tools)=v["tools"].as_array()
                        && let Some(p)=a.mcp.peers.lock().unwrap().get_mut(&key){p.tools=tools.clone()}
                }
                Ok(_)=>{},
                Err(_)=>break,
            },
            req=rx.recv()=>{
                let Some(req)=req else{break};
                if req.reply.is_closed(){continue}
                n+=1;
                let (method,params)=if req.direct{(req.method,req.args)}else{("tools/call".into(),json!({"name":req.method,"arguments":req.args}))};
                let result=tokio::time::timeout(Duration::from_secs(55),io.rpc(n,&method,params)).await;
                let _=req.reply.send(match result{Ok(r)=>r.map(|v|v.to_string()),Err(e)=>Err(e.into())});
            }
        }
    }
    a.mcp.peers.lock().unwrap().remove(&key);
    Ok(())
}
pub async fn connect(
    State(a): State<Shared>,
    uri: Uri,
    h: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let q = query(&uri);
    let (Some(name), Ok(d)) = (q.get("name").cloned(), dir(&q)) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let ticket = q
        .get("ticket")
        .and_then(|k| a.mcp.tokens.lock().unwrap().remove(k))
        .is_some_and(|(n, root, t)| {
            n == name && root == d && t.elapsed() < Duration::from_secs(30)
        });
    if !ticket && !allowed(&a, &h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.max_message_size(4 * 1024 * 1024)
        .on_upgrade(move |ws| async move {
            if let Err(e) = client(a, Transport::Ws(Box::new(ws)), name, Some(d), None).await {
                eprintln!("MCP handshake failed: {e}")
            }
        })
}

fn start(a: &Shared, name: &str, server: &V) -> Result<oneshot::Receiver<()>> {
    use std::process::Stdio;
    let io = match server["type"].as_str() {
        Some("local") => {
            let args = server["command"]
                .as_array()
                .context("Expected MCP command array")?
                .iter()
                .map(|v| v.as_str().context("Invalid command"))
                .collect::<Result<Vec<_>>>()?;
            let mut cmd = tokio::process::Command::new(*args.first().context("Empty MCP command")?);
            #[cfg(windows)]
            cmd.creation_flags(0x08000000);
            if let Some(vars) = server["environment"].as_object() {
                for (k, v) in vars {
                    cmd.env(k, v.as_str().context("Expected string")?);
                }
            }
            let mut child = cmd
                .args(&args[1..])
                .current_dir(server["cwd"].as_str().map(Path::new).unwrap_or(&a.root))
                .kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let io = Transport::Stdio {
                write: child.stdin.take().unwrap(),
                read: BufReader::new(child.stdout.take().unwrap()).lines(),
                _child: child,
            };

            io
        }
        Some("remote") => {
            let mut headers = HeaderMap::new();
            if let Some(map) = server["headers"].as_object() {
                for (k, v) in map {
                    headers.insert(
                        axum::http::HeaderName::try_from(k.as_str())?,
                        v.as_str().context("Header value")?.parse()?,
                    );
                }
            }
            let client = reqwest::Client::builder()
                .default_headers(headers)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(55))
                .build()?;
            Transport::Http {
                client,
                url: store::url(&store::key(server, "url")?)?,
                session: None,
                pending: None,
            }
        }
        _ => bail!("Invalid MCP transport"),
    };
    let app = a.clone();
    let name = name.to_owned();
    let cancel = a.stop.child_token();
    if let Some(old) = a
        .mcp
        .generations
        .lock()
        .unwrap()
        .insert(name.clone(), cancel.clone())
    {
        old.cancel()
    }
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        tokio::select! {_=cancel.cancelled()=>(),_ = client(app,io,name,None,Some(tx))=>()}
    });
    Ok(rx)
}
pub fn catalogue(a: &App, d: &str) -> Result<V> {
    let cfg = catalog::settings(a)?;
    let names = cfg["mcp"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .collect::<Vec<_>>();
    let mut tools = vec![];
    a.mcp.visit(d, |p, k, def| {
        if tools.len() < 100 {
            tools.push(json!({"server":p.name,"tool":k,"method":def["name"]}));
        }
    });
    Ok(json!({"configured":names,"connected":a.mcp.list(d),"tools":tools}))
}

// Publish the new config only after initialize and tools/list succeeded.
pub async fn attach(a: &Shared, d: &str, v: &V) -> Result<V> {
    let name = store::key(v, "name")?;
    store::local_name(&name)?;
    let url = v.get("url");
    let cmd = v.get("command");
    ensure!(url.is_none() || cmd.is_none(), "Supply one transport");
    let connected = || {
        a.mcp
            .list(d)
            .as_array()
            .is_some_and(|peers| peers.iter().any(|p| p["name"] == name))
    };
    let (ready, before, spec) = {
        let _lock = a.mcp.changes.lock().unwrap();
        let before = catalog::settings(a)?["mcp"][&name].clone();
        ensure!(
            (url.is_none() && cmd.is_none()) || (before.is_null() && !connected()),
            "MCP server already exists. Use name only."
        );
        if connected() {
            return catalogue(a, d);
        }
        let mut spec = if let Some(value) = url {
            json!({"type":"remote","url":harness::extensions::endpoint(value.as_str().context("Expected URL")?)?})
        } else if let Some(args) = cmd {
            ensure!(
                args.as_array()
                    .is_some_and(|xs| (1..=64).contains(&xs.len())
                        && xs.iter().all(|x| x
                            .as_str()
                            .is_some_and(|s| !s.is_empty() && !s.contains(['\n', '\r', '\0'])))),
                "Invalid command array"
            );
            json!({"type":"local","command":args})
        } else {
            ensure!(
                before.is_object(),
                "Unknown MCP server. Supply the user's URL or command."
            );
            before.clone()
        };
        spec["enabled"] = json!(true);
        spec["disabled"] = json!(false);
        (start(a, &name, &spec)?, before, spec)
    };
    ready
        .await
        .context("MCP initialization or tools/list failed. No settings saved.")?;
    let _lock = a.mcp.changes.lock().unwrap();
    let mut cfg = catalog::settings(a)?;
    ensure!(
        connected() && cfg["mcp"][&name] == before,
        "MCP configuration changed or disconnected"
    );
    cfg["mcp"][&name] = spec;
    store::write_config(&a.root, &cfg)?;
    catalogue(a, d)
}

pub fn start_local(a: &Shared) -> Result<()> {
    let cfg = config(config_file(&a.root))?;
    if let Some(servers) = cfg["mcp"].as_object() {
        for (name, s) in servers {
            if s["enabled"] == true && s["disabled"] != true && start(a, name, s).is_err() {
                eprintln!("MCP startup failed: {name}")
            }
        }
    }
    Ok(())
}
async fn rpc(tx: mpsc::Sender<Call>, method: &str, args: V) -> Result<V> {
    let (reply, rx) = oneshot::channel();
    tx.send(Call {
        direct: true,
        method: method.to_string(),
        args,
        reply,
    })
    .await
    .map_err(|_| anyhow::anyhow!("MCP closed"))?;
    Ok(serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(60), rx).await???,
    )?)
}
pub fn handle(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    m: &str,
    p: &[&str],
    d: &str,
    v: &V,
) -> Result<V> {
    let peers = a
        .mcp
        .peers
        .lock()
        .unwrap()
        .values()
        .filter(|p| p.dir.as_deref().is_none_or(|x| x == d))
        .map(|p| (p.name.clone(), p.tx.clone()))
        .collect::<HashMap<_, _>>();
    if m == "GET" && p == ["mcp", "resource"] {
        let mut out = json!({"resources":[],"templates":[]});
        for (name, tx) in peers {
            for (method, field, dest) in [
                ("resources/list", "resources", "resources"),
                ("resources/templates/list", "resourceTemplates", "templates"),
            ] {
                if let Ok(items) = rt.block_on(rpc(tx.clone(), method, json!({})))
                    && let Some(items) = items[field].as_array()
                {
                    for mut item in items.iter().filter(|v| v.is_object()).cloned() {
                        item["server"] = json!(name);
                        out[dest].as_array_mut().unwrap().push(item)
                    }
                }
            }
        }
        return Ok(scoped(d, out));
    }
    let ["experimental", "mcp", name, tail @ ..] = p else {
        bail!("Expected MCP name")
    };
    store::local_name(name)?;
    if let ("POST", ["app", op]) = (m, tail) {
        let session = storage::session(&a.db.lock().unwrap(), &store::key(v, "sessionID")?)?;
        ensure!(
            session["location"]["directory"] == d,
            "Session location mismatch"
        );
        let tx = peers.get(*name).context("Missing MCP server")?.clone();
        let out = match *op {
            "resource" => {
                let uri = store::key(v, "uri")?;
                let r = rt.block_on(rpc(tx, "resources/read", json!({"uri":uri})))?;
                json!({"server":name,"uri":uri,"contents":r["contents"]})
            }
            "call" => {
                let mut r=rt.block_on(rpc(tx,"tools/call",json!({"name":store::key(v,"name")?,"arguments":v.get("arguments").cloned().unwrap_or(json!({}))})))?;
                ensure!(r.is_object(), "Expected tool result");
                if r.get("isError").is_none() {
                    r["isError"] = json!(false)
                }
                r
            }
            _ => bail!("Invalid MCP app operation"),
        };
        return Ok(scoped(d, out));
    }
    let _lock = a.mcp.changes.lock().unwrap();
    let mut cfg = config(config_file(&a.root))?;
    match (m, tail) {
        ("PUT", []) => {
            ensure!(
                matches!(v["config"]["type"].as_str(), Some("local" | "remote")),
                "Invalid config"
            );
            cfg["mcp"][name] = v["config"].clone();
            cfg["mcp"][name]["enabled"] = json!(v["config"]["disabled"] != true)
        }
        ("DELETE", []) => {
            cfg["mcp"]
                .as_object_mut()
                .context("Missing server")?
                .remove(*name);
        }
        ("POST", [op @ ("connect" | "disconnect")]) => {
            ensure!(cfg["mcp"][name].is_object(), "Missing server");
            cfg["mcp"][name]["disabled"] = json!(*op == "disconnect");
            cfg["mcp"][name]["enabled"] = json!(*op == "connect")
        }
        _ => bail!("Invalid MCP operation"),
    }
    if let Some(cancel) = a.mcp.generations.lock().unwrap().remove(*name) {
        cancel.cancel()
    }
    a.mcp
        .peers
        .lock()
        .unwrap()
        .retain(|_, p| p.name != *name || p.dir.is_some());
    if cfg["mcp"][name]["enabled"] == true {
        let _guard = rt.enter();
        let _ready = start(a, name, &cfg["mcp"][name])?;
    }
    store::write_config(&a.root, &cfg)?;
    Ok(V::Null)
}
