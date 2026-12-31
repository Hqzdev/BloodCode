//! Connections are defined only by trusted profile configuration.
use super::*;
use sha2::Digest;
use store::*;
pub fn methods(cfg: &V, provider: &str) -> Vec<V> {
    let Some(list) = cfg["native"]["integrations"][provider].as_object() else {
        return vec![];
    };
    list.iter()
        .filter_map(|(k, opts)| {
            let kind = opts["type"].as_str()?;
            if !matches!(kind, "external" | "oauth" | "command") {
                return None;
            }
            let mut out = json!({"id":k,"label":opts["label"].as_str().unwrap_or(k),"type":kind});
            merge(&mut out, opts, &["form", "command"]);
            Some(out)
        })
        .collect()
}
fn save(a: &App, d: &str, provider: &str, token: &str, label: &V) -> Result<V> {
    credentials::handle(
        a,
        "POST",
        &["integration", provider, "connect", "key"],
        d,
        &json!({"key":token,"label":label}),
    )
}
fn finish(a: &App, attempt: &str, result: Result<V>) -> Result<()> {
    let status = if result.is_ok() {
        json!({"status":"complete"})
    } else {
        json!({"status":"failed","message":"Connection failed"})
    };
    let mut db = a.attempts.lock().unwrap();
    if let Some(x) = db.get_mut(attempt) {
        x["status"] = status;
        x["verifier"] = V::Null
    }
    result.map(|_| ())
}
pub fn handle(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    m: &str,
    p: &[&str],
    d: &str,
    v: &V,
) -> Result<V> {
    if m == "POST" && p == ["experimental", "integration", "wellknown"] {
        let mut endpoint = url(&key(v, "url")?)?;
        endpoint.set_path("/.well-known/opencode");
        endpoint.set_query(None);
        endpoint.set_fragment(None);
        let desc = response(http()?.get(endpoint.clone()).send()?)?;
        let name = key(&desc, "env")?;
        local_name(&name)?;
        put(
            &a.db.lock().unwrap(),
            "discovery",
            endpoint.as_str(),
            &json!({"env":name,"url":endpoint.as_str()}),
        )?;
        return Ok(V::Null);
    }
    let ["integration", provider, "connect", kind, tail @ ..] = p else {
        bail!("Invalid connection")
    };
    let cfg = config(config_file(&a.root))?;
    if let [attempt, rest @ ..] = tail {
        let mut x = {
            let mut db = a.attempts.lock().unwrap();
            let x = db.get_mut(*attempt).context("Missing attempt")?;
            ensure!(
                x["provider"] == *provider && x["type"] == *kind && x["directory"] == d,
                "Missing attempt"
            );
            if x["time"]["expires"].as_i64().unwrap_or(0) <= now() {
                x["status"] = json!({"status":"expired"});
                x["verifier"] = V::Null
            }
            match (m, rest) {
                ("DELETE", []) => {
                    db.remove(*attempt);
                    return Ok(V::Null);
                }
                ("GET", []) => {
                    let mut out = x["status"].clone();
                    out["time"] = x["time"].clone();
                    return Ok(scoped(d, out));
                }
                ("POST", ["complete"]) if *kind == "oauth" => {
                    ensure!(
                        x["status"]["status"] == "pending" && x["verifier"].is_string(),
                        "Inactive attempt"
                    );
                    let copy = x.clone();
                    x["verifier"] = V::Null;
                    copy
                }
                _ => bail!("Invalid attempt operation"),
            }
        };
        let exchange = || -> Result<V> {
            let opts = &cfg["native"]["integrations"][provider][key(&x, "methodID")?];
            let mut code = key(v, "code")?;
            if let Ok(callback) = url::Url::parse(&code) {
                let pairs = callback.query_pairs().into_owned().collect::<Query>();
                ensure!(
                    pairs.get("state").is_some_and(|s| s == attempt),
                    "Invalid state"
                );
                code = pairs
                    .get("code")
                    .context("Expected authorization code")?
                    .clone()
            }
            let form = json!({"grant_type":"authorization_code","code":code,"code_verifier":x["verifier"],"client_id":opts["clientID"],"redirect_uri":opts["redirectURI"]});
            let token = response(
                http()?
                    .post(url(&key(opts, "tokenURL")?)?)
                    .form(&form)
                    .send()?,
            )?;
            save(a, d, provider, &key(&token, "access_token")?, &x["label"])
        };
        finish(a, attempt, exchange())?;
        x["verifier"] = V::Null;
        return Ok(V::Null);
    }
    ensure!(m == "POST", "Invalid connection request");
    let method = key(v, "methodID")?;
    let opts = &cfg["native"]["integrations"][provider][&method];
    ensure!(
        opts["type"] == *kind,
        "Missing configured integration method"
    );
    if *kind == "external" {
        return save(a, d, provider, &env::var(key(opts, "env")?)?, &v["label"]);
    }
    let attempt = id("attempt");
    let time = json!({"created":now(),"expires":now()+600_000});
    let mut record = json!({"directory":d,"provider":provider,"methodID":method,"type":kind,"label":v["label"],"time":time,"status":{"status":"pending"}});
    let mut result = json!({"attemptID":attempt,"time":time});
    let mut db = a.attempts.lock().unwrap();
    db.retain(|_, x| x["time"]["expires"].as_i64().unwrap_or(0) > now());
    ensure!(db.len() < 256, "Too many connection attempts");
    match *kind {
        "oauth" => {
            let verifier = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
            let challenge = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
            let mut endpoint = url(&key(opts, "authorizationURL")?)?;
            endpoint
                .query_pairs_mut()
                .append_pair("client_id", &key(opts, "clientID")?)
                .append_pair("redirect_uri", &key(opts, "redirectURI")?)
                .append_pair("response_type", "code")
                .append_pair("state", &attempt)
                .append_pair("code_challenge_method", "S256")
                .append_pair("code_challenge", &challenge);
            if let Some(scope) = opts["scope"].as_str() {
                endpoint.query_pairs_mut().append_pair("scope", scope);
            }
            record["verifier"] = json!(verifier);
            result["mode"] = json!("code");
            result["paste"] = json!(true);
            result["url"] = json!(endpoint.as_str());
            result["instructions"] =
                json!("Paste the authorization code or the complete redirect URL.");
        }
        "command" => {
            let args = opts["command"]
                .as_array()
                .context("Missing command")?
                .iter()
                .map(|s| s.as_str().map(str::to_owned).context("Invalid command"))
                .collect::<Result<Vec<_>>>()?;
            ensure!(
                !args.is_empty() && Path::new(&args[0]).is_absolute(),
                "Use an absolute path to a trusted credential helper"
            );
            let (app, id, provider, d, label) = (
                a.clone(),
                attempt.clone(),
                provider.to_string(),
                d.to_string(),
                v["label"].clone(),
            );
            rt.spawn(async move{
                let task=async{
                    let mut cmd=tokio::process::Command::new(&args[0]);
                    #[cfg(windows)] cmd.creation_flags(0x08000000);
                    let out=cmd.args(&args[1..]).current_dir(&app.root).kill_on_drop(true).output().await?;
                    ensure!(out.status.success()&&out.stdout.len()<=2500,"Helper failed");
                    let token=std::str::from_utf8(&out.stdout)?.trim();
                    ensure!(app.attempts.lock().unwrap().contains_key(&id),"Cancelled");
                    save(&app,&d,&provider,token,&label)
                };
                let result=tokio::select!{_=app.stop.cancelled()=>return,_=tokio::time::sleep(Duration::from_secs(120))=>Err(anyhow::anyhow!("Timeout")),r=task=>r};
                let _=finish(&app,&id,result);
            });
        }
        _ => bail!("Unknown connection method"),
    }
    db.insert(attempt, record);
    Ok(scoped(d, result))
}
