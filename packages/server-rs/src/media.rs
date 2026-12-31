//! OpenAI-compatible multimedia and profile-configured voice providers.
use super::*;
use reqwest::blocking::{
    RequestBuilder,
    multipart::{Form, Part},
};
use store::*;
fn file(v: &V) -> Result<Part> {
    let bytes = STANDARD.decode(key(v, "data")?)?;
    Ok(Part::bytes(bytes)
        .file_name(v["name"].as_str().unwrap_or("file").to_string())
        .mime_str(&key(v, "mime")?)?)
}
fn bytes(res: reqwest::blocking::Response) -> Result<(Vec<u8>, String)> {
    use std::io::Read;
    ensure!(
        res.status().is_success(),
        "Media endpoint returned {}",
        res.status()
    );
    let mime = res
        .headers()
        .get("content-type")
        .and_then(|s| s.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let mut b = Vec::new();
    res.take(67108865).read_to_end(&mut b)?;
    ensure!(b.len() <= 67108864, "Media too large");
    Ok((b, mime))
}
pub fn handle(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    m: &str,
    p: &[&str],
    v: &V,
) -> Result<Response> {
    let cfg = config(config_file(&a.root))?;
    if let ["voice", kind] = p {
        let voice = &cfg["native"]["voice"];
        if m == "GET" && *kind == "models" {
            let models = voice.get("models").cloned().unwrap_or(json!([]));
            return Ok(
                Json(data(json!({"models":models,"default":voice["default"]}))).into_response(),
            );
        }
        ensure!(m == "POST" && *kind == "session", "Invalid voice operation");
        let endpoint = url(&key(voice, "sessionURL")?)?;
        let session = response(http()?.post(endpoint).json(v).send()?)?;
        let transport = &session["transport"];
        ensure!(
            transport["type"] == v["transport"]["type"] && !transport.is_null(),
            "Invalid voice transport"
        );
        return Ok(Json(data(json!({"transport":transport}))).into_response());
    }
    if p == ["generate", "decisions"] && m == "POST" {
        let prompt = format!(
            "Return only JSON {{\"answers\":[...]}}. Answer each predicate, score or choice as specified, preserving question IDs and types. Questions: {}. Input data: {}",
            v["questions"], v["input"]
        );
        let reply = rt.block_on(inference::standalone(
            a,
            None,
            json!({"prompt":prompt,"model":v["model"]}),
        ))?;
        let result: V = serde_json::from_str(
            key(&reply["data"], "text")?
                .trim()
                .trim_start_matches("\u{60}\u{60}\u{60}json")
                .trim_end_matches("\u{60}\u{60}\u{60}"),
        )?;
        ensure!(
            result["answers"]
                .as_array()
                .context("Missing answers")?
                .len()
                == v["questions"]
                    .as_array()
                    .context("Expected questions")?
                    .len(),
            "Wrong answer count"
        );
        return Ok(Json(data(result)).into_response());
    }
    let job = match (m, p) {
        ("GET", ["generate", "video", id]) => need(&a.db.lock().unwrap(), "video", id)?,
        _ => V::Null,
    };
    if !job["result"].is_null() {
        return Ok(Json(data(job["result"].clone())).into_response());
    }
    let model = if job.is_null() {
        &v["model"]
    } else {
        &job["model"]
    };
    let name = key(model, "id")?;
    let provider = key(model, "providerID")?;
    let opts = cfg["native"]["media"]
        .get(&provider)
        .unwrap_or(&cfg["provider"][&provider]["options"]);
    let mut base = opts["baseURL"].as_str().unwrap_or("");
    if base.is_empty() && provider == "openai" {
        base = "https://api.openai.com/v1"
    }
    let base = url(base)?;
    let token = if let Some(key) = opts["apiKey"].as_str() {
        Some(
            if let Some(var) = key.strip_prefix("{env:").and_then(|s| s.strip_suffix('}')) {
                env::var(var)?
            } else {
                key.to_string()
            },
        )
    } else if provider == "openai" && base.host_str() == Some("api.openai.com") {
        credentials::load(&a.db.lock().unwrap(), "openai")?
            .or_else(|| env::var("OPENAI_API_KEY").ok())
    } else {
        None
    };
    let client = http()?;
    let req = |method: Method, route: &str| -> RequestBuilder {
        let r = client.request(
            method,
            format!("{}/{}", base.as_str().trim_end_matches('/'), route),
        );
        if let Some(token) = &token {
            r.bearer_auth(token)
        } else {
            r
        }
    };
    let result = match (m, p) {
        ("POST", ["generate", "image"]) => {
            let mut body =
                json!({"model":name,"prompt":key(v,"prompt")?,"n":v["n"].as_u64().unwrap_or(1)});
            if let Some(aspect) = v["aspect"].as_str() {
                body["size"] = json!(match aspect {
                    "1:1" => "1024x1024",
                    "16:9" | "3:2" => "1536x1024",
                    _ => "1024x1536",
                })
            }
            let r = if let Some(files) = v["images"].as_array().filter(|f| !f.is_empty()) {
                let mut form = Form::new()
                    .text("model", name)
                    .text("prompt", key(v, "prompt")?);
                for f in files {
                    form = form.part("image[]", file(f)?)
                }
                req(Method::POST, "images/edits").multipart(form)
            } else {
                req(Method::POST, "images/generations").json(&body)
            };
            let reply = response(r.send()?)?;
            let mut out = Vec::new();
            for f in reply["data"].as_array().context("Expected images")? {
                let b64 = key(f, "b64_json")?;
                STANDARD.decode(&b64)?;
                out.push(json!({"type":"image","data":b64,"mime":f["mime"].as_str().unwrap_or("image/png")}))
            }
            json!({"images":out})
        }
        ("POST", ["generate", "speech"]) => {
            let mut body = json!({"model":name,"input":key(v,"text")?,"voice":v["voice"].as_str().unwrap_or("alloy"),"response_format":v["format"].as_str().unwrap_or("mp3")});
            merge(&mut body, v, &["speed", "instructions"]);
            let (b, t) = bytes(req(Method::POST, "audio/speech").json(&body).send()?)?;
            return Ok(raw(b, &t));
        }
        ("POST", ["generate", "transcription"]) => {
            let mut form = Form::new()
                .text("model", name)
                .part("file", file(&v["audio"])?);
            for k in ["language", "prompt"] {
                if let Some(s) = v[k].as_str() {
                    form = form.text(k, s.to_string())
                }
            }
            if let Some(t) = v["timestamps"].as_str() {
                form = form
                    .text("response_format", "verbose_json")
                    .text("timestamp_granularities[]", t.to_string())
            }
            let t = response(
                req(Method::POST, "audio/transcriptions")
                    .multipart(form)
                    .send()?,
            )?;
            key(&t, "text")?;
            t
        }
        ("POST", ["generate", "video"]) => {
            let mut form = Form::new()
                .text("model", name)
                .text("prompt", key(v, "prompt")?);
            if let Some(s) = v["duration"].as_u64() {
                form = form.text("seconds", s.to_string())
            }
            if v.get("start").is_some() {
                form = form.part("input_reference", file(&v["start"])?)
            }
            let j = response(req(Method::POST, "videos").multipart(form).send()?)?;
            let k = id("vid");
            put(
                &a.db.lock().unwrap(),
                "video",
                &k,
                &json!({"model":model,"remote":key(&j,"id")?}),
            )?;
            json!({"id":k,"status":"running"})
        }
        ("GET", ["generate", "video", id]) => {
            let route = format!("videos/{}", encoded(&key(&job, "remote")?));
            let j = response(req(Method::GET, &route).send()?)?;
            let result = match j["status"].as_str() {
                Some("completed") => {
                    let (b, t) = bytes(req(Method::GET, &format!("{route}/content")).send()?)?;
                    let blob = assets::save(&a.db.lock().unwrap(), &b, &t, None, None)?;
                    json!({"id":id,"status":"completed","blobs":[blob]})
                }
                Some(why @ ("failed" | "cancelled" | "expired")) => {
                    json!({"id":id,"status":"error","reason":why,"error":"Video generation failed"})
                }
                _ => return Ok(Json(data(json!({"id":id,"status":"running"}))).into_response()),
            };
            put(
                &a.db.lock().unwrap(),
                "video",
                id,
                &json!({"result":result}),
            )?;
            result
        }
        _ => bail!("Unsupported media request"),
    };
    Ok(Json(data(result)).into_response())
}
