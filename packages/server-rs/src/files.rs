use super::*;
use rayon::prelude::*;
use std::time::Instant;
#[derive(Clone)]
struct Entry {
    path: String,
    lower: String,
    folder: bool,
}
impl Entry {
    fn new(path: String, folder: bool) -> Self {
        Self {
            lower: path.to_lowercase(),
            path,
            folder,
        }
    }
    fn json(&self) -> V {
        json!({"path":self.path,"type":if self.folder{"directory"}else{"file"}})
    }
}
#[derive(Default)]
pub struct Index(Mutex<HashMap<PathBuf, (Instant, Arc<Vec<Entry>>)>>);
#[derive(Default)]
pub struct Watches(Mutex<HashMap<PathBuf, notify::RecommendedWatcher>>);
pub fn watch(a: &Shared, m: &str, d: &str, v: &V) -> Result<V> {
    use notify::{EventKind, RecursiveMode, Watcher};
    let root = Path::new(d).canonicalize()?;
    let rel = v["path"].as_str().context("Expected path")?;
    let path = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        root.join(rel)
    };
    let mut watches = a.watches.0.lock().unwrap();
    if m == "DELETE" {
        watches.remove(&path);
        return Ok(V::Null);
    }
    let path = path.canonicalize()?;
    ensure!(path.starts_with(&root), "Outside workspace");
    ensure!(watches.len() < 128, "Watch limit exceeded");
    let weak = Arc::downgrade(a);
    let directory = d.to_string();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let (Ok(e), Some(a)) = (res, weak.upgrade()) {
            let event = match e.kind {
                EventKind::Create(_) => "add",
                EventKind::Modify(_) => "change",
                EventKind::Remove(_) => "unlink",
                _ => return,
            };
            a.index.clear();
            for path in e.paths {
                a.notify(
                    "filesystem.changed",
                    &directory,
                    json!({"file":path_str(&path),"event":event}),
                );
            }
        }
    })?;
    watcher.watch(&path, RecursiveMode::NonRecursive)?;
    watches.insert(path, watcher);
    Ok(V::Null)
}
pub fn write(a: &Shared, q: &Query, data: &[u8]) -> Result<V> {
    let d = dir(q)?;
    let root = Path::new(&d).canonicalize()?;
    let rel = q.get("path").context("Expected path")?;
    let raw = Path::new(rel);
    let file = if raw.is_absolute() {
        raw.to_owned()
    } else {
        root.join(raw)
    };
    let parent = file.parent().context("Invalid file")?.canonicalize()?;
    ensure!(parent.starts_with(&root), "Outside workspace");
    let name = file
        .file_name()
        .and_then(|x| x.to_str())
        .context("Invalid name")?;
    ensure!(!name.contains(':'), "Unsupported filename");
    let target = parent.join(name);
    if let Ok(m) = target.symlink_metadata() {
        ensure!(m.is_file() && !m.is_symlink(), "Expected regular file")
    }
    let mut temp = tempfile::NamedTempFile::new_in(&parent)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    temp.persist(&target)?;
    a.index.clear();
    Ok(scoped(&d, json!({"path":path_str(&target)})))
}
impl Index {
    pub fn clear(&self) {
        self.0.lock().unwrap().clear()
    }
    fn get(&self, root: &Path) -> Result<Arc<Vec<Entry>>> {
        if let Some((created, items)) = self.0.lock().unwrap().get(root)
            && created.elapsed() < Duration::from_secs(2)
        {
            return Ok(items.clone());
        }
        let walker = ignore::WalkBuilder::new(root)
            .hidden(false)
            .follow_links(false)
            .require_git(false)
            .filter_entry(|e| !matches!(e.file_name().to_str(), Some(".git" | ".hg" | ".svn")))
            .build();
        let mut files = Vec::new();
        let mut bytes = 0;
        for entry in walker.flatten() {
            let Some(kind) = entry.file_type() else {
                continue;
            };
            if entry.depth() == 0 || kind.is_symlink() || (!kind.is_file() && !kind.is_dir()) {
                continue;
            }
            let part = entry
                .path()
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            bytes += 2 * part.len() + std::mem::size_of::<Entry>();
            ensure!(
                bytes < 32 * 1024 * 1024,
                "Search index over 32 MiB, choose a subdirectory"
            );
            files.push(Entry::new(part, kind.is_dir()))
        }
        let mut map = self.0.lock().unwrap();
        map.retain(|_, (created, _)| created.elapsed() < Duration::from_secs(2));
        if map.len() >= 4 {
            map.clear()
        }
        let items = Arc::new(files);
        map.insert(root.to_owned(), (Instant::now(), items.clone()));
        Ok(items)
    }
}
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf> {
    ensure!(
        Path::new(rel).components().all(|c| matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )) && !rel.contains(':'),
        "Expected a relative path"
    );
    let file = root.join(rel).canonicalize()?;
    ensure!(file.starts_with(root), "Outside workspace");
    Ok(file)
}
fn decode(s: &str) -> Result<String> {
    let mut out = Vec::new();
    let mut iter = s.bytes();
    while let Some(b) = iter.next() {
        if b == b'%' {
            let mut next = || {
                iter.next()
                    .and_then(|v| (v as char).to_digit(16))
                    .context("Invalid path encoding")
            };
            out.push((next()? * 16 + next()?) as u8)
        } else {
            out.push(b)
        }
    }
    Ok(String::from_utf8(out)?)
}
pub(crate) fn find(index: &Index, root: &Path, q: &Query) -> Result<V> {
    let query = q
        .get("query")
        .map(|x| x.to_lowercase().replace('\\', "/"))
        .unwrap_or_default();
    let typ = q.get("type").map(String::as_str);
    let limit = q
        .get("limit")
        .and_then(|s| s.parse().ok())
        .unwrap_or(100usize)
        .clamp(1, 1000);
    let entries = index.get(root)?;
    let score = |e: &Entry| -> Option<(usize, usize)> {
        if typ == Some("file") && e.folder || typ == Some("directory") && !e.folder {
            return None;
        }
        let name = e.lower.rsplit('/').next()?;
        let rank = if name == query {
            0
        } else if name.starts_with(&query) {
            1
        } else if name.contains(&query) {
            2
        } else if e.lower.contains(&query) {
            3
        } else {
            let mut bytes = e.lower.as_bytes();
            for byte in query.bytes() {
                let at = memchr::memchr(byte, bytes)?;
                bytes = &bytes[at + 1..]
            }
            4
        };
        Some((rank, e.path.len()))
    };
    let mut matches: Vec<_> = if entries.len() > 16000 {
        entries
            .par_iter()
            .filter_map(|e| score(e).map(|s| (s, &e.path, e)))
            .collect()
    } else {
        entries
            .iter()
            .filter_map(|e| score(e).map(|s| (s, &e.path, e)))
            .collect()
    };
    let cmp = |a: &((usize, usize), &String, &Entry), b: &((usize, usize), &String, &Entry)| {
        a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1))
    };
    if matches.len() > limit {
        matches.select_nth_unstable_by(limit, cmp);
        matches.truncate(limit)
    }
    matches.sort_unstable_by(cmp);
    Ok(V::Array(
        matches.into_iter().map(|(_, _, e)| e.json()).collect(),
    ))
}
pub fn git(root: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = std::process::Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--no-pager",
            "-c",
            "core.quotepath=false",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=NUL",
        ])
        .args(args)
        .output()?;
    ensure!(
        output.status.success(),
        "Git: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
pub fn worktree(a: &App, q: &Query) -> Result<V> {
    let pid = q.get("projectID").context("Missing projectID")?;
    let root =
        a.db.lock()
            .unwrap()
            .query_row("SELECT worktree FROM project WHERE id=?", [pid], |r| {
                r.get::<_, String>(0)
            })?;
    let path = Path::new(&root);
    if !path.join(".git").exists() {
        return Ok(json!([]));
    }
    let output = git(path, &["worktree", "list", "--porcelain", "-z"])?;
    Ok(V::Array(
        output
            .split('\0')
            .filter_map(|s| s.strip_prefix("worktree "))
            .filter(|s| *s != root)
            .map(|s| json!({"directory":s.replace('/',std::path::MAIN_SEPARATOR_STR)}))
            .collect(),
    ))
}
fn vcs(root: &Path, action: &[&str], q: &Query) -> Result<V> {
    let tracked = root.ancestors().any(|p| p.join(".git").exists());
    if !tracked {
        return Ok(match action {
            [] => json!({"branch":{}}),
            ["base"] => V::Null,
            _ => json!([]),
        });
    }
    let default = || {
        git(
            root,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )
        .ok()
        .map(|x| x.trim().trim_start_matches("origin/").to_string())
    };
    match action {
        [] => Ok(
            json!({"provider":"git","branch":storage::clean(json!({"current":git(root,&["branch","--show-current"])?.trim(),"default":default()}))}),
        ),
        ["branch"] => {
            let names = git(root, &["branch", "--format=%(refname:short)"])?;
            let filter = q.get("search").map(String::as_str).unwrap_or_default();
            Ok(json!(
                names
                    .lines()
                    .filter(|name| name.contains(filter))
                    .take(q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100))
                    .collect::<Vec<_>>()
            ))
        }
        ["base"] => Ok(default()
            .map(|v| json!({"name":v,"ref":format!("origin/{v}"),"source":"default"}))
            .unwrap_or_default()),
        ["status"] | ["diff"] => {
            let mut rows = Vec::new();
            let status = git(
                root,
                &[
                    "status",
                    "--porcelain=v1",
                    "--no-renames",
                    "-z",
                    "-uall",
                    "--",
                    ".",
                ],
            )?;
            for record in status.split('\0').filter(|s| s.len() >= 4) {
                let (xy, name) = record.split_at(3);
                let kind = if xy.contains('D') {
                    "deleted"
                } else if xy.contains('?') || xy.contains('A') {
                    "added"
                } else {
                    "modified"
                };
                let mut patch = String::new();
                if xy.contains('?') {
                    if let Ok(file) = resolve(root, name)
                        && file.metadata()?.len() <= 1024 * 1024
                        && let Ok(text) = fs::read_to_string(file)
                    {
                        patch = format!(
                            "--- /dev/null\n+++ b/{name}\n@@ -0,0 +1,{} @@\n",
                            text.lines().count()
                        );
                        for line in text.lines() {
                            patch.push('+');
                            patch += line;
                            patch.push('\n')
                        }
                    }
                } else {
                    patch = git(
                        root,
                        &[
                            "--literal-pathspecs",
                            "diff",
                            "--no-textconv",
                            "--no-ext-diff",
                            "HEAD",
                            "--",
                            name,
                        ],
                    )?;
                }
                let mut row = json!({"file":name,"status":kind,"additions":patch.lines().filter(|l|l.starts_with('+')&&!l.starts_with("+++ ")).count(),"deletions":patch.lines().filter(|l|l.starts_with('-')&&!l.starts_with("--- ")).count()});
                if action == ["diff"] {
                    row["patch"] = V::String(patch)
                }
                rows.push(row);
            }
            Ok(V::Array(rows))
        }
        _ => bail!("Unsupported VCS request"),
    }
}
pub fn handle(a: &App, m: &str, path: &[&str], q: &Query, d: &str) -> Result<Response> {
    ensure!(Path::new(d).is_absolute(), "Expected absolute directory");
    let root = Path::new(d).canonicalize()?;
    let data = match (m, path) {
        ("GET", ["fs", "list"]) => {
            let target = resolve(&root, q.get("path").map(String::as_str).unwrap_or("."))?;
            let mut entries = Vec::new();
            for f in fs::read_dir(target)?.flatten() {
                let kind = f.file_type()?;
                if kind.is_symlink() || f.file_name() == ".git" {
                    continue;
                }
                entries.push(Entry::new(
                    f.path()
                        .strip_prefix(&root)?
                        .to_string_lossy()
                        .replace('\\', "/"),
                    kind.is_dir(),
                ))
            }
            entries.sort_unstable_by(|a, b| {
                b.folder.cmp(&a.folder).then_with(|| a.lower.cmp(&b.lower))
            });
            V::Array(entries.iter().map(Entry::json).collect())
        }
        ("GET", ["fs", "find"]) => find(&a.index, &root, q)?,
        ("GET", ["fs", "read", p @ ..]) => {
            let file = resolve(&root, &decode(&p.join("/"))?)?;
            ensure!(
                file.is_file() && file.metadata()?.len() <= 32 * 1024 * 1024,
                "Expected file up to 32 MiB"
            );
            return Ok(fs::read(file)?.into_response());
        }
        ("GET", ["vcs", action @ ..]) => vcs(&root, action, q)?,
        ("POST", ["vcs", "init"]) => {
            git(&root, &["init"])?;
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        _ => bail!("Unsupported file operation"),
    };
    Ok(Json(scoped(d, data)).into_response())
}
pub fn diff(d: &str, q: &Query) -> Result<V> {
    vcs(&store::absolute(d)?, &["diff"], q)
}

pub fn release(a: &App, d: &str) -> Result<()> {
    let root = store::absolute(d)?;
    a.index.0.lock().unwrap().remove(&root);
    a.watches
        .0
        .lock()
        .unwrap()
        .retain(|path, _| !path.starts_with(&root));
    Ok(())
}
