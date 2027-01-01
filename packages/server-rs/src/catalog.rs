use super::*;
use store::*;
pub fn folder(a: &App) -> PathBuf {
    config_file(&a.root).parent().unwrap().to_path_buf()
}
pub fn settings(a: &App) -> Result<V> {
    config(config_file(&a.root))
}
pub(crate) fn entries(a: &App, d: &str, k: &str) -> Result<Vec<V>> {
    let mut rows = std::collections::BTreeMap::new();
    if k == "command"
        && let Some(cmds) = settings(a)?["command"].as_object()
    {
        for (name, s) in cmds {
            rows.insert(
                name.clone(),
                storage::clean(
                    json!({"name":name,"description":s["description"],"template":s["template"]}),
                ),
            );
        }
    }
    let mut roots = vec![
        a.root.join("config/opencode"),
        a.root.join("config/bloodcode"),
    ];
    if env::var_os("OPENCODE_DISABLE_PROJECT_CONFIG").is_none() {
        roots.push(Path::new(d).join(".opencode"));
        roots.push(Path::new(d).join(".bloodcode"))
    }
    for root in roots {
        for path in [root.join(k), root.join(format!("{k}s"))] {
            if !path.is_dir() {
                continue;
            }
            for e in ignore::WalkBuilder::new(&path)
                .max_depth(Some(5))
                .build()
                .flatten()
            {
                let f = e.path();
                if !e.file_type().is_some_and(|t| t.is_file())
                    || f.extension().is_none_or(|x| x != "md")
                    || k == "skill" && e.file_name() != "SKILL.md"
                {
                    continue;
                }
                let text = fs::read_to_string(f)?.replace("\r\n", "\n");
                let (meta, body): (V, &str) = if let Some((head, t)) = text
                    .strip_prefix("---\n")
                    .and_then(|s| s.split_once("\n---\n"))
                {
                    (serde_yaml::from_str(head)?, t)
                } else {
                    (json!({}), &text)
                };
                let name = if k == "skill" {
                    meta["name"]
                        .as_str()
                        .or_else(|| f.parent()?.file_name()?.to_str())
                } else {
                    f.file_stem().and_then(|x| x.to_str())
                }
                .context("Invalid name")?;
                let mut item =
                    storage::clean(json!({"name":name,"description":meta["description"]}));
                if k == "skill" {
                    item["id"] = json!(name);
                    item["path"] = json!(f);
                    item["content"] = json!(body)
                } else {
                    item["template"] = json!(body)
                }
                rows.insert(name.into(), item);
            }
        }
    }
    Ok(rows.into_values().collect())
}
pub fn invoke(
    a: &Shared,
    rt: &tokio::runtime::Handle,
    sid: &str,
    d: &str,
    k: &str,
    v: &V,
) -> Result<V> {
    let name = v["id"]
        .as_str()
        .or(v["name"].as_str())
        .context("Missing name")?;
    let item = entries(a, d, k)?
        .into_iter()
        .find(|x| x["id"] == name || x["name"] == name)
        .context("Missing command or skill")?;
    let text = if k == "skill" {
        key(&item, "content")?
    } else {
        let args = v["text"].as_str().unwrap_or_default();
        let mut template = key(&item, "template")?;
        if !template.contains("$ARGUMENTS") && !template.contains("$1") {
            template.push_str("\n$ARGUMENTS")
        }
        for (i, w) in args.split_whitespace().take(9).enumerate() {
            template = template.replace(&format!("{}{}", '$', i + 1), w)
        }
        template.replace("$ARGUMENTS", args)
    };
    if k == "skill" && v["resume"] != true {
        storage::handle(
            a,
            "POST",
            &["session", sid, "synthetic"],
            &Query::new(),
            d,
            &json!({"text":text,"description":name}),
        )?;
    } else {
        inference::enqueue(a, rt, sid, &json!({"text":text,"delivery":v["delivery"]}))?;
    }
    Ok(V::Null)
}
pub fn skill_file(a: &App, d: &str, k: &str, p: &[&str]) -> Result<Response> {
    let item = entries(a, d, "skill")?
        .into_iter()
        .find(|v| v["id"] == k)
        .context("Missing skill")?;
    let root = PathBuf::from(key(&item, "path")?)
        .parent()
        .context("Expected skill folder")?
        .canonicalize()?;
    let file = files::resolve(&root, &decoded(&p.join("/"))?)?;
    ensure!(file.metadata()?.len() < 8 * 1024 * 1024, "File too large");
    Ok(raw(
        fs::read(&file)?,
        mime_guess::from_path(&file)
            .first_or_octet_stream()
            .as_ref(),
    ))
}
pub(crate) fn plugins(a: &App) -> Result<Vec<V>> {
    let mut out = vec![];
    let root = folder(a).join("plugins");
    if root.is_dir() {
        for e in fs::read_dir(root)?.flatten() {
            if !e.file_type()?.is_dir() {
                continue;
            }
            let path = e.path();
            let manifest = path.join("manifest.json");
            if !manifest.is_file() {
                continue;
            }
            let spec = config(manifest)?;
            let name = key(&spec, "id")?;
            local_name(&name)?;
            let features = storage::clean(
                json!({"gui":(!spec["gui"].is_null()).then_some(true),"rpc":spec["rpc"].is_object().then_some(true)}),
            );
            let state = if features == json!({}) {
                json!({"status":"failed","error":"Expected a GUI or RPC entry point"})
            } else {
                json!({"status":"active"})
            };
            out.push(json!({"id":name,"source":{"type":"local","path":path},"features":features,"state":state}));
        }
    }
    Ok(out)
}
pub(crate) fn plugin(a: &App, name: &str) -> Result<(PathBuf, V)> {
    let obj = plugins(a)?
        .into_iter()
        .find(|x| x["id"] == name)
        .context("Missing plugin")?;
    let path = PathBuf::from(key(&obj["source"], "path")?).canonicalize()?;
    let cfg = config(path.join("manifest.json"))?;
    Ok((path, cfg))
}
fn gui(root: &Path, v: &V) -> Result<Vec<u8>> {
    let entry = v["gui"]
        .as_str()
        .or(v["gui"]["entry"].as_str())
        .context("Missing GUI entry")?;
    Ok(fs::read(files::resolve(root, entry)?)?)
}
pub fn bundle(a: &App, name: &str) -> Result<Response> {
    let (root, spec) = plugin(a, name)?;
    Ok(raw(gui(&root, &spec)?, "application/javascript"))
}
pub fn handle(a: &Shared, m: &str, p: &[&str], q: &Query, d: &str, v: &V) -> Result<V> {
    let result = match (m, p) {
        ("GET", [k @ ("command" | "skill")]) => {
            let mut rows = entries(a, d, k)?;
            for item in &mut rows {
                item.as_object_mut().unwrap().remove("template");
            }
            V::Array(rows)
        }
        ("GET", ["plugin"]) | ("POST", ["plugin", "check"]) => V::Array(
            plugins(a)?
                .into_iter()
                .filter(|x| v["target"].as_str().is_none_or(|s| x["id"] == s))
                .collect(),
        ),
        ("GET", ["plugin", "gui"]) => {
            let (root, spec) = plugin(a, q.get("id").context("Missing id")?)?;
            let text = spec.to_string();
            let mut bytes = gui(&root, &spec)?;
            bytes.extend(text.as_bytes());
            json!({"directory":root,"manifest":text,"revision":sha(&bytes),"options":spec.get("options").cloned().unwrap_or_else(||json!({}))})
        }
        ("POST", ["plugin", "update"]) => {
            for target in v["targets"].as_array().context("Expected targets")? {
                let (path, _) = plugin(a, target.as_str().context("Expected target")?)?;
                ensure!(
                    path.join(".git").is_dir(),
                    "Expected a Git-backed local plugin"
                );
                files::git(&path, &["pull", "--ff-only"])?;
            }
            a.notify("plugin.updated", d, json!({}));
            return Ok(V::Null);
        }
        ("POST", ["rpc", pid, method]) => {
            let (_, spec) = plugin(a, pid)?;
            let r = response(
                http()?
                    .post(url(&key(&spec["rpc"], method)?)?)
                    .json(&json!({"input":v["input"],"directory":d}))
                    .send()?,
            )?;
            return Ok(if r.get("output").is_some() {
                r
            } else {
                json!({"output":r})
            });
        }
        ("GET", ["reference"]) => {
            let path = a.root.join("data/opencode/files");
            fs::create_dir_all(&path)?;
            let mut rows =
                vec![json!({"name":"files","path":path,"source":{"type":"local","path":path}})];
            if let Some(refs) = settings(a)?["reference"].as_object() {
                for (name, obj) in refs {
                    if let Some(p) = obj["path"].as_str()
                        && Path::new(p).is_dir()
                    {
                        rows.push(json!({"name":name,"path":p,"source":{"type":"local","path":p}}))
                    }
                }
            }
            V::Array(rows)
        }
        ("POST", ["location", "reload"]) | ("PATCH", ["experimental", "config"]) => {
            let db = a.db.lock().unwrap();
            if m == "PATCH" {
                let mut cfg = settings(a)?;
                merge(&mut cfg, v, &["shell", "agents", "experimental"]);
                write_config(&a.root, &cfg)?;
            }
            *a.models.write().unwrap() = Arc::new(inference::Catalog::new(&a.root, &db)?);
            a.index.clear();
            a.notify("location.reloaded", d, json!({}));
            return Ok(V::Null);
        }
        ("GET", ["experimental", "flag"]) => {
            json!({"full_codemode":false,"mcp_apps":settings(a)?["experimental"]["mcp_apps"]!=false,"sidebar_multi_select":true,"side_threads":true,"remote_gui_plugins":false})
        }
        ("GET", ["experimental", "migration", "v1"]) => {
            let n = a.db.lock().unwrap().query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='session'",
                [],
                |r| r.get::<_, i64>(0),
            )?;
            return Ok(json!({"status":if n==0{"completed"}else{"required"}}));
        }
        ("GET", ["experimental", "usage", "limits"]) => {
            if let Some(ep) = settings(a)?["native"]["usageURL"].as_str() {
                response(http()?.get(url(ep)?).send()?)?
            } else {
                V::Null
            }
        }
        ("GET", ["websearch", "provider"]) => V::Array(
            settings(a)?["native"]["search"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| json!({"id":k,"name":v["name"].as_str().unwrap_or(k)}))
                .collect(),
        ),
        ("POST", ["websearch"]) => {
            let cfg = settings(a)?;
            let providers = cfg["native"]["search"]
                .as_object()
                .context("Missing native.search")?;
            let name = v["providerID"]
                .as_str()
                .or_else(|| providers.keys().next().map(String::as_str))
                .context("Missing provider")?;
            let spec = providers.get(name).context("Missing search provider")?;
            let mut req = http()?
                .get(url(&key(spec, "url")?)?)
                .query(&[("q", key(v, "query")?), ("format", "json".into())]);
            if let Some(k) = spec["apiKeyEnv"].as_str() {
                req = req.bearer_auth(env::var(k)?)
            }
            let r = response(req.send()?)?;
            let results=r["results"].as_array().context("Missing search results")?.iter().take(50).filter_map(|x|Some(storage::clean(json!({"url":x["url"].as_str()?,"title":x["title"],"content":x["content"],"time":{}})))).collect::<Vec<_>>();
            json!({"providerID":name,"results":results})
        }
        _ => bail!("Unsupported catalog operation"),
    };
    Ok(scoped(d, result))
}
pub fn worktree(a: &Shared, m: &str, p: &[&str], v: &V) -> Result<V> {
    let pid = key(v, "projectID")?;
    let project: String =
        a.db.lock()
            .unwrap()
            .query_row("SELECT worktree FROM project WHERE id=?", [&pid], |r| {
                r.get(0)
            })?;
    let root = Path::new(&project);
    ensure!(root.join(".git").exists(), "Missing repository");
    if m == "POST" && p == ["refresh"] {
        let q = Query::from([("projectID".into(), pid.clone())]);
        let rows = files::worktree(a, &q)?;
        let paths = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["directory"].clone())
            .collect::<Vec<_>>();
        a.db.lock().unwrap().execute(
            "UPDATE project SET sandboxes=? WHERE id=?",
            params![json!(paths).to_string(), pid],
        )?;
    } else if m == "POST" {
        let name = v["name"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| id("work"));
        local_name(&name)?;
        let dest = v["directory"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| a.root.join("data/worktrees").join(&name));
        ensure!(
            dest.is_absolute() && !dest.exists(),
            "Expected a new absolute path"
        );
        let dir = path_str(&dest);
        let branch = v["branch"].as_str().unwrap_or(&name);
        ensure!(!branch.starts_with('-'), "Invalid branch");
        files::git(root, &["check-ref-format", "--branch", branch])?;
        let rev = files::git(
            Path::new(v["from"].as_str().unwrap_or(&project)),
            &["rev-parse", "--verify", "HEAD"],
        )?;
        files::git(
            root,
            &["worktree", "add", "-b", branch, "--", &dir, rev.trim()],
        )?;
        return Ok(json!({"directory":dir}));
    } else if m == "DELETE" {
        let dir = key(v, "directory")?;
        ensure!(
            Path::new(&dir).is_absolute()
                && Path::new(&dir).canonicalize()? != root.canonicalize()?,
            "Expected a linked worktree"
        );
        if v["force"] == true {
            files::git(root, &["worktree", "remove", "--force", "--", &dir])?;
        } else {
            files::git(root, &["worktree", "remove", "--", &dir])?;
        }
    } else {
        bail!("Unsupported worktree method")
    }
    Ok(V::Null)
}
