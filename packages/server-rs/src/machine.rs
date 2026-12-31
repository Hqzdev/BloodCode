//! Worker link v3/v4. Noise runs in snow, Ed25519 operations in ring.
//! Only the authenticated worker's file API and own updater are exposed here.
use super::*;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{self, Ed25519KeyPair, KeyPair},
};
use store::*;
use tokio::sync::{mpsc, oneshot};
struct Call(V, oneshot::Sender<V>);
struct Worker {
    status: V,
    tx: mpsc::Sender<Call>,
    cancel: CancellationToken,
}
#[derive(Default)]
pub struct Registry {
    peers: Mutex<HashMap<String, Worker>>,
    identity: Mutex<Option<Arc<Ed25519KeyPair>>>,
}
fn identity(a: &App) -> Result<Arc<Ed25519KeyPair>> {
    let mut cached = a.machines.identity.lock().unwrap();
    if let Some(ref pair) = *cached {
        return Ok(pair.clone());
    }
    let vault = keyring::Entry::new(
        &format!("BloodCode/machine/{}", sha(path_str(&a.root).as_bytes())),
        "home",
    )?;
    let bytes = match vault.get_password() {
        Ok(s) => STANDARD.decode(s)?,
        Err(keyring::Error::NoEntry) => {
            let data = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .map_err(|_| anyhow::anyhow!("Identity generation failed"))?;
            vault.set_password(&STANDARD.encode(data.as_ref()))?;
            data.as_ref().to_vec()
        }
        Err(e) => return Err(e.into()),
    };
    let pair = Arc::new(
        Ed25519KeyPair::from_pkcs8(&bytes)
            .map_err(|_| anyhow::anyhow!("Invalid machine identity"))?,
    );
    *cached = Some(pair.clone());
    Ok(pair)
}
fn unpair(a: &App, k: &str) {
    if let Some(w) = a.machines.peers.lock().unwrap().remove(k) {
        w.cancel.cancel()
    }
}
fn invite(a: &App, v: &V) -> Result<V> {
    let name = key(v, "name")?;
    ensure!(
        (2..=63).contains(&name.len())
            && name.as_bytes()[0].is_ascii_lowercase()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && name != "local",
        "Invalid machine name"
    );
    let mut reach = v["reach"].as_array().context("Missing reach")?.clone();
    if reach.is_empty() {
        reach.push(json!({"type":"url","url":a.info["urls"][0]}))
    }
    for r in &reach {
        ensure!(r["type"] == "url", "Expected URL reach");
        url(&key(r, "url")?)?;
    }
    let pair = identity(a)?;
    let mut secret = [0; 32];
    SystemRandom::new()
        .fill(&mut secret)
        .map_err(|_| anyhow::anyhow!("No RNG"))?;
    let expires = now() + 300000;
    let wire = json!({"v":1,"home":URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()),"secret":URL_SAFE_NO_PAD.encode(secret),"expires":expires,"reach":reach});
    let join = format!("ocjoin_{}", URL_SAFE_NO_PAD.encode(wire.to_string()));
    ensure!(join.len() <= 4096, "Invite too large");
    let db = a.db.lock().unwrap();
    ensure!(
        get(&db, "machine", &name)?.is_none() || v["replace"] == true,
        "Busy machine name"
    );
    unpair(a, &name);
    put(
        &db,
        "machine",
        &name,
        &json!({"id":name,"expires":expires,"digest":sha(&secret)}),
    )?;
    Ok(data(
        json!({"name":name,"join":join,"expires":expires,"reach":reach}),
    ))
}
fn authenticate(a: &App, body: &[u8]) -> Result<String> {
    let public = URL_SAFE_NO_PAD.encode(&body[..32]);
    let digest = sha(&body[97..]);
    let db = a.db.lock().unwrap();
    let rows = list(&db, "machine")?;
    ensure!(body[96] <= 1, "Invalid join");
    if body[96] == 0 {
        ensure!(body[97..] == [0; 32], "Expected empty secret");
        return key(
            rows.iter()
                .find(|x| x["public"] == public)
                .context("Unknown machine")?,
            "id",
        );
    }
    ensure!(
        !rows.iter().any(|x| x["public"] == public),
        "Duplicate worker"
    );
    let row = rows
        .iter()
        .find(|x| {
            x["expires"].as_i64().unwrap_or_default() > now()
                && x["digest"]
                    .as_str()
                    .is_some_and(|d| bool::from(d.as_bytes().ct_eq(digest.as_bytes())))
        })
        .context("Invite expired")?;
    let name = key(row, "id")?;
    put(&db, "machine", &name, &json!({"id":name,"public":public}))?;
    Ok(name)
}
async fn recv(ws: &mut WebSocket) -> Result<Bytes> {
    loop {
        match ws.recv().await.context("Disconnected")?? {
            Message::Binary(b) => return Ok(b),
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => bail!("Expected binary"),
        }
    }
}
struct Link {
    ws: WebSocket,
    noise: snow::TransportState,
    mux: bool,
}
impl Link {
    async fn send(&mut self, raw: &[u8]) -> Result<()> {
        let mut b = vec![0; raw.len() + 16];
        let n = self.noise.write_message(raw, &mut b)?;
        b.truncate(n);
        if self.noise.sending_nonce() % (1 << 20) == 0 {
            self.noise.rekey_outgoing()
        }
        self.ws.send(Message::Binary(b.into())).await?;
        Ok(())
    }
    async fn read(&mut self) -> Result<V> {
        let mut raw = Vec::new();
        loop {
            let b = recv(&mut self.ws).await?;
            let mut buf = vec![0; b.len()];
            let n = self.noise.read_message(&b, &mut buf)?;
            buf.truncate(n);
            if self.noise.receiving_nonce() % (1 << 20) == 0 {
                self.noise.rekey_incoming()
            }
            ensure!(
                n > 0 && raw.len() + n < 16777216,
                "Invalid machine message length"
            );
            if self.mux {
                ensure!(n >= 5, "Missing mux header");
                if matches!(buf[0], 0x10 | 0x50) {
                    continue;
                }
                ensure!(
                    matches!(buf[0], 0x40 | 0x42) && buf[1..5] == [0, 0, 0, 1],
                    "Unexpected mux channel"
                );
                raw.extend_from_slice(&buf[5..]);
                if n > 5 {
                    self.send(&[&[0x50, 0, 0, 0, 1][..], &((n - 5) as u32).to_be_bytes()].concat())
                        .await?
                }
                if buf[0] == 0x42 {
                    break;
                }
            } else {
                ensure!(buf[0] <= 1, "Invalid frame");
                raw.extend_from_slice(&buf[1..]);
                if buf[0] == 0 {
                    break;
                }
            }
        }
        Ok(serde_json::from_slice(&raw)?)
    }
}
async fn handshake(a: &Shared, mut ws: WebSocket) -> Result<(String, Link, V, String)> {
    let app = a.clone();
    let pair = tokio::task::spawn_blocking(move || identity(&app)).await??;
    let builder = snow::Builder::new("Noise_XX_25519_AESGCM_SHA256".parse()?);
    let local = builder.generate_keypair()?;
    let mut noise = builder
        .prologue(b"opencode-link-v1")?
        .local_private_key(&local.private)?
        .build_responder()?;
    let mut buf = [0; 512];
    let first = recv(&mut ws).await?;
    ensure!(first.len() == 32, "Invalid client key");
    noise.read_message(&first, &mut buf)?;
    let sig = pair.sign(
        &[
            &b"opencode-link-v1/home:"[..],
            &local.public,
            noise.get_handshake_hash(),
        ]
        .concat(),
    );
    let n = noise.write_message(
        &[pair.public_key().as_ref(), sig.as_ref()].concat(),
        &mut buf,
    )?;
    ws.send(Message::Binary(Bytes::copy_from_slice(&buf[..n])))
        .await?;
    let hash = noise.get_handshake_hash().to_vec();
    let n = noise.read_message(&recv(&mut ws).await?, &mut buf)?;
    ensure!(n == 129, "Invalid identity");
    let challenge = [
        &b"opencode-link-v1/machine:"[..],
        noise.get_remote_static().context("Missing identity")?,
        &hash,
    ]
    .concat();
    signature::UnparsedPublicKey::new(&signature::ED25519, &buf[..32])
        .verify(&challenge, &buf[32..96])
        .map_err(|_| anyhow::anyhow!("Signature refused"))?;
    let name = authenticate(a, &buf[..n])?;
    let mut link = Link {
        ws,
        noise: noise.into_transport_mode()?,
        mux: false,
    };
    link.send(name.as_bytes()).await?;
    let hello = link.read().await?;
    ensure!(
        hello["type"] == "hello" && matches!(hello["protocol"].as_u64(), Some(3 | 4)),
        "Unsupported worker version"
    );
    if hello["protocol"] == 4 {
        link.mux = true;
        link.send(
            &[
                &[0x10, 0, 0, 0, 0][..],
                json!({"version":1,"controlCredit":524288,"channels":[]})
                    .to_string()
                    .as_bytes(),
            ]
            .concat(),
        )
        .await?
    }
    Ok((name, link, hello, URL_SAFE_NO_PAD.encode(&buf[..32])))
}
async fn serve(a: Shared, ws: WebSocket) -> Result<()> {
    let (name, mut link, hello, public) =
        tokio::time::timeout(Duration::from_secs(10), handshake(&a, ws)).await??;
    let (tx, mut rx) = mpsc::channel::<Call>(16);
    let cancel = a.stop.child_token();
    let status = storage::clean(
        json!({"type":"online","os":hello["os"],"arch":hello["arch"],"version":hello["version"]}),
    );
    {
        let db = a.db.lock().unwrap();
        ensure!(
            need(&db, "machine", &name)?["public"] == public,
            "Revoked machine"
        );
        if let Some(old) = a.machines.peers.lock().unwrap().insert(
            name.clone(),
            Worker {
                status,
                tx: tx.clone(),
                cancel: cancel.clone(),
            },
        ) {
            old.cancel.cancel()
        }
    }
    let mut seq = 0u64;
    let mut active = None;
    loop {
        tokio::select! {
            _=cancel.cancelled()=>break,
            call=rx.recv(),if active.is_none()=>{
                let Some(Call(mut payload,reply))=call else{break};
                seq+=1;payload["req"]=json!(seq);
                let mut buf=if link.mux{vec![0x42,0,0,0,1]}else{vec![0]};
                buf.extend_from_slice(payload.to_string().as_bytes());
                if link.send(&buf).await.is_err(){break}
                active=Some(reply)
            },
            res=link.read()=>{
                let Ok(v)=res else{break};
                if v["req"]==seq&&let Some(reply)=active.take(){let _=reply.send(v);}
            }
        }
    }
    let mut peers = a.machines.peers.lock().unwrap();
    if peers.get(&name).is_some_and(|w| w.tx.same_channel(&tx)) {
        peers.remove(&name);
    }
    Ok(())
}
pub async fn link(State(a): State<Shared>, h: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if h.contains_key("origin") {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(65535)
        .on_upgrade(move |socket| async move {
            let _ = serve(a, socket).await;
        })
}

async fn rpc(a: &App, name: &str, payload: V) -> Result<V> {
    let tx = a
        .machines
        .peers
        .lock()
        .unwrap()
        .get(name)
        .context("Missing online machine")?
        .tx
        .clone();
    let (reply, rx) = oneshot::channel();
    tx.try_send(Call(payload, reply))
        .map_err(|_| anyhow::anyhow!("Busy machine"))?;
    let result = tokio::time::timeout(Duration::from_secs(20), rx).await??;
    ensure!(result["ok"] == true, "Machine rejected request");
    Ok(result)
}
pub fn has_ticket(a: &App, uri: &Uri) -> bool {
    let q = query(uri);
    let (Some(ticket), Some(path)) = (q.get("ticket"), q.get("path")) else {
        return false;
    };
    a.tickets
        .check("file", ticket, true)
        .is_some_and(|v| v == *path)
}
pub fn handle(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    m: &str,
    p: &[&str],
    q: &Query,
    v: &V,
) -> Result<Response> {
    let result = match (m, p) {
        ("GET", []) => {
            let rows = list(&a.db.lock().unwrap(), "machine")?;
            let peers = a.machines.peers.lock().unwrap();
            let out = rows
                .iter()
                .filter_map(|x| {
                    let name = x["id"].as_str()?;
                    let status = if let Some(w) = peers.get(name) {
                        w.status.clone()
                    } else if x["public"].is_string() {
                        json!({"type":"offline"})
                    } else if x["expires"].as_i64()? > now() {
                        json!({"type":"unpaired"})
                    } else {
                        return None;
                    };
                    Some(json!({"id":name,"status":status}))
                })
                .collect::<Vec<_>>();
            data(out)
        }
        ("POST", []) => invite(a, v)?,
        ("DELETE", [name]) => {
            ensure!(
                del(&a.db.lock().unwrap(), "machine", name)?,
                "Missing machine"
            );
            unpair(a, name);
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        ("POST", [name, "update"]) => {
            let version = v["version"].as_str().unwrap_or("0.2.0");
            local_name(version)?;
            let mode = v["mode"].as_str().unwrap_or("drain");
            ensure!(matches!(mode, "drain" | "force"), "Invalid update mode");
            let r = rt.block_on(rpc(
                a,
                name,
                json!({"type":"update","version":version,"mode":mode}),
            ))?;
            data(storage::clean(
                json!({"machine":name,"version":version,"state":key(&r,"state")?,"activeForwards":r["activeForwards"],"runningProcesses":r["runningProcesses"]}),
            ))
        }
        (_, ["file", op]) => {
            let full = q.get("path").context("Missing path")?;
            let (name, path) = full.split_once(':').context("Expected machine:path")?;
            local_name(name)?;
            ensure!(
                path.len() <= 8192
                    && !path.contains('\0')
                    && (path.starts_with('/')
                        || path.starts_with('~')
                        || path.as_bytes().get(1) == Some(&b':')),
                "Expected an absolute worker path"
            );
            ensure!(
                a.machines.peers.lock().unwrap().contains_key(name),
                "Missing online machine"
            );
            match (m, *op) {
                ("POST", "ticket") => {
                    let t = a.tickets.issue("file", 60, json!(full))?;
                    let link = format!(
                        "{}/api/experimental/machine/file/read?path={}&ticket={}",
                        key(&json!({"url":a.info["urls"][0]}), "url")?,
                        encoded(full),
                        t
                    );
                    data(json!({"url":link,"expires":now()+60000}))
                }
                ("GET", "list") => {
                    let r =
                        rt.block_on(rpc(a, name, json!({"type":"fs","call":"list","path":path})))?;
                    let mut out = Vec::new();
                    for e in r["result"].as_array().context("Invalid listing")? {
                        let k = key(e, "name")?;
                        if k.contains(['\\', '/']) || matches!(k.as_str(), "." | "..") {
                            continue;
                        }
                        if matches!(e["type"].as_str(), Some("file" | "directory")) {
                            out.push(json!({"type":e["type"],"path":format!("{}/{k}",full.trim_end_matches(['\\','/']))}))
                        }
                    }
                    data(out)
                }
                ("GET", "read") => {
                    let mut bytes = Vec::new();
                    let mut info = None;
                    loop {
                        let r=rt.block_on(rpc(a,name,json!({"type":"fs","call":"read","path":path,"range":{"offset":bytes.len(),"length":262144}})))?;
                        let payload = &r["result"];
                        let size = payload["info"]["size"].as_u64().context("Expected size")?;
                        ensure!(
                            size <= 67108864 && info.as_ref().is_none_or(|v| v == &payload["info"]),
                            "File changed or too large"
                        );
                        info = Some(payload["info"].clone());
                        let chunk = STANDARD
                            .decode(key(payload, "bytes").or_else(|e| {
                                if size == 0 { Ok(String::new()) } else { Err(e) }
                            })?)?;
                        ensure!(
                            bytes.len() + chunk.len() <= size as usize,
                            "Invalid worker read"
                        );
                        bytes.extend_from_slice(&chunk);
                        if bytes.len() == size as usize {
                            break;
                        }
                        ensure!(!chunk.is_empty(), "Truncated file")
                    }
                    return Ok(raw(
                        bytes,
                        mime_guess::from_path(path).first_or_octet_stream().as_ref(),
                    ));
                }
                _ => bail!("Invalid file operation"),
            }
        }
        _ => bail!("Unsupported machine operation"),
    };
    Ok(Json(result).into_response())
}
