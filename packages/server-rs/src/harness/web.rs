//! Public web reader. Keep configured search credentials separate from page requests.
use super::*;
use std::net::IpAddr;

fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !v.is_private()
                && !v.is_loopback()
                && !v.is_link_local()
                && !v.is_documentation()
                && a != 0
                && a < 224
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 198 && (18..20).contains(&b))
                && !(a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99)))
        }
        IpAddr::V6(v) => {
            let [first, second, ..] = v.segments();
            (0x2000..0x4000).contains(&first)
                && first != 0x2002
                && !(first == 0x2001 && (second <= 0x01ff || second == 0xdb8))
        }
    }
}

async fn fetch(url: &url::Url) -> Result<(String, String)> {
    ensure!(
        url.scheme() == "https" && url.port_or_known_default() == Some(443),
        "Use public HTTPS on port 443"
    );
    let host = match url.host() {
        Some(url::Host::Domain(name)) => name,
        _ => bail!("Use a public hostname"),
    };
    ensure!(
        host.contains('.') && !host.ends_with(".local") && !host.ends_with(".localhost"),
        "Public domains only"
    );
    let addrs: Vec<_> = tokio::net::lookup_host((host, 443)).await?.collect();
    ensure!(
        !addrs.is_empty() && addrs.iter().all(|a| public(a.ip())),
        "Private or reserved address"
    );
    // Pin exactly the addresses which passed the checks above. No automatic redirects.
    let client = reqwest::Client::builder()
        .no_proxy()
        .resolve_to_addrs(host, &addrs)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .user_agent("BloodCode/0.5 (local web reader)")
        .build()?;
    let mut res = client.get(url.clone()).send().await?;
    ensure!(
        res.status().is_success(),
        "Source returned HTTP {}",
        res.status()
    );
    let mime = res
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    ensure!(
        matches!(
            mime.as_str(),
            "text/html"
                | "application/xhtml+xml"
                | "text/plain"
                | "text/markdown"
                | "application/json"
                | "application/xml"
                | "text/xml"
        ),
        "Unsupported document type {mime}"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 2 * 1024 * 1024,
            "Page exceeds 2 MiB"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok((mime, String::from_utf8_lossy(&bytes).into_owned()))
}

fn plain(html: &str) -> Result<String> {
    let doc = tl::parse(html, tl::ParserOptions::default())?;
    let mut stack = doc.children().iter().rev().copied().collect::<Vec<_>>();
    let mut result = String::new();
    while let Some(handle) = stack.pop() {
        let Some(node) = handle.get(doc.parser()) else {
            continue;
        };
        if let Some(tag) = node.as_tag() {
            let name = tag.name().as_utf8_str().to_ascii_lowercase();
            if !matches!(
                name.as_str(),
                "script" | "style" | "svg" | "noscript" | "template" | "iframe"
            ) {
                let at = stack.len();
                stack.extend(tag.children().top().iter().copied());
                stack[at..].reverse();
            }
        } else if let Some(raw) = node.as_raw() {
            let text = raw.as_utf8_str();
            for word in text.split_whitespace() {
                result.push_str(word);
                result.push(' ');
            }
            if result.len() > 40000 {
                break;
            }
        }
    }
    Ok(html_escape::decode_html_entities(&result).into_owned())
}

fn search_page(body: &str, base: &url::Url) -> Result<V> {
    let doc = tl::parse(body, tl::ParserOptions::default())?;
    let mut results = vec![];
    for handle in doc
        .query_selector(".result__a")
        .context("Search parser unavailable")?
    {
        let Some(tag) = handle.get(doc.parser()).and_then(|n| n.as_tag()) else {
            continue;
        };
        let Some(Some(href)) = tag.attributes().get("href") else {
            continue;
        };
        let Ok(dest) = base.join(&html_escape::decode_html_entities(&href.as_utf8_str())) else {
            continue;
        };
        let url = dest
            .query_pairs()
            .find(|(k, _)| k == "uddg")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_else(|| dest.to_string());
        if !url.starts_with("https://") {
            continue;
        }
        let text = tag.inner_text(doc.parser());
        results.push(json!({"title":html_escape::decode_html_entities(&text),"url":url}));
        if results.len() == 6 {
            break;
        }
    }
    ensure!(
        !results.is_empty(),
        "No usable web results. Configure native.search or supply a direct HTTPS link."
    );
    Ok(json!({"provider":"DuckDuckGo","results":results}))
}

pub(super) async fn run(a: &Shared, d: &str, op: &str, input: &V) -> Result<V> {
    let search = op == "web_search";
    let url = if search {
        let query = store::key(input, "query")?;
        ensure!(
            query.len() <= 700 && !query.trim().is_empty(),
            "Use a short public query"
        );
        if catalog::settings(a)?["native"]["search"]
            .as_object()
            .is_some_and(|s| !s.is_empty())
        {
            let (app, dir, args) = (a.clone(), d.to_owned(), input.clone());
            let mut response = tokio::task::spawn_blocking(move || {
                catalog::handle(&app, "POST", &["websearch"], &Query::new(), &dir, &args)
            })
            .await??;
            let data = &mut response["data"];
            let rows = data["results"]
                .as_array_mut()
                .context("Search provider returned no results")?;
            rows.truncate(6);
            for row in rows {
                if let Some(s) = row["content"].as_str() {
                    row["content"] = json!(context::excerpt(s, 460));
                }
            }
            return Ok(data.take());
        }
        let mut u = url::Url::parse("https://html.duckduckgo.com/html/")?;
        u.query_pairs_mut().append_pair("q", &query);
        u
    } else {
        let u = store::key(input, "url")?;
        ensure!(u.len() <= 4096, "URL too long");
        store::url(&u)?
    };
    let (mime, body) = tokio::time::timeout(Duration::from_secs(16), fetch(&url)).await??;
    if search {
        return search_page(&body, &url);
    }
    let text = if mime.contains("html") {
        plain(&body)?
    } else {
        body
    };
    ensure!(!text.trim().is_empty(), "No readable text in document");
    Ok(
        json!({"url":url.as_str(),"text":context::excerpt(&text,6000),"truncated":text.chars().count()>6000}),
    )
}
