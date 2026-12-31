//! Short-lived pairing codes and OpenCode mobile notifications v2.
use super::*;
use ring::{
    aead, agreement, hkdf,
    rand::{SecureRandom, SystemRandom},
};
use store::*;
const CONTEXT: &str = "OpenCode mobile notifications v2";
#[derive(Default)]
pub struct Tickets(Mutex<HashMap<String, (i64, V)>>);
impl Tickets {
    pub fn issue(&self, kind: &str, seconds: i64, scope: V) -> Result<String> {
        let mut map = self.0.lock().unwrap();
        map.retain(|_, (t, _)| *t > now());
        ensure!(map.len() < 1024, "Ticket capacity reached");
        let code = Uuid::new_v4().simple().to_string();
        map.insert(format!("{kind}/{code}"), (now() + seconds * 1000, scope));
        Ok(code)
    }
    pub fn check(&self, kind: &str, token: &str, consume: bool) -> Option<V> {
        let mut map = self.0.lock().unwrap();
        let k = format!("{kind}/{token}");
        let (expires, v) = if consume {
            map.remove(&k)?
        } else {
            map.get(&k)?.clone()
        };
        (expires > now()).then_some(v)
    }
}
pub fn auth(a: &App, h: &HeaderMap) -> bool {
    let Some(value) = h.get("authorization").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Some(encoded) = value.strip_prefix("Basic ") else {
        return false;
    };
    let Ok(bytes) = STANDARD.decode(encoded) else {
        return false;
    };
    let Some(secret) = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.strip_prefix("opencode:"))
    else {
        return false;
    };
    a.tickets.check("auth", secret, false).is_some()
}
pub fn exchange(a: &App, code: &str) -> Result<V> {
    ensure!(
        a.tickets.check("pair", code, true).is_some(),
        "Invalid or expired code"
    );
    Ok(json!({"token":a.tickets.issue("auth",86400,V::Null)?}))
}
fn agree(device: &str, phone: &str) -> Result<(String, String)> {
    let rng = SystemRandom::new();
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
        .map_err(|_| anyhow::anyhow!("Key generation failed"))?;
    let public = private
        .compute_public_key()
        .map_err(|_| anyhow::anyhow!("Key export failed"))?;
    let bytes = STANDARD.decode(phone)?;
    ensure!(
        bytes.len() == 65 && bytes[0] == 4,
        "Expected P-256 public key"
    );
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, bytes);
    let secret = agreement::agree_ephemeral(private, &peer, |key| {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, device.as_bytes()).extract(key);
        let mut out = [0u8; 32];
        prk.expand(&[CONTEXT.as_bytes()], hkdf::HKDF_SHA256)?
            .fill(&mut out)?;
        Ok::<_, ring::error::Unspecified>(out)
    })
    .and_then(|r| r)
    .map_err(|_| anyhow::anyhow!("Invalid public key"))?;
    Ok((STANDARD.encode(public.as_ref()), STANDARD.encode(secret)))
}
fn seal(device: &str, secret: &str, v: &V) -> Result<String> {
    let mut nonce = [0; 12];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| anyhow::anyhow!("Randomness unavailable"))?;
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, &STANDARD.decode(secret)?)
        .map_err(|_| anyhow::anyhow!("Invalid key"))?;
    let mut payload = serde_json::to_vec(v)?;
    aead::LessSafeKey::new(key)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(format!("{CONTEXT}:{device}").as_bytes()),
            &mut payload,
        )
        .map_err(|_| anyhow::anyhow!("Sealing failed"))?;
    Ok(STANDARD.encode([&nonce[..], &payload].concat()))
}
fn bell(v: &V) -> Result<V> {
    ensure!(
        matches!(v["level"].as_str(), Some("all" | "attention" | "none")),
        "Invalid notification level"
    );
    Ok(storage::clean(
        json!({"level":v["level"],"until":v["until"]}),
    ))
}
fn vault(a: &App, k: &str) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(
        &format!(
            "BloodCode/push/{}",
            sha(format!("{}:{k}", a.root.display()).as_bytes())
        ),
        "device",
    )?)
}
pub fn handle(a: &App, m: &str, p: &[&str], v: &V) -> Result<V> {
    let db = a.db.lock().unwrap();
    let mut state = get(&db, "push", "state")?
        .unwrap_or_else(|| json!({"sessions":{},"settings":{"paused":false}}));
    let mut ret = V::Null;
    match (m, p) {
        ("GET", []) => {
            state["devices"] = V::Array(
                list(&db, "device")?
                    .into_iter()
                    .filter(|v| v["device"]["expiresAt"].as_i64().unwrap_or(0) > now())
                    .map(|mut v| v["device"].take())
                    .collect(),
            );
            return Ok(data(state));
        }
        ("PUT", ["settings"]) => {
            ensure!(v["paused"].is_boolean(), "Expected paused");
            state["settings"] = storage::clean(json!({"paused":v["paused"],"until":v["until"]}));
            ret = data(state["settings"].clone())
        }
        ("PUT", ["session", sid]) => {
            state["sessions"][sid] = bell(v)?;
            ret = data(state["sessions"][sid].clone());
        }
        ("DELETE", ["session", sid]) => {
            state["sessions"].as_object_mut().unwrap().remove(*sid);
        }
        ("PUT", ["device", k]) => {
            let endpoint = url(&key(v, "callbackURL")?)?;
            ensure!(endpoint.scheme() == "https", "Expected HTTPS callback");
            ensure!(
                v["expiresAt"].as_i64().unwrap_or(0) > now(),
                "Expired device"
            );
            let (public, secret) = agree(k, &key(v, "publicKey")?)?;
            let mut device=get(&db,"device",k)?.map(|x|x["device"].clone()).unwrap_or_else(||json!({"id":k,"sessions":{},"paused":false,"settings":{"default":"all"},"time":{"created":now()}}));
            merge(
                &mut device,
                v,
                &["name", "platform", "settings", "expiresAt"],
            );
            device["time"]["updated"] = json!(now());
            vault(a, k)?.set_password(&secret)?;
            put(
                &db,
                "device",
                k,
                &json!({"device":device,"endpoint":endpoint.as_str()}),
            )?;
            return Ok(data(json!({"publicKey":public})));
        }
        ("DELETE", ["device", k]) => {
            if del(&db, "device", k)? {
                vault(a, k)?.delete_credential()?
            }
            return Ok(V::Null);
        }
        (_, ["device", k, tail @ ..]) => {
            let mut entry = need(&db, "device", k)?;
            let device = &mut entry["device"];
            match (m, tail) {
                ("PATCH", []) => {
                    merge(device, v, &["paused", "settings"]);
                    device["time"]["updated"] = json!(now());
                    ret = data(device.clone())
                }
                ("PUT", ["session", sid]) => {
                    device["sessions"][sid] = bell(v)?;
                    ret = data(device["sessions"][sid].clone())
                }
                ("DELETE", ["session", sid]) => {
                    device["sessions"].as_object_mut().unwrap().remove(*sid);
                }
                _ => bail!("Unsupported push request"),
            }
            put(&db, "device", k, &entry)?;
            return Ok(ret);
        }
        _ => bail!("Unsupported push request"),
    }
    put(&db, "push", "state", &state)?;
    Ok(ret)
}
fn deliver(a: &App, event: &V, kind: &str) -> Result<()> {
    let (devices, state) = {
        let db = a.db.lock().unwrap();
        (
            list(&db, "device")?,
            get(&db, "push", "state")?.unwrap_or_default(),
        )
    };
    let settings = &state["settings"];
    if settings["paused"] == true && settings["until"].as_i64().is_none_or(|t| t > now()) {
        return Ok(());
    }
    let sid = event["data"]["sessionID"]
        .as_str()
        .or(event["data"]["form"]["sessionID"].as_str())
        .unwrap_or("");
    for item in devices {
        let device = &item["device"];
        let id = key(device, "id")?;
        if device["paused"] == true || device["expiresAt"].as_i64().unwrap_or(0) <= now() {
            continue;
        }
        let level = [&device["sessions"][sid], &state["sessions"][sid]]
            .into_iter()
            .filter(|b| b["until"].as_i64().is_none_or(|t| t > now()))
            .find_map(|b| b["level"].as_str())
            .or(device["settings"]["default"].as_str())
            .unwrap_or("all");
        if level == "none" || level == "attention" && kind == "turn" {
            continue;
        }
        let message = json!({"v":1,"type":kind,"id":event["id"],"sessionID":sid,"title":"BloodCode","body":event["type"],"time":now()});
        let encrypted = seal(&id, &vault(a, &id)?.get_password()?, &message)?;
        let res = http()?
            .post(url(&key(&item, "endpoint")?)?)
            .json(&json!({"box":encrypted}))
            .send()?;
        if res.status().as_u16() == 410 {
            handle(a, "DELETE", &["device", &id], &V::Null)?;
        }
    }
    Ok(())
}
pub fn listen(a: &Shared) {
    let mut rx = a.events.subscribe();
    let a = a.clone();
    tokio::spawn(async move {
        loop {
            let raw = tokio::select! {_=a.stop.cancelled()=>return,x=rx.recv()=>match x{Ok(s)=>s,Err(_)=>continue}};
            if !raw.contains("session.execution.")
                && !raw.contains("permission.asked")
                && !raw.contains("form.created")
            {
                continue;
            }
            let Ok(v) = serde_json::from_str::<V>(&raw) else {
                continue;
            };
            let k = match v["type"].as_str() {
                Some("session.execution.succeeded" | "session.execution.failed") => "turn",
                Some("permission.asked") => "permission",
                Some("form.created") => "form",
                _ => continue,
            };
            let app = a.clone();
            let _ = tokio::task::spawn_blocking(move || deliver(&app, &v, k)).await;
        }
    });
}
