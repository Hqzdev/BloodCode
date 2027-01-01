//! Local BloodCode service. Never opens the standard installation's database.
mod assets;
mod automation;
#[cfg(any(target_os = "macos", feature = "blood-core"))]
#[path = "../../blood-macos/bridge.rs"]
mod blood;
mod browser;
mod catalog;
mod connect;
mod credentials;
mod diagnostics;
mod effort;
mod files;
mod harness;
mod inference;
mod machine;
mod mcp;
mod media;
mod mobile;
mod patch;
mod platform;
mod profile;
mod sessions;
mod shell;
mod storage;
mod store;
mod team;
mod terminal;
mod tools;
mod update;
mod workers;

use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::get as get_route,
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "-native");
type Shared = Arc<App>;
type Query = HashMap<String, String>;
struct App {
    pool: team::Pool,
    services: workers::Services,
    tickets: mobile::Tickets,
    attempts: Mutex<HashMap<String, V>>,
    locations: Mutex<std::collections::BTreeSet<String>>,
    machines: machine::Registry,
    browser: browser::Registry,
    auth: String,
    info: V,
    root: PathBuf,
    db: Mutex<Connection>,
    events: broadcast::Sender<Arc<str>>,
    stop: CancellationToken,
    jobs: Mutex<HashMap<String, CancellationToken>>,
    models: std::sync::RwLock<Arc<inference::Catalog>>,
    watches: files::Watches,
    approvals: tools::Approvals,
    mcp: mcp::Registry,
    shells: shell::Registry,
    terminals: terminal::Registry,
    index: files::Index,
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::now_v7().simple())
}
fn path_str(p: &Path) -> String {
    p.to_string_lossy().trim_start_matches(r"\\?\").to_owned()
}
// Existing profiles keep reading and updating their previous configuration until a
// BloodCode configuration is explicitly created. Never overwrite a user's old file on upgrade.
fn config_file(root: &Path) -> PathBuf {
    let file = root.join("config/bloodcode/bloodcode.json");
    let previous = root.join("config/opencode/opencode.json");
    if !file.exists() && previous.is_file() {
        previous
    } else {
        file
    }
}
fn config(file: PathBuf) -> Result<V> {
    match fs::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e.into()),
    }
}
fn query(uri: &Uri) -> Query {
    url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
        .into_owned()
        .collect()
}
fn dir(q: &Query) -> Result<String> {
    if let Some(d) = q.get("location[directory]").or(q.get("directory")) {
        return Ok(d.clone());
    }
    if let Some(l) = q.get("location") {
        if let Ok(v) = serde_json::from_str::<V>(l)
            && let Some(d) = v["directory"].as_str()
        {
            return Ok(d.to_owned());
        }
        if Path::new(l).is_absolute() {
            return Ok(l.clone());
        }
    }
    Ok(path_str(&env::current_dir()?))
}
fn scoped(d: &str, data: V) -> V {
    json!({"location":{"directory":d},"data":data})
}
fn error(s: StatusCode, m: &str) -> Response {
    (
        s,
        Json(json!({"name":"NativeError","data":{"message":m},"message":m})),
    )
        .into_response()
}
fn allowed(a: &App, h: &HeaderMap) -> bool {
    !h.contains_key("origin")
        && (h
            .get("authorization")
            .is_some_and(|v| bool::from(v.as_bytes().ct_eq(a.auth.as_bytes())))
            || mobile::auth(a, h))
}
impl App {
    fn publish(&self, event: V) {
        let _ = self.events.send(Arc::from(event.to_string()));
    }
    fn notify(&self, kind: &str, d: &str, data: V) {
        self.publish(json!({"id":id("evt"),"type":kind,"location":{"directory":d},"created":now(),"data":data}));
    }
}
fn sse(a: Shared, q: &Query) -> Response {
    let mut rx = a.events.subscribe();
    let types = q.get("types").cloned();
    let stream = async_stream::stream! {
        let connected=json!({"id":id("evt"),"type":"server.connected","data":{"stream":id("stream")}});
        yield Ok::<_,std::convert::Infallible>(Event::default().data(connected.to_string()));
        let mut tick=tokio::time::interval(Duration::from_secs(10));tick.tick().await;
        loop {
            tokio::select!{
                _=a.stop.cancelled()=>break,
                _=tick.tick()=>yield Ok(Event::default().data(json!({"id":id("evt"),"type":"server.heartbeat","data":{}}).to_string())),
                ev=rx.recv()=>match ev{
                    Ok(s)=>{
                        if let Some(t)=&types && !t.is_empty() && let Ok(v)=serde_json::from_str::<V>(&s)
                            && !t.split(',').any(|k|v["type"]==k){continue}
                        yield Ok(Event::default().data(&*s))
                    },
                    Err(_)=>break, // reconnect to resynchronise on lag
                }
            }
        }
    };
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}
async fn route(
    State(a): State<Shared>,
    method: Method,
    uri: Uri,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    if method == Method::GET
        && !h.contains_key("origin")
        && let Some(code) = uri.path().strip_prefix("/auth/connect/")
    {
        return match mobile::exchange(&a, code) {
            Ok(x) => Json(x).into_response(),
            Err(_) => error(StatusCode::UNAUTHORIZED, "Invalid or expired code"),
        };
    }
    if !allowed(&a, &h)
        && !(method == Method::GET
            && uri.path() == "/api/experimental/machine/file/read"
            && machine::has_ticket(&a, &uri))
    {
        return error(
            StatusCode::UNAUTHORIZED,
            "Local service authentication required",
        );
    }
    let p = uri.path().trim_end_matches('/');
    if env::var_os("OPENCODE_NATIVE_TRACE").is_some() {
        eprintln!("{method} {p}")
    }
    let q = query(&uri);
    if q.contains_key("update")
        && ((method == Method::GET && p == "/api/info")
            || (method == Method::POST && p == "/api/dispose"))
        && (!a.jobs.lock().unwrap().is_empty() || a.shells.busy() || a.terminals.busy())
    {
        return error(
            StatusCode::CONFLICT,
            "Finish active jobs and close terminals first",
        );
    }
    if method == Method::GET {
        match p {
            "/api/info" => return Json(a.info.clone()).into_response(),
            "/api/event" => return sse(a, &q),
            _ => {}
        }
    }
    if method == Method::POST && p == "/api/dispose" {
        a.stop.cancel();
        return StatusCode::NO_CONTENT.into_response();
    }
    if p == "/api/experimental/fs/write" && method == Method::POST {
        return match tokio::task::spawn_blocking(move || files::write(&a, &q, &body)).await {
            Ok(Ok(v)) => Json(v).into_response(),
            Ok(Err(e)) => error(StatusCode::BAD_REQUEST, &e.to_string()),
            Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "File worker failed"),
        };
    }
    let media = method == Method::POST && p == "/api/experimental/blob";
    let value = if body.is_empty() || media {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid JSON"),
        }
    };
    let segments: Vec<_> = p.trim_start_matches('/').split('/').collect();
    if method == Method::GET
        && matches!(
            segments.as_slice(),
            ["api", "model"]
                | ["api", "model", "default"]
                | ["api", "experimental", "session", _, "context", "usage"]
        )
    {
        let catalog = a.models.read().unwrap().clone();
        catalog.refresh().await;
    }
    if method == Method::POST {
        if let ["api", "session", sid, "permission"] = segments.as_slice() {
            return match tools::ask(&a, sid, value).await {
                Ok(x) => Json(x).into_response(),
                Err(e) => error(StatusCode::BAD_REQUEST, &e.to_string()),
            };
        }
        if let ["api", "experimental", "session", sid, "wait"] = segments.as_slice() {
            while a.jobs.lock().unwrap().contains_key(*sid) {
                if a.stop.is_cancelled() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
            return StatusCode::NO_CONTENT.into_response();
        }
        if matches!(
            segments.as_slice(),
            ["api", "session", _, "generate"]
                | ["api", "experimental", "generate", "text"]
                | ["api", "experimental", "generate"]
        ) {
            let session = (segments[1] == "session").then(|| segments[2].to_string());
            return match tokio::time::timeout(
                Duration::from_secs(180),
                inference::standalone(&a, session, value),
            )
            .await
            {
                Ok(Ok(v)) => Json(v).into_response(),
                Ok(Err(e)) => error(StatusCode::BAD_REQUEST, &e.to_string()),
                Err(_) => error(StatusCode::GATEWAY_TIMEOUT, "Provider timeout"),
            };
        }
    }
    let path = p.to_string();
    let rt = tokio::runtime::Handle::current();
    let result = tokio::task::spawn_blocking(move || -> Result<Response> {
        let d = dir(&q)?;
        let segments: Vec<_> = path.trim_start_matches('/').split('/').collect();
        let ["api", rest @ ..] = segments.as_slice() else {
            bail!("Unsupported route")
        };
        let m = method.as_str();
        if matches!(
            rest,
            ["location"] | ["fs", ..] | ["session"] | ["experimental", "fs", ..]
        ) && Path::new(&d).is_absolute()
        {
            a.locations.lock().unwrap().insert(d.clone());
        }
        let data = match (m, rest) {
            (_, ["session", sid, "agent-runs", tail @ ..]) => {
                team::route(&a, &rt, m, sid, tail, &q, &value)?
            }
            ("POST", ["experimental", "browser", "tunnel", op]) => browser::handle(&a, op, &value)?,
            (_, ["experimental", "machine", tail @ ..]) => {
                return machine::handle(&a, &rt, m, tail, &q, &value);
            }
            (_, ["debug", tail @ ..]) => diagnostics::handle(&a, m, tail, &d)?,
            ("GET", ["experimental", "session", sid, "log"]) => {
                return diagnostics::log(a, sid.to_string(), &q);
            }
            (_, ["mcp", "resource"] | ["experimental", "mcp", ..]) => {
                mcp::handle(&a, &rt, m, rest, &d, &value)?
            }
            (
                _,
                [
                    "integration",
                    _,
                    "connect",
                    "command" | "external" | "oauth",
                    ..,
                ]
                | ["experimental", "integration", "wellknown"],
            ) => connect::handle(&a, &rt, m, rest, &d, &value)?,
            (_, ["experimental", tail @ ..])
                if matches!(tail.first(), Some(&("generate" | "voice"))) =>
            {
                return media::handle(&a, &rt, m, tail, &value);
            }
            (_, ["experimental", "automation", tail @ ..]) => {
                automation::handle(&a, &rt, m, tail, &d, &q, &value)?
            }
            ("POST", ["pair"]) => {
                json!({"code":a.tickets.issue("pair",120,V::Null)?,"expires_in":120})
            }
            (_, ["experimental", "push", tail @ ..]) => mobile::handle(&a, m, tail, &value)?,
            ("GET", ["config"]) => json!([{"type":"directory","path":catalog::folder(&a)}]),
            (_, ["credential" | "integration", ..]) => {
                credentials::handle(&a, m, rest, &d, &value)?
            }
            (_, ["permission", "saved", tail @ ..]) => tools::saved(&a, m, tail, &q, &value)?,
            (_, ["experimental", "session", sid, "terminal", tail @ ..]) => {
                terminal::session_terminal(&a, m, sid, tail, &value, &q)?
            }
            (_, ["experimental", "persistent-pty", tail @ ..]) => {
                terminal::persistent(&a, m, tail, &value)?
            }
            ("GET", ["experimental", "job"]) => shell::jobs(&a, &q, None)?,
            ("POST", ["experimental", "job", jid, "cancel"]) => shell::jobs(&a, &q, Some(jid))?,
            ("GET", ["experimental", "skill", k, "file", tail @ ..]) => {
                return catalog::skill_file(&a, &d, k, tail);
            }
            ("GET", ["experimental", "plugin", k, "gui", "bundle"]) => {
                return catalog::bundle(&a, k);
            }
            (
                _,
                [
                    "command" | "skill" | "reference" | "plugin" | "rpc" | "websearch",
                    ..,
                ]
                | ["location", "reload"]
                | [
                    "experimental",
                    "flag" | "config" | "usage" | "migration",
                    ..,
                ],
            ) => catalog::handle(&a, m, rest, &q, &d, &value)?,
            ("POST" | "DELETE", ["worktree", p @ ..]) => catalog::worktree(&a, m, p, &value)?,
            ("GET", ["form"]) => sessions::form(&a, m, None, &[], &d, &q, &value)?,
            (_, ["session", sid, "form", tail @ ..]) => {
                sessions::form(&a, m, Some(sid), tail, &d, &q, &value)?
            }
            ("GET", ["experimental", "session", "stats"]) => sessions::stats(&a, &q)?,
            (_, ["experimental", "session", sid, tail @ ..])
                if !tail.is_empty() && !matches!(tail.first(), Some(&"export")) =>
            {
                sessions::handle(&a, &rt, m, sid, tail, &q, &value)?
            }
            (_, ["session", sid, tail @ ..])
                if matches!(
                    tail.first(),
                    Some(
                        &("inbox"
                            | "revert"
                            | "compact"
                            | "background"
                            | "environment"
                            | "command"
                            | "diff")
                    )
                ) =>
            {
                sessions::handle(&a, &rt, m, sid, tail, &q, &value)?
            }
            ("POST", ["experimental", "space", op]) => assets::space(&a, op, &value)?,
            (_, ["experimental", tail @ ..])
                if matches!(
                    tail,
                    ["media", _] | ["blob", _, "content"] | ["artifacts", _, "view", ..]
                ) || media =>
            {
                return assets::raw_request(&a, m, tail, &q, &h, &body);
            }
            (_, ["experimental", tail @ ..])
                if matches!(tail.first(), Some(&("blob" | "artifacts"))) =>
            {
                assets::handle(&a, m, tail, &q, &d, &value)?
            }

            ("GET", ["config", "shell"]) => platform::shells(),
            ("GET", ["mcp"]) => scoped(&d, a.mcp.list(&d)),
            ("POST", ["experimental", "client-mcp", "token"]) => a.mcp.ticket(&q, &d)?,
            (_, ["permission", "request"] | ["session", _, "permission", ..]) => {
                tools::handle(&a, m, rest, &d, &value)?
            }
            ("GET", ["worktree"]) => files::worktree(&a, &q)?,
            ("GET", [k @ ("agent" | "model" | "provider")]) => {
                scoped(&d, a.models.read().unwrap().list(k))
            }
            ("GET", ["model", "default"]) => {
                scoped(&d, a.models.read().unwrap().list("model")[0].clone())
            }
            ("GET", [k @ ("agent" | "provider"), key]) => {
                let values = a.models.read().unwrap().list(k);
                let val = values
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|v| v["id"] == *key)
                    .context("Missing catalog entry")?;
                scoped(&d, val.clone())
            }
            ("POST" | "DELETE", ["experimental", "fs", "watch"]) => {
                files::watch(&a, m, &d, &value)?
            }
            (_, ["fs" | "vcs", ..]) => return files::handle(&a, m, rest, &q, &d),
            (_, ["shell", ..] | ["session", _, "shell"]) => {
                shell::handle(&a, &rt, m, rest, &d, &q, &value)?
            }
            (_, ["pty", tail @ ..]) => terminal::handle(&a, m, tail, &d, &value)?,
            ("POST", ["session", sid, "prompt"]) => inference::submit(
                &a,
                &rt,
                sid,
                &value,
                tools::Access::parse(&value["pcAccess"])?,
            )?,
            ("POST", ["session", sid, "interrupt"]) => {
                if let Some(j) = a.jobs.lock().unwrap().get(*sid) {
                    j.cancel()
                }
                V::Null
            }
            ("GET", ["session", "active"]) => inference::active(&a),
            _ => storage::handle(&a, m, rest, &q, &d, &value)?,
        };
        if data.is_null() {
            Ok(StatusCode::NO_CONTENT.into_response())
        } else {
            Ok(Json(data).into_response())
        }
    })
    .await;
    match result {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            let message = e.to_string();
            let code = if message.starts_with("Unsupported") {
                StatusCode::NOT_IMPLEMENTED
            } else if message.starts_with("Busy") {
                StatusCode::CONFLICT
            } else if matches!(
                e.downcast_ref::<rusqlite::Error>(),
                Some(rusqlite::Error::QueryReturnedNoRows)
            ) || message.starts_with("Missing")
            {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            if env::var_os("OPENCODE_NATIVE_TRACE").is_some() {
                eprintln!("{code} {message}")
            }
            error(code, &message)
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Request worker failed"),
    }
}

fn profile_root() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let root = blood::profile().map_err(anyhow::Error::msg)?;
    #[cfg(not(target_os = "macos"))]
    let root = env::var_os("BLOODCODE_PROFILE")
        .or_else(|| env::var_os("OPENCODE_NATIVE_PROFILE"))
        .map(PathBuf::from)
        .or_else(|| platform::support().ok().map(|p| p.join("BloodCode")))
        .context("No native profile")?;
    ensure!(root.is_absolute(), "Expected absolute profile path");
    Ok(root)
}

#[tokio::main(worker_threads = 4)]
async fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if let [flag, op] = args.as_slice()
        && flag == "--bloodcode-profile"
    {
        return profile::run(op);
    }
    if args.first().is_some_and(|arg| arg == "--bloodcode-update") {
        let result = tokio::task::spawn_blocking(move || update::run(&args[1..])).await?;
        if let Err(e) = &result {
            println!("error {}", e.to_string().replace(['\n', '\r'], " "));
        }
        return result;
    }
    if let [flag, kind] = args.as_slice()
        && flag == "--worker"
    {
        return workers::serve(kind).await;
    }
    if args.iter().any(|x| x == "--version" || x == "-v") {
        println!("{VERSION}");
        return Ok(());
    }
    let root = profile_root()?;
    let state = root.join("state/opencode");
    let reg = state.join("service.json");
    if args.first().is_none_or(|x| x != "serve") {
        println!("bloodcode-server serve --service [--port 0]");
        return Ok(());
    }
    #[cfg(unix)]
    if !root.exists() {
        platform::private_dir(&root)?;
    }
    profile::restore(&root)?;
    platform::private_dir(&state)?;
    for dir in [
        "config/bloodcode",
        "state/opencode",
        "data/opencode",
        "cache/tmp",
    ] {
        fs::create_dir_all(root.join(dir))?
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state.join("native.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock).context("Native profile already in use")?;
    let service = root.join("config/bloodcode/service.json");
    let cfg = config(if service.exists() {
        service
    } else {
        root.join("config/opencode/service.json")
    })?;
    let port = if let Some(p) = args.windows(2).find(|p| p[0] == "--port") {
        p[1].parse::<u16>()?
    } else {
        u16::try_from(cfg["port"].as_u64().unwrap_or_default())?
    };
    let db = storage::open(&root.join("data/opencode/opencode.db"))?;
    store::init(&db)?;
    team::init(&db)?;
    credentials::init(&db)?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let url = format!("http://{}", listener.local_addr()?);
    let password = Uuid::new_v4().simple().to_string();
    let pid = std::process::id();
    let info = json!({"product":"BloodCode","version":VERSION,"pid":pid,"hostname":env::var("COMPUTERNAME").unwrap_or_default(),"urls":[url],"paths":{"tmp":root.join("cache/tmp")},"capabilities":{"persistentPty":false}});
    let stop = CancellationToken::new();
    let app = Arc::new(App {
        pool: Default::default(),
        services: Default::default(),
        tickets: Default::default(),
        attempts: Default::default(),
        locations: Default::default(),
        machines: Default::default(),
        browser: Default::default(),
        auth: format!("Basic {}", STANDARD.encode(format!("opencode:{password}"))),
        info,
        models: std::sync::RwLock::new(Arc::new(inference::Catalog::new(&root, &db)?)),
        db: Mutex::new(db),
        root,
        stop: stop.clone(),
        events: broadcast::channel(2048).0,
        jobs: Default::default(),
        watches: Default::default(),
        approvals: Default::default(),
        mcp: Default::default(),
        shells: Default::default(),
        terminals: Default::default(),
        index: Default::default(),
    });
    let owner = Arc::downgrade(&app);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let Some(app) = owner.upgrade() else { break };
            app.services.cleanup();
        }
    });
    automation::start(&app)?;
    mobile::listen(&app);
    mcp::start_local(&app)?;
    let backup_thread = profile::watch(&app)?;
    let router = Router::new()
        .route(
            "/api/experimental/browser/tunnel",
            get_route(browser::connect),
        )
        .route("/api/experimental/machine/link", get_route(machine::link))
        .route("/api/experimental/client-mcp", get_route(mcp::connect))
        .route(
            "/api/experimental/persistent-pty/{pty}/connect",
            get_route(terminal::connect),
        )
        .route("/api/pty/{pty}/connect", get_route(terminal::connect))
        .fallback(route)
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(app.clone());
    let mut tmp = tempfile::NamedTempFile::new_in(&state)?;
    write!(
        tmp,
        "{}",
        json!({"id":id("srv"),"version":VERSION,"pid":pid,"password":password,"url":url})
    )?;
    // Concurrent discovery can briefly hold service.json open on Windows.
    // Keep the previous registration intact until the atomic replace succeeds.
    for attempt in 0..=5 {
        match tmp.persist(&reg) {
            Ok(_) => break,
            Err(e) if attempt < 5 && matches!(e.error.raw_os_error(), Some(5 | 32 | 33)) => {
                tmp = e.file;
                tokio::time::sleep(Duration::from_millis(4 << attempt)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
    println!("BloodCode server listening on {url}");
    let shutdown = async move {
        tokio::select! {_=stop.cancelled()=>{},_=tokio::signal::ctrl_c()=>stop.cancel()}
    };
    let serving = async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(shutdown)
            .await
    };
    tokio::pin!(serving);
    let result = tokio::select! {
        r=&mut serving=>r,
        _=app.stop.cancelled()=>tokio::time::timeout(Duration::from_secs(2),&mut serving).await.unwrap_or(Ok(())),
    };
    terminal::close_all(&app);
    if let Some(worker) = backup_thread {
        app.stop.cancel();
        worker.thread().unpark();
        let _ = worker.join();
    }
    let _ = fs::remove_file(reg);
    result?;
    Ok(())
}
