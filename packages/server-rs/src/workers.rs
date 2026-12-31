//! Stateless workers. Private inherited pipes, one stream per lease.
//! The coordinator alone holds DB handles, approvals and write access in the protocol.
use super::*;

use opencode_ai::{Client, StreamEvent, TextRequest, ToolCallPart};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

async fn execute(mut req: V, mut send: impl FnMut(V) -> Result<()>) -> Result<()> {
    ensure!(
        req["v"] == 1 && req["expires"].as_i64().unwrap_or(0) >= now(),
        "Expired or incompatible worker request"
    );
    match req["kind"].as_str() {
        Some("tools") => send(json!({"result":patch::perform(&req["body"])?})),
        Some("model") => {
            let body = &mut req["body"];
            let e: inference::Entry = serde_json::from_value(body["entry"].take())?;
            team::local(&e)?;
            let mut request = TextRequest::messages(
                inference::resolve_model(&e)?,
                serde_json::from_value::<Vec<opencode_ai::Message>>(body["messages"].take())?,
            )
            .system(
                body["system"]
                    .as_str()
                    .context("Missing instructions")?
                    .to_owned(),
            );
            request.max_tokens = Some(
                body["limit"]
                    .as_u64()
                    .context("Missing token limit")?
                    .min(4096),
            );
            for def in
                serde_json::from_value::<Vec<opencode_ai::ToolDefinition>>(body["tools"].take())?
            {
                request = request.tool(def)
            }
            if body["require_tool"] == true && harness::active(&e) {
                request = request.tool_choice(opencode_ai::ToolChoice::required());
            }
            let client = Client::default_http();
            if harness::active(&e) {
                let limit = request.max_tokens.unwrap_or(4096);
                harness::request_options(&mut request, &e, body["deep"] == true, limit);
                harness::context::pack(&e, &client, &mut request).await?;
            }
            let mut stream = client.stream(request).await?;
            while let Some(next) = stream.next().await {
                match next? {
                    StreamEvent::TextDelta(d) => send(json!({"delta":d.text}))?,
                    StreamEvent::ToolCall(t) => {
                        send(json!({"call":ToolCallPart::new(t.id,t.name,t.input)}))?
                    }
                    StreamEvent::Finish(f) => {
                        if let Some(u) = f.usage {
                            send(
                                json!({"in":u.input_tokens.unwrap_or(0),"out":u.output_tokens.unwrap_or(0)}),
                            )?
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        }
        _ => bail!("Unknown worker"),
    }
}

pub async fn serve(kind: &str) -> Result<()> {
    // stdin is a private pipe. Detect lost parent even during a slow inference.
    use std::io::Read;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(1);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        loop {
            let mut len = [0; 4];
            if stdin.read_exact(&mut len).is_err() {
                std::process::exit(0)
            }
            let size = u32::from_le_bytes(len) as usize;
            if size >= 16 * 1024 * 1024 {
                std::process::exit(1)
            }
            let mut frame = vec![0; size];
            if stdin.read_exact(&mut frame).is_err() || tx.blocking_send(frame).is_err() {
                std::process::exit(1)
            }
        }
    });
    while let Some(bytes) = rx.recv().await {
        let req: V = serde_json::from_slice(&bytes)?;
        ensure!(req["kind"] == kind && req["id"].is_string(), "Wrong worker");
        let key = req["id"].clone();
        let output = |data: V| -> Result<()> {
            let mut stdout = std::io::stdout().lock();
            writeln!(stdout, "{}", json!({"id":key,"v":1,"data":data}))?;
            stdout.flush()?;
            Ok(())
        };
        match execute(req, output).await {
            Ok(()) => output(json!({"done":true}))?,
            Err(e) => output(json!({"error":e.to_string().chars().take(320).collect::<String>()}))?,
        }
    }
    Ok(())
}

struct Worker {
    child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    output: BufReader<tokio::process::ChildStdout>,
    idle: std::time::Instant,
}
impl Worker {
    fn start(kind: &str) -> Result<Self> {
        let mut cmd = tokio::process::Command::new(env::current_exe()?);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.args(["--worker", kind])
            .kill_on_drop(true)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for name in ["SystemRoot", "WINDIR", "TEMP", "TMP"] {
            if let Some(val) = env::var_os(name) {
                cmd.env(name, val);
            }
        }
        let mut child = cmd.spawn()?;
        let input = child.stdin.take().context("Worker unavailable")?;
        let output = BufReader::new(child.stdout.take().context("Missing worker pipe")?);
        Ok(Self {
            child,
            input,
            output,
            idle: std::time::Instant::now(),
        })
    }
}

#[derive(Default)]
pub struct Services {
    models: Mutex<Vec<Worker>>,
    tools: Mutex<Vec<Worker>>,
}
impl Services {
    pub fn cleanup(&self) {
        for pool in [&self.models, &self.tools] {
            pool.lock().unwrap().retain_mut(|w| {
                w.idle.elapsed().as_secs() < 45 && matches!(w.child.try_wait(), Ok(None))
            })
        }
    }
    pub async fn call(
        &self,
        kind: &str,
        body: V,
        mut send: impl FnMut(V) -> Result<()>,
    ) -> Result<()> {
        let key = id("rpc");
        let ttl = if kind == "tools" { 30 } else { 300 };
        let req = json!({"v":1,"id":key,"kind":kind,"expires":now()+ttl*1000,"body":body});
        let exec = async {
            if env::var("BLOODCODE_TEAM_WORKERS").as_deref() == Ok("inline") {
                return execute(req, send).await;
            }
            let bytes = serde_json::to_vec(&req)?;
            ensure!(bytes.len() < 16 * 1024 * 1024, "Worker input too large");
            let pool = if kind == "model" {
                &self.models
            } else {
                &self.tools
            };
            // A worker belongs to exactly one call until the final frame. Cancellation,
            // timeouts and protocol errors drop the child, never reusing a partial stream.
            let mut idle = pool.lock().unwrap().pop();
            if let Some(w) = idle.as_mut()
                && w.child.try_wait()?.is_some()
            {
                idle = None
            }
            let mut worker = match idle {
                Some(w) => w,
                _ => Worker::start(kind)?,
            };
            worker
                .input
                .write_all(&(bytes.len() as u32).to_le_bytes())
                .await?;
            worker.input.write_all(&bytes).await?;
            let mut lines = (&mut worker.output).take(16 * 1024 * 1024).lines();
            while let Some(line) = lines.next_line().await? {
                let mut frame: V = serde_json::from_str(&line)?;
                ensure!(
                    frame["v"] == 1 && frame["id"] == key,
                    "Unexpected worker frame"
                );
                let data = frame["data"].take();
                if let Some(err) = data["error"].as_str() {
                    bail!("{err}")
                }
                if data["done"] == true {
                    worker.idle = std::time::Instant::now();
                    pool.lock().unwrap().push(worker);
                    return Ok(());
                }
                send(data)?;
            }
            bail!("Worker interrupted")
        };
        tokio::time::timeout(Duration::from_secs(ttl as u64), exec).await?
    }
}
