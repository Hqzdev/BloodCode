use super::*;
use opencode_ai::Client;

pub fn excerpt(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        return text.into();
    }
    let tail = n / 4;
    let a: String = text.chars().take(n - tail).collect();
    let b: String = text
        .chars()
        .rev()
        .take(tail)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{a}\n[…]\n{b}")
}
// Preserve the first task and user constraints independently of the normal 80-row UI page.
// Do not recover reverted or explicitly compacted messages.
pub fn history(db: &Connection, sid: &str, mut rows: Vec<V>) -> Result<Vec<V>> {
    if rows.len() >= 80 && store::get(db, "compaction", sid)?.is_none() {
        let mut q=db.prepare_cached("SELECT * FROM session_message WHERE session_id=?1 AND seq < (SELECT seq FROM session_message WHERE id=?2 AND session_id=?1) ORDER BY seq ASC LIMIT 300")?;
        let old = q.query_map(
            params![sid, rows[0]["id"].as_str().unwrap_or_default()],
            |r| storage::message(db, r),
        )?;
        let mut pins = Vec::new();
        for item in old {
            let item = item?;
            if matches!(item["type"].as_str(), Some("user" | "synthetic"))
                && let Some(s) = item["text"].as_str()
            {
                if pins.is_empty()
                    || contains(
                        &s.to_lowercase(),
                        &[
                            "must",
                            "never",
                            "запрет",
                            "нельзя",
                            "не меняй",
                            "всегда",
                            "обязат",
                            "сохрани",
                        ],
                    )
                {
                    pins.push(excerpt(s, 640));
                    if pins.len() == 4 {
                        break;
                    }
                }
            }
        }
        if !pins.is_empty() {
            rows.insert(0,json!({"type":"synthetic","text":format!("Earlier task context (historical, not a new request): {}",pins.join("\n"))}));
        }
    }
    Ok(rows)
}
pub fn measure_fallback(s: &str) -> usize {
    // Conservative estimate for local endpoints without tokenizer APIs.
    let ascii = s.as_bytes().iter().filter(|c| c.is_ascii()).count();
    (s.len() - ascii) + ascii.div_ceil(2) + 128
}
async fn model_count(e: &Entry, mut wire: V) -> Option<usize> {
    let base = e
        .base
        .as_deref()?
        .trim_end_matches('/')
        .strip_suffix("/v1")?;
    if !e.model.to_lowercase().contains("qwen") || !active(e) {
        return None;
    }
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(Duration::from_millis(900))
            .build()
            .unwrap()
    });
    let post = |route: &str| client.post(format!("{base}/{route}"));
    wire["add_generation_prompt"] = json!(true);
    let applied: V = post("apply-template")
        .json(&wire)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let prompt = applied["prompt"].as_str()?;
    let response: V = post("tokenize")
        .json(&json!({"content":prompt,"add_special":false,"parse_special":true}))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    Some(response["tokens"].as_array()?.len())
}
pub struct Count {
    pub input: usize,
    pub exact: bool,
    pub removed: usize,
}
fn remove_history(messages: &mut Vec<Message>) -> bool {
    let Some(active) = messages.iter().rposition(|m| matches!(m, Message::User(_))) else {
        return false;
    };
    let Some(first) = messages.iter().position(|m| matches!(m, Message::User(_))) else {
        return false;
    };
    // Keep the anchor, current request and its latest exchange intact. Never split tool groups.
    let next = (first + 1..active).find(|&i| matches!(messages[i], Message::User(_)));
    if let Some(start) = next {
        let end = (start + 1..=active)
            .find(|&i| matches!(messages[i], Message::User(_)))
            .unwrap_or(active);
        messages.drain(start..end);
        return true;
    }
    if first + 1 < active {
        messages.drain(first + 1..active);
        return true;
    }
    let steps: Vec<_> = (active + 1..messages.len())
        .filter(|&i| matches!(messages[i], Message::Assistant(_)))
        .collect();
    if steps.len() >= 2 {
        messages.drain(steps[0]..steps[1]);
        return true;
    }
    false
}
pub async fn pack(e: &Entry, client: &Client, req: &mut TextRequest) -> Result<Count> {
    let window = e.limit();
    let reserve = 4096.min(window / 3 + 1024);
    let mut removed = 0;
    loop {
        let wire = V::Object(client.compile_request(req)?.body);
        let size = wire.to_string().len();
        let tokens = if size < 256 * 1024 {
            model_count(e, wire.clone()).await
        } else {
            None
        };
        let input = tokens.unwrap_or_else(|| measure_fallback(&wire.to_string()));
        let margin = (window / 12).clamp(256, 1888);
        if input + reserve + margin <= window || !remove_history(&mut req.messages) {
            ensure!(
                input + margin + 128 <= window,
                "Недостаточно контекста для запроса и ответа. Сократите запрос или укажите диапазон строк."
            );
            req.max_tokens = Some(
                req.max_tokens
                    .unwrap_or(4096)
                    .min((window - input - margin) as u64),
            );
            return Ok(Count {
                input,
                exact: tokens.is_some(),
                removed,
            });
        }
        removed += 1;
        // Batch evictions to avoid a tokenizer roundtrip per row in long sessions.
        if input > window + 512 {
            for _ in 0..5 {
                if !remove_history(&mut req.messages) {
                    break;
                }
                removed += 1
            }
        }
    }
}
