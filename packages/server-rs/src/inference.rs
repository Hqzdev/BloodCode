use super::*;
use opencode_ai::{AssistantContentPart, ToolCallPart, ToolResultPart, ToolResultValue};
use opencode_ai::{
    Client, Message, StreamEvent, TextRequest,
    providers::{
        anthropic::Anthropic, google::Google, openai::OpenAi, openai_compatible::OpenAiCompatible,
    },
};
use storage::{clean, tokens, transaction};
mod local;
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Entry {
    pub(crate) text_only: bool,
    pub(crate) model: String,
    pub(crate) window: usize,
    configured: Option<usize>,
    #[serde(default)]
    loaded: std::sync::atomic::AtomicUsize,
    pub(crate) provider: String,
    name: String,
    pub(crate) base: Option<String>,
    key: Option<String>,
}
pub struct Catalog {
    entries: Vec<Entry>,
    probed: tokio::sync::Mutex<Option<std::time::Instant>>,
    client: std::sync::OnceLock<Client>,
}
impl Catalog {
    pub fn new(root: &Path, db: &Connection) -> Result<Self> {
        let mut entries = vec![];
        let cfg = config(config_file(root))?;
        if let Some(providers) = cfg["provider"].as_object() {
            for (provider, def) in providers {
                if def["npm"] != "@ai-sdk/openai-compatible" {
                    continue;
                }
                let base = def["options"]["baseURL"]
                    .as_str()
                    .context("Set provider options.baseURL")?;
                let url = url::Url::parse(base)?;
                ensure!(
                    url.scheme() == "https"
                        || (url.scheme() == "http"
                            && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))),
                    "Use HTTPS or localhost for model API"
                );
                let key = def["options"]["apiKey"]
                    .as_str()
                    .map(|k| {
                        if let Some(var) = k.strip_prefix("{env:").and_then(|v| v.strip_suffix('}'))
                        {
                            env::var(var).ok()
                        } else {
                            Some(k.to_owned())
                        }
                    })
                    .flatten();
                for (model, m) in def["models"]
                    .as_object()
                    .context("Missing provider models")?
                {
                    entries.push(Entry {
                        window: 0,
                        configured: None,
                        loaded: Default::default(),
                        text_only: m["capabilities"]["tools"] == false || m["tools"] == false,
                        provider: provider.clone(),
                        model: model.clone(),
                        name: m["name"].as_str().unwrap_or(model).to_owned(),
                        base: Some(base.to_owned()),
                        key: key.clone(),
                    });
                }
            }
        }
        for (p, var, default) in [
            ("openai", "OPENAI_API_KEY", "gpt-4.1-mini"),
            ("anthropic", "ANTHROPIC_API_KEY", "claude-sonnet-4-5"),
            ("google", "GOOGLE_GENERATIVE_AI_API_KEY", "gemini-2.5-flash"),
        ] {
            let key = credentials::load(db, p)?;
            if key.is_some() || env::var(var).is_ok_and(|v| !v.is_empty()) {
                let model = env::var(format!("OPENCODE_NATIVE_{}_MODEL", p.to_uppercase()))
                    .unwrap_or_else(|_| default.to_owned());
                entries.push(Entry {
                    window: 0,
                    configured: None,
                    loaded: Default::default(),
                    text_only: false,
                    provider: p.into(),
                    name: model.clone(),
                    model,
                    base: None,
                    key,
                });
            }
        }
        if entries.is_empty() {
            let model = env::var("OPENCODE_NATIVE_LOCAL_MODEL")
                .unwrap_or_else(|_| "qwen2.5-coder:7b".into());
            entries.push(Entry {
                window: 0,
                configured: None,
                loaded: Default::default(),
                text_only: false,
                provider: "local".into(),
                name: format!("Local · {model}"),
                model,
                base: Some("http://127.0.0.1:11434/v1".into()),
                key: None,
            })
        }
        for e in &mut entries {
            let opt = &cfg["provider"][&e.provider]["models"][&e.model];
            e.configured = opt["limit"]["context"]
                .as_u64()
                .or_else(|| {
                    team::local(e)
                        .is_ok()
                        .then(|| cfg["native"]["harness"]["context"].as_u64())
                        .flatten()
                })
                .map(|n| n.clamp(512, 1048576) as usize);
            let flag = opt["harness"]
                .as_bool()
                .or(cfg["native"]["harness"]["enabled"].as_bool());
            if team::local(e).is_ok()
                && flag.unwrap_or_else(|| e.model.to_lowercase().contains("qwen"))
            {
                e.window = e.configured.unwrap_or(16384);
            }
        }
        Ok(Self {
            entries,
            probed: Default::default(),
            client: Default::default(),
        })
    }
    pub fn list(&self, k: &str) -> V {
        match k{
            "agent"=>team::profiles(),
            "provider"=>{
                let mut seen=std::collections::HashSet::new();
                V::Array(self.entries.iter().filter(|e|seen.insert(&e.provider)).map(|e|json!({"id":e.provider,"name":e.provider,"activation":"enabled","package":if e.base.is_some(){"@ai-sdk/openai-compatible".to_owned()}else{format!("@ai-sdk/{}",e.provider)}})).collect())
            }
            _=>V::Array(self.entries.iter().map(|e|json!({"id":e.model,"providerID":e.provider,"modelID":e.model,"name":e.name,"capabilities":{"tools":!e.text_only,"input":["text"],"output":["text"]},"time":{"released":0},"variants":effort::LEVELS.map(|id|json!({"id":id})),"experimental":{"defaultVariant":"medium"},"cost":[],"status":"active","enabled":true,"limit":{"context":e.limit(),"output":4096}})).collect())
        }
    }
    pub(crate) fn select(&self, model: &V) -> Result<&Entry> {
        if model.is_null() {
            return Ok(&self.entries[0]);
        }
        self.entries
            .iter()
            .find(|e| e.model == model["id"] && e.provider == model["providerID"])
            .context("Unknown provider/model for native profile")
    }
}
pub fn active(a: &App) -> V {
    let mut data = json!({});
    for key in a.jobs.lock().unwrap().keys() {
        data[key] = json!({"type":"running"})
    }
    json!({"data":data})
}
pub(crate) struct Turn {
    pub(crate) task: String,
    pub(crate) skill_note: Option<String>,
    pub(crate) sid: String,
    pub(crate) d: String,
    pub(crate) mid: String,
    pub(crate) agent: String,
    pub(crate) delegated: bool,
    pub(crate) access: tools::Access,
    pub(crate) model: V,
    pub(crate) messages: Vec<Message>,
    pub(crate) started: i64,
}
// Background actions, replay and retry never inherit a live desktop grant.
pub fn enqueue(a: &Shared, rt: &tokio::runtime::Handle, sid: &str, v: &V) -> Result<V> {
    submit(a, rt, sid, v, tools::Access::Legacy)
}
pub fn submit(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    sid: &str,
    v: &V,
    access: tools::Access,
) -> Result<V> {
    for k in ["files", "agents"] {
        ensure!(
            v[k].as_array().is_none_or(Vec::is_empty),
            "Unsupported prompt attachment: {k}"
        )
    }
    let text = v["text"].as_str().context("Expected text")?;
    ensure!(!text.trim().is_empty(), "Empty prompt");
    let mut jobs = a.jobs.lock().unwrap();
    if jobs.contains_key(sid) && v["delivery"] == "queue" {
        let mut queued = v.clone();
        if let Some(body) = queued.as_object_mut() {
            body.remove("pcAccess");
        }
        return sessions::enqueue(a, sid, &queued);
    }
    ensure!(
        !jobs.contains_key(sid),
        "Busy session, interrupt before sending another prompt"
    );
    let token = a.stop.child_token();
    let (turn, item) = transaction(a, |db, events| {
        let s = storage::session(db, sid)?;
        let d = s["location"]["directory"]
            .as_str()
            .context("Missing location")?;
        let catalog = a.models.read().unwrap().clone();
        let e = catalog.select(&s["model"])?;
        let effort = effort::Effort::for_model(&s["model"]);
        let model = json!({"id":e.model,"providerID":e.provider,"variant":effort.id()});
        let agent = s["agent"].as_str().unwrap_or_else(|| team::default_agent());
        let skill_note = if harness::active(e) {
            harness::extensions::note(a, db, sid, d, &s, &v["skills"])?
        } else {
            ensure!(
                v["skills"].as_array().is_none_or(Vec::is_empty),
                "Skill attachments require the local harness"
            );
            None
        };
        let delegated = team::delegates(agent, e, text);
        team::validate(&json!(agent))?;
        ensure!(!team::child(db, sid)?, "Delegated sessions are read-only");
        if delegated {
            team::local(e)?;
        }
        let started = now();
        let user = v["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| id("msg"));
        ensure!(user.starts_with("msg_"), "Invalid message ID");
        let mid = id("msg");
        let item = json!({"id":user,"sessionID":sid,"type":"user","time":{"created":started-1},"payload":{"text":text},"delivery":v["delivery"].as_str().unwrap_or("steer")});
        storage::insert(
            db,
            sid,
            &clean(
                json!({"id":user,"type":"user","text":text,"metadata":v["metadata"],"time":{"created":started-1}}),
            ),
        )?;
        if s["title"].is_null() {
            let title = text
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(72)
                .collect::<String>();
            db.execute(
                "UPDATE session_v2 SET title=? WHERE id=?",
                params![title, sid],
            )?;
            events.add(db, sid, d, "session.renamed", json!({"title":title}))?;
        }
        db.execute(
            "UPDATE session_v2 SET time_busy=?1,time_updated=?1 WHERE id=?2",
            params![started, sid],
        )?;
        for (kind, data) in [
            (
                "session.inbox.enqueued",
                json!({"inboxID":user,"item":item}),
            ),
            ("session.execution.started", json!({})),
            ("session.inbox.delivered", json!({"inboxID":user})),
            (
                "session.step.started",
                json!({"assistantMessageID":mid,"agent":agent,"model":model,"started":started}),
            ),
            (
                "session.text.started",
                json!({"assistantMessageID":mid,"ordinal":0}),
            ),
        ] {
            events.add(db, sid, d, kind, data)?;
        }
        let rows = storage::history(db, sid)?;
        let rows = if harness::active(e) {
            harness::context::history(db, sid, rows)?
        } else {
            rows
        };
        let mut messages: Vec<Message> = rows
            .iter()
            .filter_map(|msg| match msg["type"].as_str()? {
                "user" | "synthetic" => Some(Message::user(msg["text"].as_str()?)),
                "assistant" => Some(Message::assistant_text(msg["content"][0]["text"].as_str()?)),
                _ => None,
            })
            .collect();
        let instruction = sessions::instructions(db, sid)?;
        if !instruction.is_empty() {
            messages.insert(0, Message::system(instruction))
        }
        db.execute(
            "DELETE FROM session_inbox WHERE session_id=? AND id=?",
            params![sid, user],
        )?;
        if delegated {
            team::begin(db, sid, &mid, d, agent, &model, text, v)?;
        }
        Ok((
            Turn {
                task: text.to_owned(),
                skill_note,
                sid: sid.to_owned(),
                d: d.to_owned(),
                mid,
                agent: agent.into(),
                delegated,
                access,
                model,
                messages,
                started,
            },
            item,
        ))
    })?;
    jobs.insert(sid.to_owned(), token.clone());
    drop(jobs);
    let app = a.clone();
    a.notify(
        "session.status",
        &turn.d,
        json!({"sessionID":sid,"status":{"type":"busy"}}),
    );
    rt.spawn(async move{
        let mut out=Output::default();
        let result=tokio::select!{
            _=token.cancelled()=>Err(anyhow::anyhow!("Interrupted")),
            r=tokio::time::timeout(Duration::from_secs(if turn.delegated{1800}else{300}),async {
                let catalog=app.models.read().unwrap().clone();
                if catalog.select(&turn.model).is_ok_and(|e|team::local(e).is_ok()){catalog.refresh().await;}
                if turn.delegated{team::run(&app,&turn,&mut out,&token).await}else{generate(&app,&turn,&mut out).await}
            })=>r.unwrap_or_else(|_|Err(anyhow::anyhow!("Provider timeout")))
        };
        let _=tokio::task::spawn_blocking(move||{
            let sid=&turn.sid;
            if turn.delegated { if let Err(e)=team::settle(&app,&turn,&mut out,result.as_ref().err(),token.is_cancelled()){eprintln!("Team finalization failed: {e}");} }
            let mut jobs=app.jobs.lock().unwrap();
            if let Err(e)=finish(&app,&turn,&out,result.err(),token.is_cancelled()){eprintln!("Could not save answer: {e}")}
            jobs.remove(sid);
            drop(jobs);
            app.notify("session.status",&turn.d,json!({"sessionID":sid,"status":{"type":"idle"}}));
            sessions::drain(&app,sid);
        }).await;
    });
    Ok(json!({"data":item}))
}
#[derive(Default)]
pub(crate) struct Output {
    pub(crate) text: String,
    pub(crate) first: Option<i64>,
    // Only the latest request occupies the model window. Totals remain cumulative.
    pub(crate) context: Option<(i64, i64)>,
    pub(crate) input: i64,
    pub(crate) output: i64,
    pub(crate) tools: Vec<V>,
    pub(crate) report: Option<V>,
}
async fn generate(a: &Shared, t: &Turn, out: &mut Output) -> Result<()> {
    let catalog = a.models.read().unwrap().clone();
    let e = catalog.select(&t.model)?;
    let model = resolve_model(e)?;
    let mut messages = t.messages.clone();
    let local = harness::active(e);
    let mut guide = local.then(|| harness::Guide::new(a, t));
    if local {
        harness::extensions::inject(t, &mut messages);
    }
    let plan = guide.as_ref().map_or(t.agent == "plan", |g| g.plan);
    if let Some(g) = &mut guide {
        harness::phase(a, t, "context");
        g.prepare(a, t, &mut messages, out).await?;
        if g.ledger.denied {
            g.finish(a, t, out);
            return Ok(());
        }
    }
    let mut retry = false;
    for _step in 0..10 {
        let mut calls = vec![];
        let client = catalog.client.get_or_init(Client::default_http);
        let mut request = TextRequest::messages(model.clone(), messages.clone());
        let effort = effort::Effort::for_model(&t.model);
        effort.configure(&mut request, e, harness::deep(t), 4096);
        let mut permit = None;
        let mut required_tool = None;
        if let Some(g) = &mut guide {
            harness::phase(a, t, "context");
            let mut defs = g.tools.definitions();
            let mut system = g.system.clone();
            if let Some(name) = g.focus_tool.take()
                && defs.iter().any(|d| d.name == name)
            {
                defs.retain(|d| d.name == name);
                system.push_str(&format!(" For this step call {name} with the user's exact arguments. Do not rely on memory or narrate the action."));
                if e.model.to_lowercase().contains("qwen") {
                    request = request.tool_choice(opencode_ai::ToolChoice::required());
                    required_tool = Some(name);
                }
            }
            request = request.system(system);
            for d in defs {
                request = request.tool(d)
            }
            let count = harness::context::pack(e, client, &mut request).await?;
            out.context = Some((count.input as i64, 0));
            g.ledger.counts.push(
                json!({"estimated":count.input,"tokenizer":count.exact,"trimmed":count.removed}),
            );
            messages = request.messages.clone();
            if a.pool.model.available_permits() == 0 {
                harness::phase(a, t, "queued");
            }
            permit = Some(a.pool.model.acquire().await?);
            harness::phase(a, t, "model");
        } else {
            for def in tools::definitions(plan) {
                request = request.tool(def)
            }
            if !plan {
                for def in a.mcp.definitions(&t.d) {
                    request = request.tool(def)
                }
            }
            let mut instructions = harness::replies::chat(false, plan, &t.task);
            if plan {
                instructions.push_str(" Give a concise implementation plan. Do not modify files.");
            }
            instructions.push_str(effort.guidance());
            request = request.system(instructions);
        }
        let previous = out.text.len();
        let mut stream = client.stream(request).await?;
        while let Some(event) = stream.next().await {
            match event? {
                StreamEvent::TextDelta(d) => {
                    // A forced lookup can emit a guess before it sends its tool call.
                    // Only report the subsequent response grounded in the tool result.
                    if required_tool.is_some() {
                        continue;
                    }
                    if local && previous == out.text.len() {
                        harness::phase(a, t, "reply");
                    }
                    if out.first.is_none() {
                        out.first = Some(now());
                    }
                    ensure!(
                        out.text.len() + d.text.len() <= 8 * 1024 * 1024,
                        "Response too large"
                    );
                    if local && previous > 0 && previous == out.text.len() {
                        out.text.push_str("\n\n");
                        a.notify("session.text.delta",&t.d,json!({"sessionID":t.sid,"assistantMessageID":t.mid,"ordinal":0,"delta":"\n\n"}));
                    }
                    out.text.push_str(&d.text);
                    a.notify("session.text.delta",&t.d,json!({"sessionID":t.sid,"assistantMessageID":t.mid,"ordinal":0,"delta":d.text}));
                }
                StreamEvent::ToolCall(call) => {
                    ensure!(calls.len() < 16, "Too many tool calls");
                    calls.push(ToolCallPart::new(call.id, call.name, call.input))
                }
                StreamEvent::Finish(f) => {
                    if let Some(u) = f.usage {
                        if let Some(g) = &mut guide
                            && let Some(last) = g.ledger.counts.last_mut()
                        {
                            last["actual"] = json!(u.input_tokens);
                        }
                        if team::local(e).is_ok() {
                            let input = u.input_tokens.unwrap_or_default() as i64;
                            let fallback = out.context.unwrap_or_default().0;
                            out.context = Some((
                                if input > 0 { input } else { fallback },
                                u.output_tokens.unwrap_or_default() as i64,
                            ));
                        }
                        out.input += u.input_tokens.unwrap_or_default() as i64;
                        out.output += u.output_tokens.unwrap_or_default() as i64;
                    }
                }
                _ => {}
            }
        }
        drop(permit);
        if let Some(name) = required_tool {
            ensure!(
                !calls.is_empty() && calls.iter().all(|c| c.name == name),
                "Модель не вызвала требуемый инструмент {name}. Результат не подтверждён."
            );
        }
        if calls.is_empty() {
            if let Some(g) = &guide {
                if out.text.len() == previous && !retry {
                    retry = true;
                    messages.push(Message::user("Give the final answer using the observed results. Do not repeat the action."));
                    continue;
                }
                g.finish(a, t, out);
            }
            ensure!(
                !out.text.is_empty() || !out.tools.is_empty(),
                "Empty provider response"
            );
            return Ok(());
        }
        messages.push(Message::assistant_parts(
            calls.iter().cloned().map(AssistantContentPart::ToolCall),
        ));
        for call in calls {
            let created = now();
            let app = a.clone();
            let (sid, mid, d) = (t.sid.clone(), t.mid.clone(), t.d.clone());
            let (key, name, input) = (call.id.clone(), call.name.clone(), call.input.clone());
            tokio::task::spawn_blocking(move || {
                transaction(&app, |db, events| {
                    for (kind, mut value) in [
                        ("session.tool.input.started", json!({"name":name})),
                        (
                            "session.tool.input.ended",
                            json!({"text":input.to_string()}),
                        ),
                        (
                            "session.tool.called",
                            json!({"input":input,"executed":false}),
                        ),
                    ] {
                        value["assistantMessageID"] = json!(mid);
                        value["id"] = json!(key);
                        events.add(db, &sid, &d, kind, value)?;
                    }
                    Ok(())
                })
            })
            .await??;
            let result = if let Some(g) = &mut guide {
                let result = g.execute(a, t, &call).await;
                g.ledger.after(&call, &result);
                result.map(|s| {
                    if call.name == "read" {
                        s
                    } else {
                        harness::context::excerpt(&s, 8500)
                    }
                })
            } else {
                tools::run(a, t, &call, plan, None).await
            };
            let (state, reply, kind) = match result {
                Ok(text) => (
                    json!({"status":"completed","input":call.input,"content":[{"type":"text","text":text}]}),
                    json!({"result":text}),
                    "session.tool.success",
                ),
                Err(err) => (
                    json!({"status":"error","input":call.input,"error":{"type":"ToolError","message":err.to_string()}}),
                    json!({"error":err.to_string()}),
                    "session.tool.failed",
                ),
            };
            let completed = now();
            out.tools.push(json!({"type":"tool","name":call.name,"id":call.id,"state":state,"time":{"created":created,"ran":created,"completed":completed}}));
            let data = clean(
                json!({"id":call.id,"assistantMessageID":t.mid,"content":state["content"],"error":state["error"],"executed":false}),
            );
            let app = a.clone();
            let (sid, d) = (t.sid.clone(), t.d.clone());
            tokio::task::spawn_blocking(move || {
                transaction(&app, |db, ev| ev.add(db, &sid, &d, kind, data))
            })
            .await??;
            messages.push(Message::tool(ToolResultPart::new(
                &call.id,
                &call.name,
                ToolResultValue::json(reply),
            )));
            if let Some(g) = &guide
                && (g.ledger.denied
                    || g.tools.invalid >= 2
                    || g.ledger.failures.values().any(|x| *x >= 2))
            {
                g.finish(a, t, out);
                return Ok(());
            }
        }
    }
    if let Some(g) = &guide {
        g.finish(a, t, out);
    }
    bail!("Tool step limit exceeded")
}
pub(crate) fn finish(
    a: &App,
    t: &Turn,
    out: &Output,
    err: Option<anyhow::Error>,
    cancel: bool,
) -> Result<()> {
    let end = now();
    let (input, output) = out.context.unwrap_or((out.input, out.output));
    let usage = tokens(input, output);
    let error=err.map(|e|json!({"type":if cancel{"Interrupted"}else{"ProviderError"},"message":e.to_string().chars().take(500).collect::<String>()}));
    let mut content = vec![json!({"type":"text","text":out.text})];
    content.extend(out.tools.iter().cloned());
    let msg = clean(
        json!({"id":t.mid,"type":"assistant","agent":t.agent,"model":t.model,
        "time":clean(json!({"created":t.started,"firstToken":out.first,"completed":end})),
        "content":content,"cost":0,"tokens":usage,"finish":if error.is_none(){"stop"}else{"error"},"error":error}),
    );
    transaction(a, |db, events| {
        if t.delegated {
            db.execute("DELETE FROM session_message WHERE id=? AND session_id=? AND json_extract(data,'$.provisional')=1",params![t.mid,t.sid])?;
        }
        storage::insert(db, &t.sid, &msg)?;
        if let Some(report) = &out.report {
            store::put(db, "harness", &t.sid, report)?;
        }
        db.execute("UPDATE session_v2 SET time_idle=?1,time_updated=?1,tokens_input=tokens_input+?2,tokens_output=tokens_output+?3,idle_outcome=?5 WHERE id=?4",params![end,out.input,out.output,t.sid,if cancel{"interrupted"}else if error.is_some(){"failed"}else{"succeeded"}])?;
        let mut emit = |k: &str, data: V| events.add(db, &t.sid, &t.d, k, data);
        emit(
            "session.text.ended",
            json!({"assistantMessageID":t.mid,"ordinal":0,"text":out.text}),
        )?;
        if let Some(err) = error {
            emit(
                "session.step.failed",
                json!({"assistantMessageID":t.mid,"error":err}),
            )?;
            if cancel {
                emit("session.execution.interrupted", json!({"reason":"user"}))?
            } else {
                emit("session.execution.failed", json!({"error":err}))?
            }
        } else {
            emit(
                "session.step.ended",
                json!({"assistantMessageID":t.mid,"finish":"stop","cost":0,"tokens":usage}),
            )?;
            emit("session.execution.succeeded", json!({}))?;
        }
        Ok(())
    })
}
pub(crate) fn resolve_model(e: &Entry) -> Result<opencode_ai::Model> {
    let model = match e.base.as_deref() {
        Some(base) => {
            let p = OpenAiCompatible::with_id(e.provider.clone(), base);
            let p = if let Some(k) = &e.key {
                p.api_key(k.clone())
            } else {
                p.no_auth()
            };
            p.model(e.model.clone())
        }
        None => match e.provider.as_str() {
            "openai" => {
                if let Some(key) = &e.key {
                    OpenAi::from_env()
                        .api_key(key.clone())
                        .model(e.model.clone())
                } else {
                    OpenAi::from_env().model(e.model.clone())
                }
            }
            "anthropic" => {
                if let Some(key) = &e.key {
                    Anthropic::from_env()
                        .api_key(key.clone())
                        .model(e.model.clone())
                } else {
                    Anthropic::from_env().model(e.model.clone())
                }
            }
            "google" => {
                if let Some(key) = &e.key {
                    Google::from_env()
                        .api_key(key.clone())
                        .model(e.model.clone())
                } else {
                    Google::from_env().model(e.model.clone())
                }
            }
            _ => bail!("Missing provider"),
        },
    };
    Ok(model)
}
pub async fn standalone(a: &Shared, sid: Option<String>, body: V) -> Result<V> {
    let prompt = body["prompt"].as_str().context("Missing prompt")?;
    for k in ["files", "skills"] {
        ensure!(
            body[k].as_array().is_none_or(Vec::is_empty),
            "Unsupported attachments"
        )
    }
    let catalog = a.models.read().unwrap().clone();
    let selected = if let Some(sid) = sid {
        let app = a.clone();
        tokio::task::spawn_blocking(move || storage::session(&app.db.lock().unwrap(), &sid))
            .await??["model"]
            .clone()
    } else {
        body["model"].clone()
    };
    let model = resolve_model(catalog.select(&selected)?)?;
    let client = catalog.client.get_or_init(Client::default_http);
    let req = TextRequest::prompt(model, prompt);
    let mut stream = client.stream(req).await?;
    let mut text = String::new();
    let mut usage = tokens(0, 0);
    while let Some(event) = stream.next().await {
        match event? {
            StreamEvent::TextDelta(d) => {
                ensure!(text.len() < 8 * 1024 * 1024, "Output too large");
                text.push_str(&d.text)
            }
            StreamEvent::Finish(f) => {
                if let Some(u) = f.usage {
                    usage = tokens(
                        u.input_tokens.unwrap_or_default() as i64,
                        u.output_tokens.unwrap_or_default() as i64,
                    )
                }
            }
            _ => {}
        }
    }
    Ok(json!({"data":{"text":text,"tokens":usage,"cost":0}}))
}
