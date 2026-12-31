//! Persistent timer queue. Claim under the SQL mutex, execute after releasing it.
use super::*;
use chrono::{DateTime, Utc};
use store::*;
fn duration(s: &str) -> Result<i64> {
    let ms = i64::try_from(humantime::parse_duration(s)?.as_millis())?;
    ensure!(ms >= 1000, "Minimum interval is one second");
    Ok(ms)
}
fn when(s: &str) -> Result<i64> {
    if let Ok(at) = DateTime::parse_from_rfc3339(s) {
        return Ok(at.timestamp_millis());
    }
    now().checked_add(duration(s)?).context("Interval too long")
}
fn next(t: &V) -> Result<V> {
    ensure!(
        t["tz"].as_str().is_none_or(|s| s == "UTC"),
        "Use UTC for timed automations"
    );
    Ok(match key(t, "type")?.as_str() {
        "at" => json!(when(&key(t, "at")?)?),
        "every" => json!(
            now()
                .checked_add(duration(&key(t, "every")?)?)
                .context("Interval too long")?
        ),
        "cron" => {
            let mut s = key(t, "cron")?;
            if s.split_whitespace().count() == 5 {
                s = format!("0 {s}")
            }
            json!(
                s.parse::<cron::Schedule>()?
                    .upcoming(Utc)
                    .next()
                    .context("No upcoming date")?
                    .timestamp_millis()
            )
        }
        "event" => {
            key(t, "event")?;
            V::Null
        }
        _ => bail!("Invalid trigger"),
    })
}
fn run(a: &Shared, rt: &tokio::runtime::Handle, x: &V, event: &V) -> Result<V> {
    let ac = &x["action"];
    let d = key(x, "directory")?;
    match key(ac, "type")?.as_str() {
        "prompt" => {
            let sid = ac["to"]["session"]
                .as_str()
                .or(x["sessionID"].as_str())
                .context("Expected target session")?;
            inference::enqueue(
                a,
                rt,
                sid,
                &json!({"text":key(ac,"prompt")?,"delivery":"queue"}),
            )
        }
        "shell" => shell::handle(a, rt, "POST", &["shell"], &d, &Query::new(), ac),
        "code" => {
            let cfg = config(config_file(&a.root))?;
            let endpoint = url(&key(&cfg["native"], "automationRunner")?)?;
            ensure!(
                matches!(
                    endpoint.host_str(),
                    Some("localhost" | "127.0.0.1" | "[::1]")
                ),
                "Runner must be local"
            );
            response(http()?.post(endpoint).json(&json!({"code":ac["code"],"args":ac["args"],"state":x["state"],"event":event})).send()?)
        }
        _ => bail!("Unknown action"),
    }
}
fn fire(a: &Shared, rt: &tokio::runtime::Handle, k: &str, event: &V, manual: bool) -> Result<V> {
    let x = {
        let db = a.db.lock().unwrap();
        let mut x = need(&db, "automation", k)?;
        ensure!(x["running"] != true, "Busy automation");
        if !manual {
            if x["status"] != "active" {
                return Ok(x);
            }
            if x["expires"].as_i64().is_some_and(|t| t <= now()) {
                x["status"] = json!("done");
                x["lastOutcome"] = json!("expired");
                x["nextDueAt"] = V::Null;
                put(&db, "automation", k, &x)?;
                return Ok(x);
            }
            if x["trigger"]["type"] == "event" {
                if event.is_null() || x["trigger"]["event"] != event["type"] {
                    return Ok(x);
                }
            } else if !event.is_null() || x["nextDueAt"].as_i64().is_none_or(|t| t > now()) {
                return Ok(x);
            }
            if x["trigger"]["type"] == "at" {
                x["status"] = json!("done");
                x["nextDueAt"] = V::Null
            } else {
                x["nextDueAt"] = next(&x["trigger"])?
            }
        }
        ensure!(
            x["expires"].as_i64().is_none_or(|t| t > now()),
            "Expired automation"
        );
        x["running"] = json!(true);
        x["runCount"] = json!(x["runCount"].as_u64().unwrap_or(0) + 1);
        x["lastRunAt"] = json!(now());
        put(&db, "automation", k, &x)?;
        x
    };
    let result = run(a, rt, &x, event);
    let db = a.db.lock().unwrap();
    let mut x = need(&db, "automation", k)?;
    x["running"] = json!(false);
    x["time"]["updated"] = json!(now());
    match result {
        Ok(v) => {
            x["lastOutcome"] = json!("fired");
            if let Some(state) = v.get("state") {
                x["state"] = state.clone()
            }
            x["lastOutput"] = v
                .get("output")
                .cloned()
                .or_else(|| v["data"].get("id").cloned())
                .unwrap_or_default()
        }
        Err(e) => {
            x["lastOutcome"] = json!("failed");
            x["lastOutput"] = json!(e.to_string())
        }
    }
    let x = storage::clean(x);
    put(&db, "automation", k, &x)?;
    Ok(x)
}
pub fn handle(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    m: &str,
    p: &[&str],
    d: &str,
    q: &Query,
    v: &V,
) -> Result<V> {
    if let ("POST", [k, "run"]) = (m, p) {
        return Ok(data(fire(a, rt, k, &V::Null, true)?));
    }
    let db = a.db.lock().unwrap();
    if m == "GET" && p.is_empty() {
        return Ok(data(
            list(&db, "automation")?
                .into_iter()
                .filter(|r| {
                    ["sessionID", "directory"]
                        .iter()
                        .all(|&k| q.get(k).is_none_or(|val| r[k] == *val))
                })
                .collect::<Vec<_>>(),
        ));
    }
    let mut x = if m == "POST" && p.is_empty() {
        let d = if let Some(s) = v["sessionID"].as_str() {
            key(&storage::session(&db, s)?["location"], "directory")?
        } else {
            v["directory"].as_str().unwrap_or(d).to_owned()
        };
        json!({"id":id("aut"),"projectID":storage::project(&db,&d)?["id"],"sessionID":v["sessionID"],"directory":d,"tz":"UTC","status":"active","runCount":0,"time":{"created":now()}})
    } else {
        need(&db, "automation", p.first().context("Missing id")?)?
    };
    let k = key(&x, "id")?;
    match (m, p) {
        ("GET", [_]) => return Ok(data(x)),
        ("DELETE", [_]) => {
            del(&db, "automation", &k)?;
            return Ok(V::Null);
        }
        ("POST", [_, "pause"]) => {
            x["status"] = json!("paused");
            x["nextDueAt"] = V::Null
        }
        ("POST", [_, "resume"]) => {
            x["status"] = json!("active");
            x["nextDueAt"] = next(&x["trigger"])?
        }
        ("POST", []) | ("PATCH", [_]) => {
            merge(
                &mut x,
                v,
                &["name", "trigger", "action", "state", "timeout"],
            );
            key(&x, "name")?;
            let ac = &x["action"];
            match key(ac, "type")?.as_str() {
                "shell" => key(ac, "command")?,
                "prompt" => key(ac, "prompt")?,
                "code" => key(ac, "code")?,
                _ => bail!("Invalid action"),
            };
            if let Some(e) = v.get("expires") {
                x["expires"] = if e == false {
                    V::Null
                } else {
                    json!(when(e.as_str().context("Invalid expiry")?)?)
                }
            }
            if x["timeout"] == false {
                x["timeout"] = V::Null
            }
            if v.get("trigger").is_some() || p.is_empty() {
                x["nextDueAt"] = next(&x["trigger"])?
            }
        }
        _ => bail!("Unsupported automation request"),
    }
    x["time"]["updated"] = json!(now());
    let x = storage::clean(x);
    put(&db, "automation", &k, &x)?;
    Ok(data(x))
}
pub fn start(a: &Shared) -> Result<()> {
    let db = a.db.lock().unwrap();
    for mut x in list(&db, "automation")? {
        if x["running"] == true {
            x["running"] = json!(false);
            x["lastOutcome"] = json!("failed");
            put(&db, "automation", &key(&x, "id")?, &x)?
        }
    }
    drop(db);
    let mut rx = a.events.subscribe();
    let a = a.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        loop {
            let event = tokio::select! {_=a.stop.cancelled()=>return,_=tick.tick()=>V::Null,raw=rx.recv()=>match raw{Ok(s)=>serde_json::from_str::<V>(&s).unwrap_or_default(),Err(_)=>continue}};
            let app = a.clone();
            let rt = tokio::runtime::Handle::current();
            let _ = tokio::task::spawn_blocking(move || {
                let rows = list(&app.db.lock().unwrap(), "automation").unwrap_or_default();
                for row in rows {
                    if row["status"] == "active"
                        && (event.is_null()
                            && (row["nextDueAt"].as_i64().is_some_and(|t| t <= now())
                                || row["expires"].as_i64().is_some_and(|t| t <= now()))
                            || !event.is_null() && row["trigger"]["event"] == event["type"])
                        && let Some(k) = row["id"].as_str()
                    {
                        let _ = fire(&app, &rt, k, &event, false);
                    }
                }
            })
            .await;
        }
    });
    Ok(())
}
