use super::*;
use store::*;
pub fn save(
    db: &Connection,
    bytes: &[u8],
    mime: &str,
    name: Option<&str>,
    sid: Option<&str>,
) -> Result<V> {
    ensure!(bytes.len() <= 64 * 1024 * 1024, "Blob too large");
    if let Some(sid) = sid {
        storage::session(db, sid)?;
    }
    let mime = mime.split(';').next().unwrap_or("application/octet-stream");
    let kind = match mime.split('/').next() {
        Some(k @ ("image" | "audio" | "video")) => k,
        _ => "file",
    };
    let bid = id("blob");
    let t = now();
    let info = storage::clean(
        json!({"id":bid,"type":kind,"bytes":bytes.len(),"mime":mime,"name":name,"sessionID":sid,"time":{"created":t,"updated":t}}),
    );
    let tx = db.unchecked_transaction()?;
    tx.execute("INSERT INTO native_blob VALUES(?,?)", params![bid, bytes])?;
    put(&tx, "blob", &bid, &info)?;
    put(&tx, "media", &sha(bytes), &json!(bid))?;
    tx.commit()?;
    Ok(info)
}
pub fn read(db: &Connection, bid: &str) -> Result<(Vec<u8>, String)> {
    let info = need(db, "blob", bid)?;
    Ok((
        db.query_row("SELECT content FROM native_blob WHERE key=?", [bid], |r| {
            r.get(0)
        })?,
        key(&info, "mime")?,
    ))
}
fn entry(files: &V, name: &str) -> Result<()> {
    ensure!(
        files.is_object() && files[name].is_string(),
        "Missing artifact entry"
    );
    for (k, v) in files.as_object().unwrap() {
        ensure!(
            v.is_string()
                && k.split('/').all(|p| !p.is_empty() && p != ".." && p != ".")
                && !k.contains(['\\', ':']),
            "Invalid artifact file"
        );
    }
    Ok(())
}
pub fn raw_request(
    a: &Shared,
    m: &str,
    parts: &[&str],
    q: &Query,
    h: &HeaderMap,
    body: &[u8],
) -> Result<Response> {
    let db = a.db.lock().unwrap();
    let (bytes, mime) = match (m, parts) {
        ("POST", ["blob"]) => {
            let mime = h
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .unwrap_or("application/octet-stream");
            let info = save(
                &db,
                body,
                mime,
                q.get("name").map(String::as_str),
                q.get("sessionID").map(String::as_str),
            )?;
            return Ok(Json(data(info)).into_response());
        }
        ("GET", ["blob", bid, "content"]) => read(&db, bid)?,
        ("GET", ["media", hash]) => read(
            &db,
            need(&db, "media", hash)?.as_str().context("Missing blob")?,
        )?,
        ("GET", ["artifacts", aid, "view", p @ ..]) => {
            let obj = need(&db, "artifact", aid)?;
            let file = if p.is_empty() {
                key(&obj["info"], "entry")?
            } else {
                decoded(&p.join("/"))?
            };
            (
                key(&obj["files"], &file)?.into_bytes(),
                mime_guess::from_path(&file)
                    .first_or_octet_stream()
                    .to_string(),
            )
        }
        _ => bail!("Unsupported content request"),
    };
    Ok(raw(bytes, &mime))
}
pub fn handle(a: &Shared, m: &str, p: &[&str], q: &Query, d: &str, v: &V) -> Result<V> {
    let db = a.db.lock().unwrap();
    match (m, p) {
        ("GET", ["blob"]) => {
            let limit = q
                .get("limit")
                .and_then(|s| s.parse().ok())
                .unwrap_or(100usize)
                .clamp(1, 500);
            let rows = list(&db, "blob")?
                .into_iter()
                .filter(|x| {
                    ["sessionID", "mime"]
                        .iter()
                        .all(|k| q.get(*k).is_none_or(|s| x[*k] == *s))
                })
                .collect::<Vec<_>>();
            let start = q
                .get("cursor")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0)
                .min(rows.len());
            let end = (start + limit).min(rows.len());
            Ok(
                json!({"data":&rows[start..end],"cursor":{"next":(end<rows.len()).then(||end.to_string()),"previous":(start>0).then(||start.saturating_sub(limit).to_string())}}),
            )
        }
        ("GET", ["blob", bid]) => Ok(data(need(&db, "blob", bid)?)),
        ("PATCH", ["blob", bid]) => {
            let mut info = need(&db, "blob", bid)?;
            merge(&mut info, v, &["metadata", "name"]);
            info["time"]["updated"] = json!(now());
            put(&db, "blob", bid, &info)?;
            Ok(data(info))
        }
        ("DELETE", ["blob", bid]) => {
            let tx = db.unchecked_transaction()?;
            ensure!(del(&tx, "blob", bid)?, "Missing blob");
            tx.execute("DELETE FROM native_blob WHERE key=?", [bid])?;
            tx.execute(
                "DELETE FROM native_record WHERE category='media' AND data=?",
                [json!(bid).to_string()],
            )?;
            tx.commit()?;
            Ok(V::Null)
        }
        ("GET", ["artifacts", "providers"]) => Ok(scoped(
            d,
            json!([{"id":"local","name":"Local","capabilities":["static"],"audiences":["local"],"defaultAudience":"local","default":true}]),
        )),
        ("GET", ["artifacts"]) => {
            let rows = list(&db, "artifact")?
                .into_iter()
                .filter(|x| {
                    x["directory"] == d
                        && ["sessionID", "provider"]
                            .iter()
                            .all(|k| q.get(*k).is_none_or(|s| x["info"][*k] == *s))
                })
                .map(|mut x| x["info"].take())
                .collect();
            Ok(scoped(d, V::Array(rows)))
        }
        ("POST", ["artifacts"]) | ("PATCH", ["artifacts", _]) => {
            ensure!(
                v["provider"].is_null() || v["provider"] == "local",
                "Unsupported artifact provider"
            );
            ensure!(
                v["visibility"].is_null() || v["visibility"] == "local",
                "Unsupported remote visibility"
            );
            let (aid, mut info) = if let Some(k) = p.get(1) {
                let old = need(&db, "artifact", k)?;
                ensure!(old["directory"] == d, "Missing artifact");
                (k.to_string(), old["info"].clone())
            } else {
                let aid = id("art");
                (
                    aid.clone(),
                    json!({"id":aid,"provider":"local","visibility":"local","time":{"created":now()},"title":key(v,"title")?,"entry":"index.html"}),
                )
            };
            merge(&mut info, v, &["title", "entry", "sessionID"]);
            let file = key(&info, "entry")?;
            entry(&v["files"], &file)?;
            info["time"]["updated"] = json!(now());
            info["url"] = json!(format!(
                "{}/api/experimental/artifacts/{aid}/view/{file}",
                a.info["urls"][0].as_str().unwrap()
            ));
            put(
                &db,
                "artifact",
                &aid,
                &json!({"info":info,"files":v["files"],"omitted":{},"source":"live","directory":d}),
            )?;
            Ok(scoped(d, info))
        }
        ("GET" | "DELETE", ["artifacts", k]) => {
            let mut obj = need(&db, "artifact", k)?;
            ensure!(obj["directory"] == d, "Missing artifact");
            if m == "DELETE" {
                del(&db, "artifact", k)?;
                return Ok(V::Null);
            }
            obj.as_object_mut().unwrap().remove("directory");
            let base = a.info["urls"][0].as_str().unwrap();
            if let Some(old) = obj["info"]["url"]
                .as_str()
                .and_then(|s| s.find("/api/").map(|i| s[i..].to_owned()))
            {
                obj["info"]["url"] = json!(format!("{base}{old}"))
            }
            Ok(scoped(d, obj))
        }
        _ => bail!("Unsupported asset operation"),
    }
}
pub fn space(a: &App, op: &str, v: &V) -> Result<V> {
    let db = a.db.lock().unwrap();
    let tx = db.unchecked_transaction()?;
    let mut events = Vec::new();
    let mut pages = Vec::new();
    let mut spaces = std::collections::BTreeMap::<String, V>::new();
    match op {
        "reset" => {
            tx.execute("DELETE FROM native_space", [])?;
            tx.execute(
                "DELETE FROM native_record WHERE category IN ('space','subscription')",
                [],
            )?;
        }
        "write" | "sync" | "subscribe" | "unsubscribe" => {
            let changes = v[if op == "write" { "changes" } else { "spaces" }]
                .as_array()
                .context("Expected changes or spaces")?;
            for x in changes {
                let name = if let Some(s) = x.as_str() {
                    s.to_owned()
                } else {
                    key(x, "space")?
                };
                let meta = get(&tx, "space", &name)?
                    .unwrap_or_else(|| json!({"epoch":Uuid::new_v4().to_string(),"revision":0}));
                let epoch = key(&meta, "epoch")?;
                let mut rev = meta["revision"].as_i64().unwrap_or(0);
                if op == "write" {
                    let k = key(x, "key")?;
                    let val = x.get("value").context("Expected value")?;
                    ensure!(val.is_null() || val.is_string(), "Expected text or null");
                    rev += 1;
                    tx.execute("INSERT INTO native_space VALUES(?,?,?,?) ON CONFLICT(space,key) DO UPDATE SET value=excluded.value,rev=excluded.rev",params![name,k,val.as_str(),rev])?;
                    events.push((
                        if val.is_null() {
                            "experimental.space.deleted"
                        } else {
                            "experimental.space.updated"
                        },
                        storage::clean(json!({"space":name,"key":k,"value":val,"revision":rev})),
                    ));
                    spaces.insert(
                        name.clone(),
                        json!({"space":name,"revision":rev,"cursor":format!("{epoch}.{rev}")}),
                    );
                } else if op == "sync" {
                    let previous = x["cursor"]
                        .as_str()
                        .and_then(|s| s.split_once('.'))
                        .filter(|x| x.0 == epoch)
                        .and_then(|x| x.1.parse::<i64>().ok())
                        .filter(|n| *n >= 0 && *n <= rev);
                    let mut st = tx.prepare(
                        "SELECT key,value FROM native_space WHERE space=? AND rev>? ORDER BY rev",
                    )?;
                    let mut entries = vec![];
                    let mut deleted = vec![];
                    let mut rows = st.query(params![name, previous.unwrap_or(0)])?;
                    while let Some(row) = rows.next()? {
                        let key: String = row.get(0)?;
                        if let Some(value) = row.get::<_, Option<String>>(1)? {
                            entries.push(json!({"key":key,"value":value}))
                        } else {
                            deleted.push(key)
                        }
                    }
                    let mut page = json!({"type":if previous.is_some(){"delta"}else{"snapshot"},"space":name,"epoch":epoch,"revision":rev,"entries":entries,"cursor":format!("{epoch}.{rev}")});
                    if previous.is_some() {
                        page["deleted"] = json!(deleted)
                    }
                    pages.push(page)
                } else {
                    let stream = key(v, "stream")?;
                    let sub = format!("{stream}/{name}");
                    if op == "subscribe" {
                        put(
                            &tx,
                            "subscription",
                            &sub,
                            &json!({"stream":stream,"space":name}),
                        )?;
                        if x["cursor"] != format!("{epoch}.{rev}") {
                            events.push(("experimental.space.resync", json!({"space":name})))
                        }
                    } else {
                        del(&tx, "subscription", &sub)?;
                    }
                }
                put(&tx, "space", &name, &json!({"epoch":epoch,"revision":rev}))?;
            }
        }
        _ => bail!("Unsupported space operation"),
    }
    tx.commit()?;
    for (kind, data) in events {
        a.publish(json!({"type":kind,"id":id("evt"),"created":now(),"data":data}))
    }
    Ok(match op {
        "write" => json!({"spaces":spaces.into_values().collect::<Vec<_>>()}),
        "sync" => json!({"pages":pages}),
        _ => V::Null,
    })
}
