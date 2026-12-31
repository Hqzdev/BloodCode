//! Store only labels and random IDs in SQLite. Keys stay in the Windows user vault.
use super::*;
const SUPPORTED: [(&str, &str, &str); 3] = [
    ("openai", "OpenAI", "OPENAI_API_KEY"),
    ("anthropic", "Anthropic", "ANTHROPIC_API_KEY"),
    ("google", "Google", "GOOGLE_GENERATIVE_AI_API_KEY"),
];
fn vault(id: &str) -> Result<keyring::Entry> {
    ensure!(
        id.starts_with("cred_") && id.len() == 37 && id[5..].bytes().all(|x| x.is_ascii_hexdigit()),
        "Invalid credential ID"
    );
    Ok(keyring::Entry::new(&format!("BloodCode/{id}"), "opencode")?)
}
pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS native_credential(id TEXT PRIMARY KEY,integration TEXT NOT NULL,label TEXT NOT NULL,active INTEGER NOT NULL);
    CREATE UNIQUE INDEX IF NOT EXISTS native_selected ON native_credential(integration) WHERE active=1;")?;
    Ok(())
}
fn entries(db: &Connection) -> Result<Vec<V>> {
    let mut q = db.prepare_cached(
        "SELECT id,integration,label,active FROM native_credential ORDER BY rowid",
    )?;
    let records=q.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"integrationID":r.get::<_,String>(1)?,"label":r.get::<_,String>(2)?,"active":r.get::<_,bool>(3)?,"value":{"type":"key","key":"********"}})))?;
    Ok(records.collect::<rusqlite::Result<Vec<_>>>()?)
}
pub fn load(db: &Connection, p: &str) -> Result<Option<String>> {
    let id = db
        .query_row(
            "SELECT id FROM native_credential WHERE integration=? AND active=1",
            [p],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    Ok(match id {
        Some(id) => match vault(&id)?.get_password() {
            Ok(key) => Some(key),
            Err(keyring::Error::NoEntry) => None,
            Err(e) => return Err(e.into()),
        },
        None => None,
    })
}
pub fn handle(a: &App, m: &str, path: &[&str], d: &str, v: &V) -> Result<V> {
    let db = a.db.lock().unwrap();
    if m == "GET" {
        let credentials = entries(&db)?;
        if path == ["credential"] {
            return Ok(json!({"data":credentials}));
        }
        let mut list = Vec::new();
        let cfg = config(config_file(&a.root))?;
        for (p, name, var) in SUPPORTED {
            let mut connections = Vec::new();
            if env::var(var).is_ok_and(|v| !v.is_empty()) {
                connections.push(json!({"type":"env","name":var}))
            }
            for c in &credentials {
                if c["integrationID"] == p && c["active"] == true {
                    connections.push(
                        json!({"type":"credential","id":c["id"],"label":c["label"],"method":"key"}),
                    );
                }
            }
            let mut methods = vec![json!({"type":"key"}), json!({"type":"env","names":[var]})];
            methods.extend(connect::methods(&cfg, p));
            list.push(json!({"id":p,"name":name,"methods":methods,"connections":connections}));
        }
        return match path {
            ["integration"] => Ok(scoped(d, V::Array(list))),
            ["integration", key] => Ok(scoped(
                d,
                list.into_iter()
                    .find(|v| v["id"] == *key)
                    .context("Missing integration")?,
            )),
            _ => bail!("Unsupported credential query"),
        };
    }
    let mut result = V::Null;
    match (m, path) {
        ("POST", ["credential"] | ["integration", _, "connect", "key"]) => {
            let (p, key) = if path.len() == 1 {
                ensure!(v["value"]["type"] == "key", "Unsupported credential type");
                (
                    v["integrationID"].as_str().context("Missing integration")?,
                    &v["value"]["key"],
                )
            } else {
                (path[1], &v["key"])
            };
            ensure!(SUPPORTED.iter().any(|x| x.0 == p), "Unsupported provider");
            let key = key
                .as_str()
                .filter(|k| !k.trim().is_empty() && *k != "********")
                .context("Missing API key")?;
            let cid = id("cred");
            let entry = vault(&cid)?;
            let tx = db.unchecked_transaction()?;
            let active = v["activate"] != false;
            if active {
                tx.execute(
                    "UPDATE native_credential SET active=0 WHERE integration=?",
                    [p],
                )?;
            }
            tx.execute(
                "INSERT INTO native_credential VALUES(?,?,?,?)",
                params![cid, p, v["label"].as_str().unwrap_or(p), active],
            )?;
            entry.set_password(key)?;
            if let Err(e) = tx.commit() {
                let _ = entry.delete_credential();
                return Err(e.into());
            }
            if path.len() == 1 {
                result = json!({"data":entries(&db)?.into_iter().find(|v|v["id"]==cid)})
            }
        }
        ("POST", ["credential", cid, "activate"]) => {
            let tx = db.unchecked_transaction()?;
            let p: String = tx.query_row(
                "SELECT integration FROM native_credential WHERE id=?",
                [cid],
                |r| r.get(0),
            )?;
            tx.execute(
                "UPDATE native_credential SET active=0 WHERE integration=?",
                [p],
            )?;
            tx.execute("UPDATE native_credential SET active=1 WHERE id=?", [cid])?;
            tx.commit()?;
        }
        ("PATCH", ["credential", cid]) => {
            ensure!(
                db.execute(
                    "UPDATE native_credential SET label=? WHERE id=?",
                    params![v["label"].as_str().context("Missing label")?, cid]
                )? == 1,
                "Missing credential"
            );
        }
        ("DELETE", ["credential", cid]) => {
            let tx = db.unchecked_transaction()?;
            ensure!(
                tx.execute("DELETE FROM native_credential WHERE id=?", [cid])? == 1,
                "Missing credential"
            );
            match vault(cid)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(e) => return Err(e.into()),
            }
            tx.commit()?;
        }
        _ => bail!("Unsupported credential operation"),
    }
    a.models
        .write()
        .unwrap()
        .clone_from(&Arc::new(inference::Catalog::new(&a.root, &db)?));
    a.notify("integration.updated", d, json!({}));
    Ok(result)
}
