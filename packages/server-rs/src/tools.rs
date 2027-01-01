//! Tool approvals. Only the authenticated prompt endpoint accepts live PC access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Legacy,
    Ask,
    Auto,
    Full,
}
impl Access {
    pub fn parse(v: &V) -> Result<Self> {
        if v.is_null() {
            return Ok(Self::Legacy);
        }
        Ok(match v.as_str() {
            Some("ask") => Self::Ask,
            Some("auto") => Self::Auto,
            Some("full") => Self::Full,
            _ => bail!("Invalid PC access mode"),
        })
    }
}
use super::*;
use opencode_ai::{ToolCallPart, ToolDefinition};
use tokio::sync::oneshot;
struct Pending {
    request: V,
    dir: String,
    sender: oneshot::Sender<bool>,
}
#[derive(Default)]
pub struct Approvals(Mutex<HashMap<String, Pending>>);
pub fn handle(a: &App, m: &str, path: &[&str], d: &str, v: &V) -> Result<V> {
    let mut map = a.approvals.0.lock().unwrap();
    map.retain(|_, p| !p.sender.is_closed());
    let items = |sid: Option<&str>| {
        V::Array(
            map.values()
                .filter(|p| sid.map_or(p.dir == d, |id| p.request["sessionID"] == id))
                .map(|p| p.request.clone())
                .collect(),
        )
    };
    match (m, path) {
        ("GET", ["permission", "request"]) => Ok(scoped(d, items(None))),
        ("GET", ["session", sid, "permission"]) => Ok(json!({"data":items(Some(sid))})),
        ("GET", ["session", sid, "permission", key]) => {
            let p = map
                .get(*key)
                .filter(|x| x.request["sessionID"] == *sid)
                .context("Missing permission request")?;
            Ok(json!({"data":p.request}))
        }
        ("POST", ["session", sid, "permission", key, "reply"]) => {
            let decision = v["decision"].as_str().context("Invalid decision")?;
            ensure!(
                matches!(decision, "once" | "always" | "reject"),
                "Invalid decision"
            );
            ensure!(
                map.get(*key)
                    .is_some_and(|p| p.request["sessionID"] == *sid),
                "Missing permission request"
            );
            ensure!(
                decision != "always" || map[*key].request["metadata"]["team"] != true,
                "Team approvals are single-use"
            );
            let p = map.remove(*key).unwrap();
            if decision == "always" {
                let db = a.db.lock().unwrap();
                let project = storage::session(&db, sid)?["projectID"].clone();
                let entry = id("ps");
                let resource = p.request["resources"][0]
                    .as_str()
                    .context("Missing permission resource")?;
                store::put(
                    &db,
                    "allow",
                    &entry,
                    &json!({"id":entry,"projectID":project,"action":p.request["action"],"resource":resource,"time":{"created":now(),"updated":now()}}),
                )?;
            }
            let reply = decision;
            a.notify(
                "permission.replied",
                &p.dir,
                json!({"sessionID":sid,"requestID":key,"reply":reply}),
            );
            let _ = p.sender.send(reply != "reject");
            Ok(V::Null)
        }
        _ => bail!("Unsupported permission action"),
    }
}
struct Guard<'a>(&'a App, String);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if let Some(p) = self.0.approvals.0.lock().unwrap().remove(&self.1) {
            self.0.notify(
                "permission.replied",
                &p.dir,
                json!({"sessionID":p.request["sessionID"],"requestID":self.1,"reply":"reject"}),
            );
        }
    }
}
pub async fn confirm(
    a: &App,
    sid: &str,
    mid: &str,
    d: &str,
    action: &str,
    resources: V,
    meta: V,
) -> Result<()> {
    let key = id("per");
    let req = json!({"id":key,"sessionID":sid,"action":if action.starts_with("Применить правку"){"bloodcode.patch"}else{action},"resources":resources,"save":[],
        "metadata":{"team":true,"directory":d,"input":meta},"source":{"type":"tool","id":key,"messageID":mid},"message":action});
    let (tx, rx) = oneshot::channel();
    a.approvals.0.lock().unwrap().insert(
        key.clone(),
        Pending {
            request: req.clone(),
            dir: d.into(),
            sender: tx,
        },
    );
    let _guard = Guard(a, key);
    a.notify("permission.asked", d, req);
    ensure!(
        tokio::time::timeout(Duration::from_secs(120), rx).await??,
        "Permission denied"
    );
    Ok(())
}
pub fn definitions(plan: bool) -> Vec<ToolDefinition> {
    let mut defs = vec![];
    for (name, desc, fields) in [
        (
            "list",
            "List a workspace directory. Use . for the root.",
            vec!["path"],
        ),
        (
            "read",
            "Read a UTF-8 workspace file using its relative path.",
            vec!["path"],
        ),
        (
            "write",
            "Create or replace a workspace file with the exact supplied UTF-8 text.",
            vec!["path", "content"],
        ),
        (
            "edit",
            "Replace a unique occurrence of oldText with newText.",
            vec!["path", "oldText", "newText"],
        ),
        (
            "shell",
            "Execute one shell command in the workspace after approval.",
            vec!["command"],
        ),
    ] {
        if plan && !matches!(name, "list" | "read") {
            continue;
        }
        let mut props = json!({});
        for k in &fields {
            props[*k] = json!({"type":"string"})
        }
        defs.push(ToolDefinition::new(name,desc,json!({"type":"object","properties":props,"required":fields,"additionalProperties":false})))
    }
    defs
}
fn field<'a>(v: &'a V, k: &str) -> Result<&'a str> {
    v[k].as_str().context("Invalid tool input")
}
fn local(
    root: &Path,
    name: &str,
    v: &V,
    guided: bool,
    previous: Option<&str>,
) -> Result<(String, Option<String>)> {
    let root = root.canonicalize()?;
    let rel = field(v, "path")?;
    let target = if name == "write" && !root.join(rel).exists() {
        let path = Path::new(rel);
        ensure!(
            !rel.contains(':') && !rel.contains('\0'),
            "Invalid file path"
        );
        let dir = files::resolve(
            &root,
            path.parent()
                .context("Expected filename")?
                .to_str()
                .context("Invalid folder")?,
        )?;
        let file = dir.join(path.file_name().context("Expected filename")?);
        ensure!(file.symlink_metadata().is_err(), "File exists");
        file
    } else {
        files::resolve(&root, rel)?
    };
    if name == "list" {
        return Ok((
            fs::read_dir(target)?
                .take(500)
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("\n"),
            None,
        ));
    }
    let read = || -> Result<String> {
        ensure!(
            target.is_file() && target.metadata()?.len() <= 128 * 1024,
            "Expected UTF-8 file up to 128 KiB"
        );
        Ok(fs::read_to_string(&target)?)
    };
    if name == "read" {
        let src = read()?;
        if !guided {
            return Ok((src, None));
        }
        return Ok((
            harness::workspace::snippet(&src, v)?,
            Some(harness::ledger::digest(&src)),
        ));
    }
    ensure!(
        !guided || name != "write" || !target.exists(),
        "File exists. Read it and use a unique edit instead."
    );
    let before = if guided && target.exists() {
        let digest = harness::ledger::digest(&read()?);
        ensure!(
            previous == Some(&digest),
            "Read the current file before writing. It was not read or has changed."
        );
        Some(digest)
    } else {
        None
    };
    let text = match name {
        "edit" => {
            let old = field(v, "oldText")?;
            let src = read()?;
            ensure!(
                !old.is_empty() && src.matches(old).count() == 1,
                "{}",
                harness::workspace::match_error(&src, old)
            );
            src.replacen(old, field(v, "newText")?, 1)
        }
        "write" => field(v, "content")?.to_owned(),
        _ => bail!("Unsupported tool"),
    };
    ensure!(text.len() <= 1024 * 1024, "File too large");
    let mut tmp = tempfile::NamedTempFile::new_in(target.parent().context("Missing folder")?)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    if guided {
        if let Some(expected) = before {
            ensure!(
                harness::ledger::digest(&read()?) == expected,
                "File changed during edit. Read it again."
            );
            tmp.persist(&target)?;
        } else {
            tmp.persist_noclobber(&target)?;
        }
        ensure!(
            fs::read(&target)? == text.as_bytes(),
            "Write uncertain. Read file again."
        );
        return Ok((
            format!("Saved {rel}. Disk content verified. Tests not run."),
            Some(harness::ledger::digest(&text)),
        ));
    }
    tmp.persist(target)?;
    Ok((format!("Saved {rel} ({} bytes)", text.len()), None))
}
async fn shell(d: &str, command: &str) -> Result<String> {
    let mut cmd = platform::command(&platform::shell(), command, false);
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        cmd.current_dir(d).kill_on_drop(true).output(),
    )
    .await??;
    Ok(format!(
        "Exit {:?}\n{}\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .chars()
    .take(32000)
    .collect())
}
pub async fn run(
    a: &Shared,
    turn: &inference::Turn,
    call: &ToolCallPart,
    plan: bool,
    mut ledger: Option<&mut harness::ledger::Ledger>,
) -> Result<String> {
    let (sid, mid, d) = (turn.sid.as_str(), turn.mid.as_str(), turn.d.as_str());
    let name = match call.name.as_str() {
        "get_errors" | "run_tests" => "shell",
        other => other,
    };
    let input = &call.input;
    let extension = harness::extensions::handles(name);
    ensure!(
        !extension || ledger.is_some(),
        "Integration tools require the local harness"
    );
    ensure!(
        !plan
            || matches!(name, "list" | "read")
            || harness::workspace::is_search(name)
            || harness::extensions::read_only(name),
        "Read-only agent"
    );
    let key = id("per");
    let resource = input[if name == "shell" {
        "command"
    } else if extension && input["url"].is_string() {
        "url"
    } else if extension && input["query"].is_string() {
        "query"
    } else if extension {
        "name"
    } else {
        "path"
    }]
    .as_str()
    .unwrap_or(name);
    let request = json!({"id":key,"sessionID":sid,"action":name,"resources":[resource],"metadata":{"input":input,"directory":d},
        "source":{"type":"tool","messageID":mid,"id":call.id},"message":format!("{} in {}: {}",name,d,input)});
    let diagnostic = name == "shell" && harness::readonly(&turn.agent, &turn.task);
    if !permitted(a, sid, name, resource, turn.access)?
        || diagnostic
        // A newly registered stdio command also runs at future profile launches.
        || (name=="mcp_connect" && input.get("command").is_some())
        || (turn.access == Access::Legacy && ledger.is_some() && name == "shell")
    {
        if ledger.is_some() {
            a.notify(
                "session.step.phase",
                d,
                json!({"sessionID":sid,"phase":"approval"}),
            );
        }
        let (tx, rx) = oneshot::channel();
        a.approvals.0.lock().unwrap().insert(
            key.clone(),
            Pending {
                sender: tx,
                request: request.clone(),
                dir: d.into(),
            },
        );
        let _guard = Guard(a, key);
        a.notify("permission.asked", d, request);
        ensure!(
            tokio::time::timeout(Duration::from_secs(120), rx).await??,
            "Permission denied"
        );
    }
    if ledger.is_some() {
        a.notify(
            "session.step.phase",
            d,
            json!({"sessionID":sid,"phase":"tool"}),
        );
    }
    match name {
        "shell" => {
            let result = shell(d, field(input, "command")?).await;
            if let Some(l) = ledger.as_mut() {
                l.reads.clear();
                let status = result
                    .as_ref()
                    .ok()
                    .and_then(|s| s.lines().next())
                    .unwrap_or("execution failed or timed out");
                let exit = status
                    .strip_prefix("Exit Some(")
                    .and_then(|s| s.strip_suffix(')'))
                    .and_then(|s| s.parse::<i32>().ok());
                l.commands
                    .push(json!({"status":status,"exit":exit,"tool":call.name}));
            }
            result
        }
        n if harness::workspace::is_search(n) => {
            let root = d.to_owned();
            let c = call.clone();
            let a = a.clone();
            tokio::task::spawn_blocking(move || {
                harness::workspace::search(&a.index, &root, &c.name, &c.input, None)
            })
            .await?
        }
        "list" | "read" | "write" | "edit" => {
            let root = PathBuf::from(d);
            let mut call = call.clone();
            if name == "read"
                && let Some(l) = ledger.as_ref()
            {
                call.input["_focus"] = json!(l.focus);
            }
            let guided = ledger.is_some();
            let prev = ledger.as_ref().and_then(|l| l.reads.get(resource)).cloned();
            let (result, digest) = tokio::task::spawn_blocking(move || {
                local(&root, &call.name, &call.input, guided, prev.as_deref())
            })
            .await??;
            if let (Some(l), Some(digest)) = (ledger, digest) {
                l.uncertain.remove(resource);
                l.reads.insert(resource.to_string(), digest.clone());
                if name != "read" {
                    l.writes.insert(resource.to_string(), digest);
                    l.commands.clear();
                }
            }
            if matches!(name, "write" | "edit") {
                a.index.clear();
                a.notify("file.edited", d, json!({"file":resource}));
            }
            Ok(result)
        }
        _ if extension => harness::extensions::execute(a, turn, name, input, plan).await,
        _ => a.mcp.call(d, name, input).await,
    }
}
fn permitted(a: &App, sid: &str, action: &str, resource: &str, access: Access) -> Result<bool> {
    let db = a.db.lock().unwrap();
    let s = storage::session(&db, sid)?;
    if let Some(rules) = s["permissions"].as_array() {
        // A bulk text search must not bypass a narrower read denial.
        if harness::workspace::is_search(action) {
            ensure!(
                !rules.iter().any(|rule| rule["effect"] == "deny"
                    && matches!(rule["action"].as_str(), Some("read" | "list" | "*"))),
                "Permission denied by session for project search"
            );
        }
        for r in rules.iter().rev() {
            if (r["action"] == action || r["action"] == "*")
                && (r["resource"] == resource || r["resource"] == "*")
            {
                ensure!(r["effect"] != "deny", "Permission denied by session");
                if r["effect"] == "ask" {
                    return Ok(false);
                }
                break;
            }
        }
    }
    // A session rule always takes priority over the desktop preference. Auto
    // accepts only reads through the project path and reparse point checks.
    #[cfg(any(target_os = "macos", feature = "blood-core"))]
    if access != Access::Legacy {
        let mode = match access {
            Access::Ask => 1,
            Access::Auto => 2,
            Access::Full => 3,
            _ => 0,
        };
        let safe = mode == 2
            && (harness::workspace::is_search(action)
                || (matches!(action, "list" | "read")
                    && s["location"]["directory"]
                        .as_str()
                        .is_some_and(|dir| patch::target(dir, resource).is_ok())));
        return Ok(blood::allow(mode, safe));
    }
    #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
    match access {
        Access::Ask => return Ok(false),
        Access::Auto => {
            if harness::workspace::is_search(action) {
                return Ok(true);
            }
            return Ok(matches!(action, "list" | "read")
                && s["location"]["directory"]
                    .as_str()
                    .is_some_and(|dir| patch::target(dir, resource).is_ok()));
        }
        Access::Full => return Ok(true),
        Access::Legacy => {}
    }
    Ok(
        matches!(action, "list" | "read" | "shell" | "edit" | "write")
            && store::list(&db, "allow")?.iter().any(|p| {
                p["projectID"] == s["projectID"]
                    && p["action"] == action
                    && p["resource"] == resource
            }),
    )
}
pub fn saved(a: &App, m: &str, p: &[&str], q: &Query, v: &V) -> Result<V> {
    let db = a.db.lock().unwrap();
    match (m, p) {
        ("GET", []) => Ok(store::data(V::Array(
            store::list(&db, "allow")?
                .into_iter()
                .filter(|p| q.get("projectID").is_none_or(|k| p["projectID"] == *k))
                .collect(),
        ))),
        ("PATCH", [k]) => {
            let mut entry = store::need(&db, "allow", k)?;
            store::merge(&mut entry, v, &["action", "resource"]);
            ensure!(
                entry["action"].is_string() && entry["resource"].is_string(),
                "Invalid permission"
            );
            entry["time"]["updated"] = json!(now());
            store::put(&db, "allow", k, &entry)?;
            Ok(store::data(entry))
        }
        ("DELETE", [k]) => {
            ensure!(store::del(&db, "allow", k)?, "Missing permission");
            Ok(V::Null)
        }
        _ => bail!("Unsupported permission operation"),
    }
}
pub async fn ask(a: &App, sid: &str, v: V) -> Result<V> {
    let dir = store::key(
        &storage::session(&a.db.lock().unwrap(), sid)?["location"],
        "directory",
    )?;
    let action = store::key(&v, "action")?;
    let key = v["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| id("per"));
    let resources = v["resources"].as_array().context("Expected resources")?;
    ensure!(!resources.is_empty(), "Empty resources");
    let mut approved = true;
    for r in resources {
        match permitted(
            a,
            sid,
            &action,
            r.as_str().context("Invalid resource")?,
            Access::Legacy,
        ) {
            Ok(true) => {}
            Ok(false) => approved = false,
            Err(_) => return Ok(store::data(json!({"id":key,"effect":"deny"}))),
        }
    }
    if !approved {
        let mut request = v;
        request["id"] = json!(key);
        request["sessionID"] = json!(sid);
        let (tx, rx) = oneshot::channel();
        {
            let mut map = a.approvals.0.lock().unwrap();
            ensure!(!map.contains_key(&key), "Permission already pending");
            map.insert(
                key.clone(),
                Pending {
                    sender: tx,
                    request: request.clone(),
                    dir: dir.clone(),
                },
            );
        }
        let _guard = Guard(a, key.clone());
        a.notify("permission.asked", &dir, request);
        approved = matches!(
            tokio::time::timeout(Duration::from_secs(120), rx).await,
            Ok(Ok(true))
        );
    }
    Ok(store::data(
        json!({"id":key,"effect":if approved{"allow"}else{"deny"}}),
    ))
}
