//! Discover the runtime window on loopback. Training context can be much larger.
use super::*;
use std::sync::atomic::Ordering;
use std::time::Instant;

impl Entry {
    pub(crate) fn limit(&self) -> usize {
        match (self.loaded.load(Ordering::Relaxed), self.configured) {
            (0, None) if self.window > 0 => self.window,
            (0, cap) => cap.unwrap_or(32768),
            (n, cap) => cap.unwrap_or(n).min(n),
        }
    }
}

async fn get(client: &reqwest::Client, url: &str) -> Option<V> {
    let mut res = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut bytes = vec![];
    while let Some(chunk) = res.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 512 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

fn window(row: &V) -> Option<usize> {
    [
        &row["meta"]["n_ctx"],
        &row["loaded_context_length"],
        &row["context_length"],
    ]
    .into_iter()
    .filter_map(V::as_u64)
    .find(|n| (512..=1048576).contains(n))
    .map(|n| n as usize)
}

impl Catalog {
    pub(crate) async fn refresh(&self) {
        let mut last = self.probed.lock().await;
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        let mut groups = HashMap::<&str, Vec<&Entry>>::new();
        for e in self.entries.iter().filter(|e| team::local(e).is_ok()) {
            if let Some(base) = &e.base {
                groups
                    .entry(base.trim_end_matches('/'))
                    .or_default()
                    .push(e);
            }
        }
        if groups.is_empty() {
            return;
        }
        // Never forward credentials, prompts or project data to discovery endpoints.
        let Ok(client) = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(450))
            .build()
        else {
            return;
        };
        let probe = async {
            for (base, entries) in groups {
                let models = get(&client, &format!("{base}/models"))
                    .await
                    .unwrap_or_default();
                let rows = models["data"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let mut missing = vec![];
                for e in entries {
                    let matched = rows.iter().find(|row| row["id"] == e.model).or_else(|| {
                        if let [only] = rows
                            && only["meta"]["n_ctx"].is_number()
                        {
                            Some(only)
                        } else {
                            None
                        }
                    });
                    if let Some(n) = matched.and_then(window) {
                        e.loaded.store(n, Ordering::Relaxed);
                    } else {
                        missing.push(e);
                    }
                }
                if !missing.is_empty()
                    && let Some(root) = base.strip_suffix("/v1")
                    && let Some(ps) = get(&client, &format!("{root}/api/ps")).await
                    && let Some(running) = ps["models"].as_array()
                {
                    for e in missing {
                        let found = running.iter().find(|m| {
                            m["name"] == e.model
                                || m["model"] == e.model
                                || m["name"] == format!("{}:latest", e.model)
                        });
                        e.loaded
                            .store(found.and_then(window).unwrap_or(0), Ordering::Relaxed);
                    }
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(1), probe).await;
        *last = Some(Instant::now());
    }
}
