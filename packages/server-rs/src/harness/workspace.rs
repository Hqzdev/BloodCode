use super::*;
use rayon::prelude::*;
pub fn is_search(name: &str) -> bool {
    matches!(name, "find_file" | "find_symbol" | "search_code")
}
// Keep explicit identifiers together with their exact line even if the first page
// ends earlier. Never expand a caller's explicit line range or read another file.
pub fn identifiers(task: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for token in task.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if !(3..=100).contains(&token.len())
            || !token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        {
            continue;
        }
        if token.contains(|c: char| c == '_' || c.is_ascii_digit() || c.is_ascii_uppercase())
            || task.contains(&format!("\x60{token}\x60"))
        {
            if !terms.iter().any(|t| t == token) {
                terms.push(token.to_owned());
            }
        }
        if terms.len() == 8 {
            break;
        }
    }
    terms
}
fn exact_hits(text: &str, focus: &V) -> Vec<V> {
    let mut hits = vec![];
    let Some(terms) = focus.as_array() else {
        return hits;
    };
    if terms.is_empty() {
        return hits;
    }
    for (index, line) in text.lines().enumerate() {
        for word in line.split(|c: char| !c.is_alphanumeric() && c != '_') {
            if !word.is_empty() && terms.iter().any(|s| s == word) {
                let at = word.as_ptr() as usize - line.as_ptr() as usize;
                let start = line[..at].chars().count().saturating_sub(90);
                hits.push(json!({"identifier":word,"line":index+1,"code":line.chars().skip(start).take(320).collect::<String>()}));
                if hits.len() == 6 {
                    return hits;
                }
                break;
            }
        }
    }
    hits
}
pub fn snippet(text: &str, input: &V) -> Result<String> {
    let start = input["start"].as_u64().unwrap_or(1);
    ensure!((1..=1_000_000).contains(&start), "Invalid first line");
    let count = input["count"].as_u64().unwrap_or(80).clamp(1, 80) as usize;
    let mut lines = text
        .split_inclusive('\n')
        .skip(start as usize - 1)
        .peekable();
    let mut out = String::new();
    let mut n = 0;
    while let Some(line) = lines.peek() {
        if n >= count || out.len() + line.len() > 7000 {
            break;
        }
        out.push_str(lines.next().unwrap());
        n += 1;
    }
    if n == 0 && lines.peek().is_some() {
        bail!("Line exceeds 7000 bytes. Locate a fragment with search_code.")
    }
    let next = lines.peek().map(|_| start + n as u64);
    let mut page = json!({"first_line":start,"text":out,"next_line":next});
    if next.is_some() && input.get("start").is_none() && input.get("count").is_none() {
        let matches = exact_hits(text, &input["_focus"]);
        if !matches.is_empty() {
            // Include a short opening preview. The continuation cursor stays accurate.
            let preview = out.split_inclusive('\n').take(8).collect::<String>();
            page["next_line"] = json!(start + preview.lines().count() as u64);
            page["text"] = json!(preview);
            page["exact_matches_for_requested_identifiers"] = json!(matches);
        }
    }
    Ok(page.to_string())
}
pub fn match_error(src: &str, old: &str) -> String {
    if old.is_empty() {
        return "oldText must not be empty".into();
    }
    let hits:Vec<_>=src.match_indices(old).take(6).map(|(offset,_)|{
        let line=src[..offset].bytes().filter(|&b|b==b'\n').count()+1;
        json!({"line":line,"context":src.lines().nth(line-1).unwrap_or("").chars().take(170).collect::<String>()})
    }).collect();
    format!(
        "Expected exactly one match. Read current text and use a longer unique fragment. Matches: {}",
        json!(hits)
    )
}
pub fn search(
    index: &files::Index,
    dir: &str,
    op: &str,
    input: &V,
    overlay: Option<&V>,
) -> Result<String> {
    let rel = patch::relative(input["path"].as_str().unwrap_or("."))?;
    let root = patch::target(dir, &rel)?;
    let query = input["query"].as_str().context("Expected query")?.trim();
    ensure!(
        !query.is_empty() && query.len() < 500,
        "Expected a short literal query"
    );
    let mut list = if root.is_file() {
        vec![rel.clone()]
    } else {
        let mut q = Query::new();
        q.insert("type".into(), "file".into());
        q.insert(
            "limit".into(),
            if op == "find_file" { "40" } else { "1000" }.into(),
        );
        if op == "find_file" {
            q.insert("query".into(), query.into());
        }
        let rows = files::find(index, &root, &q)?;
        rows.as_array()
            .context("Missing search index")?
            .iter()
            .filter_map(|row| {
                let name = row["path"].as_str()?;
                let file = if rel == "." {
                    name.to_owned()
                } else {
                    format!("{rel}/{name}")
                };
                patch::relative(&file).ok()
            })
            .collect()
    };
    if let Some(changes) = overlay.and_then(V::as_object) {
        for item in changes.values() {
            if let Some(path) = item["path"].as_str()
                && (rel == "." || path == rel || path.starts_with(&format!("{rel}/")))
                && !list.iter().any(|p| p == path)
                && (op != "find_file" || path.to_lowercase().contains(&query.to_lowercase()))
            {
                list.push(path.into())
            }
        }
    }
    if op == "find_file" {
        return Ok(json!({"files":list.into_iter().take(24).collect::<Vec<_>>()}).to_string());
    }
    // Respect project permissions and reject symlinks before any content read.
    let mut total = 0;
    let mut limited = list.len() >= 1000;
    let mut batches = vec![];
    for path in &list {
        if path
            .split('/')
            .any(|s| matches!(s, "node_modules" | "target" | "dist" | "vendor"))
        {
            continue;
        }
        let Ok(file) = patch::target(dir, path) else {
            continue;
        };
        let next = overlay.and_then(|m| m[&path.to_lowercase()]["next"].as_str());
        let size = next
            .map(|s| s.len())
            .or_else(|| file.metadata().ok().map(|m| m.len() as usize))
            .unwrap_or(0);
        if size == 0 || size > 512 * 1024 {
            continue;
        }
        total += size;
        if total > 12 * 1024 * 1024 {
            limited = true;
            break;
        }
        batches.push((path, file, next));
    }
    let mut hits: Vec<_> = batches
        .par_iter()
        .flat_map_iter(|(path, file, next)| {
            let mut rows = vec![];
            let text = next
                .map(|s| s.to_owned())
                .or_else(|| fs::read_to_string(file).ok())
                .unwrap_or_default();
            if text.contains('\0') {
                return rows;
            }
            for (idx, line) in text.lines().enumerate() {
                let Some(at) = line.find(query) else { continue };
                if op == "find_symbol" {
                    let word = |c: char| c.is_alphanumeric() || c == '_';
                    if line[..at].chars().next_back().is_some_and(word)
                        || line[at + query.len()..].chars().next().is_some_and(word)
                    {
                        continue;
                    }
                }
                let test = path.to_lowercase().contains("test") || path.contains(".spec.");
                let declaration = contains(
                    &line[..at],
                    &[
                        "fn ",
                        "function ",
                        "class ",
                        "let ",
                        "struct ",
                        "def ",
                        "const ",
                        "enum ",
                        "type ",
                        "interface ",
                        "impl ",
                    ],
                );
                let kind = if test {
                    "test"
                } else if declaration {
                    "definition"
                } else {
                    "use"
                };
                let offset = line[..at].chars().count().saturating_sub(80);
                rows.push((
                    kind,
                    *path,
                    idx + 1,
                    line.chars().skip(offset).take(260).collect::<String>(),
                ));
                if rows.len() == 8 {
                    break;
                }
            }
            rows
        })
        .collect();
    hits.sort();
    let mut shown = vec![];
    for group in ["definition", "use", "test"] {
        for (_, path, n, code) in hits.iter().filter(|h| h.0 == group).take(5) {
            shown.push(json!({"kind":group,"path":path,"line":n,"code":code}))
        }
    }
    Ok(json!({"hits":shown,"partial":limited||hits.len()>shown.len(),"hint":"Narrow path for more results. Use read(start) for full lines."}).to_string())
}

// Only prefetch explicit, safe project paths. The caller still asks normal read permissions.
pub fn mentioned(dir: &str, task: &str) -> Vec<String> {
    named_files(dir, task, false, 5)
}
pub fn named_files(dir: &str, task: &str, allow_new: bool, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    for part in task.split(|c: char| {
        c.is_whitespace() || c.is_ascii_punctuation() && !matches!(c, '/' | '\\' | '.' | '_' | '-')
    }) {
        let word = part.trim_end_matches('.');
        if !word.contains('.') || word.as_bytes().first().is_none_or(|c| *c == b'/') {
            continue;
        }
        if let Ok(name) = patch::relative(word)
            && !out.contains(&name)
            && let Ok(p) = patch::target(dir, &name)
            && (p.is_file()
                || (allow_new
                    && !p.exists()
                    && p.parent().is_some_and(Path::is_dir)
                    && p.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                        !s.is_empty()
                            && s.len() <= 12
                            && s.starts_with(|c: char| c.is_ascii_alphabetic())
                    })))
        {
            out.push(name);
            if out.len() == max {
                break;
            }
        }
    }
    out
}
