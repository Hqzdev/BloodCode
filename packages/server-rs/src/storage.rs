use super::*;
use rusqlite::{Row, params_from_iter, types::Value as Sql};

pub fn open(file: &Path) -> Result<Connection> {
    let db = Connection::open(file)?;
    db.busy_timeout(Duration::from_secs(4))?;
    let tag: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    if tag == 0 {
        let count: i64 = db.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table'",
            [],
            |r| r.get(0),
        )?;
        ensure!(
            count == 0,
            "Refusing to modify an existing non-native database"
        );
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(include_str!("schema.sql"))?;
        tx.execute_batch("PRAGMA application_id=1330532947; PRAGMA user_version=1;
        CREATE INDEX session_page ON session_v2(time_updated,id);
        CREATE INDEX roots_page ON session_v2(time_updated,id) WHERE parent_id IS NULL AND time_archived IS NULL;
        CREATE INDEX project_path ON project(worktree);
        CREATE INDEX session_dir ON session_v2(directory,time_updated,id);")?;
        tx.commit()?;
    } else {
        ensure!(
            tag == 1330532947
                && db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 1,
            "Wrong database or incompatible database version"
        );
    }
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-8192;")?;
    db.execute("UPDATE session_v2 SET time_idle=? WHERE time_busy IS NOT NULL AND (time_idle IS NULL OR time_idle<time_busy)",[now()])?;
    Ok(db)
}
pub fn tokens(input: i64, output: i64) -> V {
    json!({"input":input,"output":output,"reasoning":0,"cache":{"read":0,"write":0}})
}
pub fn clean(mut v: V) -> V {
    if let Some(m) = v.as_object_mut() {
        m.retain(|_, x| !x.is_null())
    }
    v
}
fn stored(v: &V) -> Option<String> {
    (!v.is_null()).then(|| v.to_string())
}
fn parse(s: Option<String>) -> V {
    s.and_then(|x| serde_json::from_str(&x).ok())
        .unwrap_or_default()
}
fn disk(d: &str) -> String {
    #[cfg(windows)]
    return d.replace('\\', "/");
    #[cfg(not(windows))]
    d.to_owned()
}
fn native(d: &str) -> String {
    d.replace('/', std::path::MAIN_SEPARATOR_STR)
}
fn project_row(r: &Row) -> rusqlite::Result<V> {
    let s = |k: &str| r.get::<_, Option<String>>(k);
    let t = |k: &str| r.get::<_, Option<i64>>(k);
    let icon = clean(
        json!({"color":s("icon_color")?,"url":s("icon_url")?,"override":s("icon_url_override")?}),
    );
    Ok(clean(
        json!({"id":s("id")?,"canonical":native(&r.get::<_,String>("worktree")?),"vcs":s("vcs")?,"name":s("name")?,"commands":parse(s("commands")?),
    "icon":if icon==json!({}){V::Null}else{icon},"sandboxes":parse(s("sandboxes")?),"time":clean(json!({"created":t("time_created")?,"updated":t("time_updated")?,"active":t("time_active")?,"archived":t("time_archived")?}))}),
    ))
}
pub fn project(db: &Connection, d: &str) -> Result<V> {
    ensure!(
        Path::new(d).is_absolute() && Path::new(d).is_dir(),
        "Missing project directory"
    );
    let path = Path::new(d);
    let git = path.ancestors().find(|x| x.join(".git").exists());
    let root = disk(&path_str(git.unwrap_or(path)));
    let get = || {
        db.query_row(
            "SELECT * FROM project WHERE worktree=? COLLATE NOCASE LIMIT 1",
            [&root],
            project_row,
        )
    };
    if let Some(p) = get().optional()? {
        return Ok(p);
    }
    db.execute("INSERT INTO project(id,worktree,vcs,time_created,time_updated,time_active,sandboxes) VALUES(?,?,?,?4,?4,?4,'[]')",params![Uuid::new_v4().simple().to_string(),root,git.map(|_|"git"),now()])?;
    Ok(get()?)
}
const SESSION_COLUMNS: &str = "id,project_id,parent_id,cost,title,path,directory,tokens_input,tokens_output,tokens_reasoning,tokens_cache_read,tokens_cache_write,metadata,agent,model,permission,time_created,time_updated,time_busy,time_idle,time_viewed,time_archived,idle_outcome,revert";
fn info(r: &Row) -> rusqlite::Result<V> {
    let s = |k: usize| r.get::<_, Option<String>>(k);
    let t = |k: usize| r.get::<_, Option<i64>>(k);
    let times = clean(
        json!({"created":t(16)?,"updated":t(17)?,"busy":t(18)?,"idle":t(19)?,"viewed":t(20)?,"archived":t(21)?}),
    );
    Ok(clean(
        json!({"id":s(0)?,"projectID":s(1)?,"parentID":s(2)?,"cost":r.get::<_,f64>(3)?,
      "time":times,"title":s(4)?,"subpath":s(5)?,"location":{"directory":native(&r.get::<_,String>(6)?)},
      "tokens":{"input":t(7)?,"output":t(8)?,"reasoning":t(9)?,"cache":{"read":t(10)?,"write":t(11)?}},
      "outcome":s(22)?,"revert":parse(s(23)?),"metadata":parse(s(12)?),"agent":s(13)?,"model":parse(s(14)?),"permissions":parse(s(15)?)}),
    ))
}
pub fn session(db: &Connection, sid: &str) -> Result<V> {
    Ok(db
        .prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM session_v2 WHERE id=?"
        ))?
        .query_row([sid], info)?)
}
pub(crate) fn message(db: &Connection, r: &Row) -> rusqlite::Result<V> {
    let mut v = parse(r.get("data")?);
    if v["content"].as_array().is_some_and(Vec::is_empty) {
        let id: String = r.get("id")?;
        let mut parts =
            db.prepare_cached("SELECT data FROM session_part WHERE message_id=? ORDER BY ordinal")?;
        v["content"] = V::Array(
            parts
                .query_map([id], |row| Ok(parse(row.get(0)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    v["id"] = V::String(r.get("id")?);
    v["type"] = V::String(r.get("type")?);
    Ok(v)
}

// Older Agents turns prefixed every result with the dispatcher's task title.
// Only change the response to a history request, never the saved message.
fn history_message(db: &Connection, r: &Row) -> rusqlite::Result<V> {
    let mut msg = message(db, r)?;
    if msg["type"] != "assistant"
        || !matches!(
            msg["agent"].as_str(),
            Some("agents" | "agents-review" | "agents-research")
        )
    {
        return Ok(msg);
    }
    let Some(parts) = msg["content"].as_array_mut() else {
        return Ok(msg);
    };
    let Some((body, tools)) = parts.split_first_mut() else {
        return Ok(msg);
    };
    let Some(V::String(text)) = body.get_mut("text") else {
        return Ok(msg);
    };
    if !text.starts_with("**1. ") {
        return Ok(msg);
    }
    for (index, tool) in tools.iter().enumerate() {
        let input = &tool["state"]["input"];
        if tool["name"] != "subagent"
            || !input["prompt"]
                .as_str()
                .is_some_and(|s| s.contains("\n\n[BloodCode routing note] "))
        {
            break;
        }
        let Some(title) = input["description"].as_str() else {
            break;
        };
        let heading = format!("**{}. {title}**\n\n", index + 1);
        if index == 0 && text.starts_with(&heading) {
            text.drain(..heading.len());
        } else if index > 0
            && let Some(at) = text.find(&format!("\n\n{heading}"))
        {
            text.drain(at + 2..at + 2 + heading.len());
        } else {
            break;
        }
    }
    Ok(msg)
}
pub fn insert(db: &Connection, sid: &str, msg: &V) -> Result<()> {
    let mut payload = msg.clone();
    let obj = payload.as_object_mut().context("Invalid message")?;
    obj.remove("id");
    obj.remove("type");
    if msg["content"].is_array() {
        payload["content"] = json!([]);
    }
    db.execute("INSERT INTO session_message(id,session_id,type,seq,time_created,time_updated,data) VALUES(?1,?2,?3,COALESCE((SELECT MAX(seq)+1 FROM session_message WHERE session_id=?2),0),?4,?5,?6)",
      params![msg["id"].as_str(),sid,msg["type"].as_str(),msg["time"]["created"].as_i64(),now(),payload.to_string()])?;
    if let Some(parts) = msg["content"].as_array() {
        for (i, part) in parts.iter().enumerate() {
            db.execute("INSERT INTO session_part(message_id,session_id,ordinal,type,time_created,time_updated,data) VALUES(?,?,?,?,?5,?5,?6)",params![msg["id"].as_str(),sid,i as i64,part["type"].as_str(),now(),part.to_string()])?;
        }
    }
    Ok(())
}
fn page(db: &Connection, q: &Query, sid: Option<&str>) -> Result<V> {
    let limit = q
        .get("limit")
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(100)
        .clamp(1, 1000);
    let mut args: Vec<Sql> = vec![];
    let mut stmt = if let Some(s) = sid {
        args.push(s.to_owned().into());
        if let Some(k) = q.get("type") {
            args.push(k.clone().into());
            "SELECT * FROM session_message WHERE session_id=? AND type=?".to_string()
        } else {
            "SELECT * FROM session_message WHERE session_id=?".to_string()
        }
    } else {
        let mut sql = format!("SELECT {SESSION_COLUMNS} FROM session_v2 WHERE 1");
        for (key, col) in [
            ("parentID", "parent_id"),
            ("project", "project_id"),
            ("directory", "directory"),
            ("subpath", "path"),
        ] {
            if let Some(v) = q.get(key) {
                if v == "null" {
                    sql += &format!(" AND {col} IS NULL")
                } else {
                    sql += &format!(" AND {col}=?");
                    args.push(disk(v).into());
                }
            }
        }
        if let Some(v) = q.get("archived") {
            sql += if v == "true" {
                " AND time_archived IS NOT NULL"
            } else {
                " AND time_archived IS NULL"
            }
        }
        if let Some(v) = q.get("search") {
            sql += " AND instr(lower(title),lower(?))>0";
            args.push(v.clone().into())
        }
        sql
    };
    let key = if sid.is_some() { "seq" } else { "time_updated" };
    let mut asc = q.get("order").is_some_and(|v| v == "asc");
    let mut reverse = false;
    if let Some(token) = q.get("cursor") {
        let cur: V = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(token)?)?;
        let anchor = if cur.get("anchor").is_some() {
            &cur["anchor"]
        } else {
            &cur
        };
        reverse = anchor["direction"] == "previous";
        asc = (cur["order"] == "asc") ^ reverse;
        let cmp = if asc { ">" } else { "<" };
        stmt += &format!(" AND ({key},id) {cmp} (?,?)");
        let anchor_id = anchor["id"].as_str().context("Invalid cursor")?;
        let time = if let Some(s) = sid {
            db.query_row(
                "SELECT seq FROM session_message WHERE session_id=? AND id=?",
                [s, anchor_id],
                |r| r.get::<_, i64>(0),
            )?
        } else {
            anchor["time"].as_i64().context("Invalid cursor")?
        };
        args.push(time.into());
        args.push(anchor_id.to_string().into());
    }
    let order = if asc { "ASC" } else { "DESC" };
    stmt += &format!(" ORDER BY {key} {order},id {order} LIMIT ?");
    args.push(((limit + 1) as i64).into());
    let mut prep = db.prepare_cached(&stmt)?;
    let mut rows = prep.query(params_from_iter(args))?;
    let mut data = Vec::with_capacity(limit);
    let mut times = Vec::with_capacity(limit);
    while let Some(r) = rows.next()? {
        times.push(r.get::<_, i64>(key)?);
        data.push(if sid.is_some() {
            history_message(db, r)?
        } else {
            info(r)?
        });
    }
    let more = data.len() > limit;
    data.truncate(limit);
    times.truncate(limit);
    if reverse {
        data.reverse();
        times.reverse()
    }
    let cursor = |i: usize, dir: &str| {
        let order = if asc ^ reverse { "asc" } else { "desc" };
        let v = if sid.is_some() {
            json!({"id":data[i]["id"],"order":order,"direction":dir})
        } else {
            json!({"order":order,"anchor":{"time":times[i],"id":data[i]["id"],"direction":dir}})
        };
        URL_SAFE_NO_PAD.encode(v.to_string())
    };
    let previous = (!data.is_empty() && (!reverse || more)).then(|| cursor(0, "previous"));
    let next = (!data.is_empty() && (reverse || more)).then(|| cursor(data.len() - 1, "next"));
    let mut result = json!({"cursor":{"next":next,"previous":previous}});
    result["data"] = V::Array(data);
    Ok(result)
}
pub fn history(db: &Connection, sid: &str) -> Result<Vec<V>> {
    let summary = store::get(db, "compaction", sid)?;
    let after = summary
        .as_ref()
        .and_then(|s| s["through"].as_i64())
        .unwrap_or(-1);
    let before = store::get(db, "revert", sid)?
        .and_then(|n| n.as_i64())
        .unwrap_or(i64::MAX);
    let mut st = db.prepare_cached(
        "SELECT * FROM session_message WHERE session_id=? AND seq>? AND seq<? ORDER BY seq DESC LIMIT 80",
    )?;
    let mut list = st
        .query_map(params![sid, after, before], |r| message(db, r))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    list.reverse();
    if let Some(v) = summary {
        list.insert(0,json!({"id":v["id"],"type":"synthetic","time":{"created":v["created"]},"text":v["text"],"description":"Compaction"}))
    }
    Ok(list)
}
pub struct Events(pub Vec<V>);
impl Events {
    pub fn add(
        &mut self,
        db: &Connection,
        sid: &str,
        d: &str,
        kind: &str,
        mut data: V,
    ) -> Result<()> {
        data["sessionID"] = json!(sid);
        let seq=db.query_row("INSERT INTO event_sequence(aggregate_id,seq) VALUES(?,0) ON CONFLICT(aggregate_id) DO UPDATE SET seq=seq+1 RETURNING seq",[sid],|r|r.get::<_,i64>(0))?;
        let key = id("evt");
        let t = now();
        db.execute(
            "INSERT INTO event(id,aggregate_id,seq,created,type,data) VALUES(?,?,?,?,?,?)",
            params![key, sid, seq, t, kind, data.to_string()],
        )?;
        self.0.push(json!({"id":key,"type":kind,"created":t,"location":{"directory":d},"durable":{"aggregateID":sid,"seq":seq,"version":if matches!(kind,"session.tool.success"|"session.tool.failed"|"session.deleted"){2}else{1}},"data":data}));
        Ok(())
    }
}
pub fn transaction<T>(a: &App, f: impl FnOnce(&Connection, &mut Events) -> Result<T>) -> Result<T> {
    let db = a.db.lock().unwrap();
    let tx = db.unchecked_transaction()?;
    let mut events = Events(vec![]);
    let out = f(&tx, &mut events)?;
    tx.commit()?;
    for event in events.0 {
        a.publish(event)
    }
    Ok(out)
}
pub fn create(db: &Connection, events: &mut Events, d: &str, v: &V) -> Result<V> {
    let d = v["location"]["directory"].as_str().unwrap_or(d);
    let p = project(db, d)?;
    let sid = v["id"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| id("ses"));
    ensure!(
        sid.starts_with("ses_") && sid.len() <= 100 && !sid.contains('/'),
        "Invalid session id"
    );
    if let Some(parent) = v["parentID"].as_str() {
        session(db, parent)?;
    }
    let slug = &sid[4..];
    let t = now();
    db.execute("INSERT INTO session_v2(id,project_id,slug,directory,version,time_created,time_updated,title,parent_id,agent,model,metadata,permission) VALUES(?,?,?,?,?,?6,?6,?7,?8,?9,?10,?11,?12)",
        params![sid,p["id"].as_str(),slug,disk(d),VERSION,t,v["title"].as_str(),v["parentID"].as_str(),v["agent"].as_str(),stored(&v["model"]),stored(&v["metadata"]),stored(&v["permissions"])])?;
    db.execute(
        "UPDATE project SET time_active=? WHERE id=?",
        params![t, p["id"].as_str()],
    )?;
    let mut data = clean(
        json!({"slug":slug,"version":VERSION,"location":{"directory":d},"projectID":p["id"]}),
    );
    for k in [
        "title",
        "agent",
        "model",
        "parentID",
        "metadata",
        "permissions",
    ] {
        if !v[k].is_null() {
            data[k] = v[k].clone()
        }
    }
    events.add(db, &sid, d, "session.created", data)?;
    session(db, &sid)
}
pub fn handle(a: &App, m: &str, path: &[&str], q: &Query, d: &str, v: &V) -> Result<V> {
    if m == "GET" {
        let db = a.db.lock().unwrap();
        return match path {
            ["location"] => {
                let p = project(&db, d)?;
                Ok(
                    json!({"directory":d,"project":{"id":p["id"],"directory":p["canonical"],"canonical":p["canonical"]}}),
                )
            }
            ["project"] => {
                let mut st=db.prepare_cached("SELECT * FROM project WHERE (time_archived IS NOT NULL)=? ORDER BY time_active DESC")?;
                let list = st
                    .query_map(
                        [q.get("archived").is_some_and(|v| v == "true")],
                        project_row,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(json!(list))
            }
            ["session"] => page(&db, q, None),
            ["session", sid] => Ok(json!({"data":session(&db,sid)?})),
            ["experimental", "session", sid, "export"] => {
                ensure!(
                    q.get("sanitize").is_none_or(|v| v == "false"),
                    "Unsupported sanitized export"
                );
                let info = session(&db, sid)?;
                let mut st =
                    db.prepare("SELECT * FROM session_message WHERE session_id=? ORDER BY seq")?;
                let messages = st
                    .query_map([sid], |r| message(&db, r))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(json!({"data":{"info":info,"messages":messages}}))
            }
            ["session", sid, "message"] => {
                session(&db, sid)?;
                page(&db, q, Some(sid))
            }
            ["session", sid, "message", mid] => Ok(
                json!({"data":db.query_row("SELECT * FROM session_message WHERE session_id=? AND id=?",[sid,mid],|r|message(&db,r))?}),
            ),
            ["session", sid, "context"] => {
                session(&db, sid)?;
                Ok(json!({"data":history(&db,sid)?}))
            }
            ["session", sid, "inbox" | "permission" | "form"] => {
                session(&db, sid)?;
                Ok(json!({"data":[]}))
            }
            _ => bail!("Unsupported GET /api/{}", path.join("/")),
        };
    }
    if let ["session", sid, ..] = path {
        ensure!(!a.jobs.lock().unwrap().contains_key(*sid), "Busy session")
    }
    transaction(a, |db, events| {
        match (m, path) {
            ("POST", ["experimental", "session", "import"]) => {
                let mut info = v["info"].clone();
                info["id"] = V::Null;
                info["parentID"] = V::Null;
                if v["location"].is_object() {
                    info["location"] = v["location"].clone()
                }
                let imported = create(db, events, d, &info)?;
                let sid = imported["id"].as_str().unwrap();
                for m in v["messages"].as_array().context("Missing messages")? {
                    ensure!(
                        m.is_object() && m["time"]["created"].is_i64() && m["type"].is_string(),
                        "Invalid message"
                    );
                    let mut copy = m.clone();
                    copy["id"] = json!(id("msg"));
                    insert(db, sid, &copy)?;
                }
                return Ok(json!({"data":imported}));
            }
            ("POST", ["session"]) => {
                if !v["agent"].is_null() {
                    team::validate(&v["agent"])?;
                }
                effort::Effort::parse(&v["model"]["variant"])?;
                let mut initial = v.clone();
                if initial["agent"].is_null() {
                    initial["agent"] = json!(team::default_agent());
                }
                return Ok(json!({"data":create(db,events,d,&initial)?}));
            }
            ("PATCH", ["project", pid]) => {
                db.execute("UPDATE project SET name=COALESCE(?,name),icon_color=COALESCE(?,icon_color),icon_url=COALESCE(?,icon_url),commands=COALESCE(?,commands),worktree=COALESCE(?,worktree),time_updated=? WHERE id=?",
                    params![v["name"].as_str(),v["icon"]["color"].as_str(),v["icon"]["url"].as_str(),stored(&v["commands"]),v["canonical"].as_str().map(disk),now(),pid])?;
                return Ok(db.query_row("SELECT * FROM project WHERE id=?", [pid], project_row)?);
            }
            _ => {}
        }
        let ["session", sid, rest @ ..] = path else {
            bail!("Unsupported route")
        };
        let mut old = session(db, sid)?;
        let directory = old["location"]["directory"]
            .as_str()
            .unwrap_or(d)
            .to_string();
        let d = directory.as_str();
        let mut emit = |kind: &str, data: V| events.add(db, sid, d, kind, data);
        match (m, rest) {
            ("DELETE", []) => {
                team::remove(db, sid)?;
                emit("session.deleted", json!({}))?;
                db.execute("DELETE FROM session_v2 WHERE id=?", [sid])?;
                db.execute("DELETE FROM native_record WHERE (category IN ('env','compaction','background','revert','harness') AND key=?1) OR category='instructions/'||?1 OR category='active-skills/'||?1 OR category='active-plugins/'||?1 OR (category='form' AND json_extract(data,'$.sessionID')=?1)",[sid])?;
                db.execute("DELETE FROM event_sequence WHERE aggregate_id=?", [sid])?;
            }
            ("PATCH", []) => {
                if let Some(title) = v["title"].as_str() {
                    db.execute(
                        "UPDATE session_v2 SET title=?,time_updated=? WHERE id=?",
                        params![title, now(), sid],
                    )?;
                    emit("session.renamed", json!({"title":title}))?;
                }
                if let Some(archive) = v["archived"].as_bool() {
                    db.execute(
                        "UPDATE session_v2 SET time_archived=? WHERE id=?",
                        params![archive.then(now), sid],
                    )?;
                    emit(
                        if archive {
                            "session.archived"
                        } else {
                            "session.unarchived"
                        },
                        json!({}),
                    )?;
                }
                for (key, col, event) in [
                    ("metadata", "metadata", "session.metadata.updated"),
                    ("permissions", "permission", "session.permissions"),
                ] {
                    if v.get(key).is_some() {
                        db.execute(
                            &format!("UPDATE session_v2 SET {col}=? WHERE id=?"),
                            params![stored(&v[key]), sid],
                        )?;
                        emit(event, json!({(key):v[key]}))?;
                    }
                }
            }
            ("POST", ["synthetic"]) => {
                ensure!(v["resume"] != true, "Unsupported synthetic resume");
                let mid = v["id"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| id("msg"));
                let payload = clean(
                    json!({"text":v["text"].as_str().context("Missing text")?,"description":v["description"],"metadata":v["metadata"]}),
                );
                let t = now();
                let mut msg = payload.clone();
                msg["id"] = json!(mid);
                msg["type"] = json!("synthetic");
                msg["time"] = json!({"created":t});
                insert(db, sid, &msg)?;
                emit("session.synthetic", payload.clone())?;
                return Ok(
                    json!({"data":{"id":mid,"type":"synthetic","sessionID":sid,"payload":payload,"time":{"created":t},"delivery":"steer"}}),
                );
            }
            ("POST", ["view"]) => {
                let idle = v["idle"].as_i64().context("Missing idle time")?;
                db.execute(
                    "UPDATE session_v2 SET time_viewed=? WHERE id=?",
                    params![idle, sid],
                )?;
                emit("session.viewed", json!({"idle":idle}))?;
            }
            ("POST", ["model"]) => {
                effort::Effort::parse(&v["model"]["variant"])?;
                ensure!(
                    v["model"]["id"].is_string() && v["model"]["providerID"].is_string(),
                    "Invalid model"
                );
                db.execute(
                    "UPDATE session_v2 SET model=? WHERE id=?",
                    params![stored(&v["model"]), sid],
                )?;
                emit("session.model.selected", v.clone())?;
            }
            ("POST", ["agent"]) => {
                team::validate(&v["agent"])?;
                db.execute(
                    "UPDATE session_v2 SET agent=? WHERE id=?",
                    params![v["agent"].as_str().context("Invalid agent")?, sid],
                )?;
                emit("session.agent.selected", v.clone())?;
            }
            ("POST", ["move"]) => {
                let dest = v["directory"].as_str().context("Missing destination")?;
                let p = project(db, dest)?;
                db.execute(
                    "UPDATE session_v2 SET directory=?,project_id=? WHERE id=?",
                    params![disk(dest), p["id"].as_str(), sid],
                )?;
                emit(
                    "session.moved",
                    json!({"directory":dest,"projectID":p["id"]}),
                )?;
            }
            ("POST", ["fork"]) => {
                old["id"] = V::Null;
                old["title"] = json!(format!(
                    "{} (fork)",
                    old["title"].as_str().unwrap_or("Session")
                ));
                let fork = create(db, events, d, &old)?;
                let dest = fork["id"].as_str().unwrap();
                let mut stmt =
                    db.prepare("SELECT * FROM session_message WHERE session_id=? ORDER BY seq")?;
                let mut found = false;
                for item in stmt.query_map([sid], |r| message(db, r))? {
                    let mut msg = item?;
                    if msg["id"] == v["before"] {
                        found = true;
                        break;
                    }
                    msg["id"] = json!(id("msg"));
                    insert(db, dest, &msg)?;
                }
                ensure!(v["before"].is_null() || found, "Missing fork boundary");
                return Ok(json!({"data":fork}));
            }
            _ => bail!("Unsupported {m} /api/{}", path.join("/")),
        }
        Ok(V::Null)
    })
}
