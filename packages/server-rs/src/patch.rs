//! Copy-on-write UTF-8 workspace. Only the coordinator commits an approved revision.
use super::*;
use sha2::{Digest, Sha256};

fn allowed(part: &str) -> bool {
    let name = part.to_lowercase();
    !name.starts_with('.')
        && !name.ends_with([' ', '.'])
        && !name.contains([':', '~', '\0', '/', '\\'])
        && !name.is_empty()
        && !name.chars().any(char::is_control)
        && ![
            "credentials",
            "secret",
            "password",
            "private_key",
            "id_rsa",
            "id_ed25519",
            "opencode.db",
            "bloodcode.db",
            "bloodcode.json",
            "opencode.json",
            "service.json",
        ]
        .iter()
        .any(|s| name.contains(s))
        && !["pem", "key", "pfx", "p12", "kdbx", "env"].contains(&name.rsplit('.').next().unwrap())
        && !["nul", "con", "prn", "aux", "com1", "lpt1"].contains(&name.split('.').next().unwrap())
}

pub fn relative(path: &str) -> Result<String> {
    let s = path.replace('\\', "/");
    let s = s.strip_prefix("./").unwrap_or(&s);
    ensure!(
        s == "." || (s.len() <= 512 && s.split('/').all(allowed)),
        "Restricted workspace path"
    );
    Ok(s.to_owned())
}
pub(crate) fn target(d: &str, path: &str) -> Result<PathBuf> {
    let root = Path::new(d).canonicalize()?;
    let mut file = root.clone();
    if relative(path)? == "." {
        return Ok(root);
    }
    for part in path.split('/') {
        file.push(part);
        match file.symlink_metadata() {
            Ok(meta) => {
                ensure!(!meta.is_symlink(), "Links are restricted");
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        "Reparse point restricted"
                    );
                }
                ensure!(file.canonicalize()?.starts_with(&root), "Outside workspace");
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(file)
}
fn read(file: &Path) -> Result<V> {
    if !file.try_exists()? {
        return Ok(V::Null);
    }
    ensure!(
        file.is_file() && file.metadata()?.len() <= 128 * 1024,
        "Only UTF-8 files up to 128 KiB"
    );
    let text = fs::read_to_string(file)?;
    ensure!(!text.contains('\0'), "Binary file");
    Ok(json!(text))
}
pub fn revision(patch: &V) -> String {
    format!("{:x}", Sha256::digest(patch.to_string()))
}
pub fn perform(body: &V) -> Result<V> {
    let d = body["dir"].as_str().context("Missing directory")?;
    let op = body["name"].as_str().context("Missing operation")?;
    let input = &body["input"];
    if harness::workspace::is_search(op) {
        return Ok(json!(harness::workspace::search(
            &files::Index::default(),
            d,
            op,
            input,
            body.get("staged")
        )?));
    }
    let path = relative(input["path"].as_str().context("Expected path")?)?;
    let file = target(d, &path)?;
    if op == "list" {
        return Ok(json!(
            fs::read_dir(file)?
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|s| allowed(s))
                .take(500)
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    let item = &body["overlay"];
    let base = if item.is_null() {
        read(&file)?
    } else {
        item["base"].clone()
    };
    let current = if item.is_null() { &base } else { &item["next"] };
    let text = || current.as_str().context("Missing file");
    let next = match op {
        "read" if body["guided"] == true => {
            return Ok(json!(harness::workspace::snippet(text()?, input)?));
        }
        "read" => return Ok(json!(text()?)),
        "check" => {
            let value = text()?;
            let kind = input["kind"].as_str().context("Expected check kind")?;
            let pass = match kind {
                "json" => serde_json::from_str::<V>(value).is_ok(),
                "conflicts" => !value
                    .lines()
                    .any(|l| l.starts_with("<<<<<<<") || l.starts_with(">>>>>>>")),
                "contains" => value.contains(
                    input["expected"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .context("Expected substring")?,
                ),
                _ => bail!("Unsupported check"),
            };
            return Ok(json!({"kind":kind,"path":path,"passed":pass}));
        }
        "write" => input["content"]
            .as_str()
            .context("Expected content")?
            .to_owned(),
        "edit" => {
            let old = input["oldText"].as_str().context("Expected oldText")?;
            ensure!(
                !old.is_empty() && text()?.matches(old).count() == 1,
                "{}",
                harness::workspace::match_error(text()?, old)
            );
            text()?.replacen(
                old,
                input["newText"].as_str().context("Expected newText")?,
                1,
            )
        }
        _ => bail!("Restricted operation"),
    };
    ensure!(
        next.len() <= 128 * 1024 && !next.contains('\0') && file.parent().is_some_and(Path::is_dir),
        "Invalid change"
    );
    Ok(json!({"path":path,"base":base,"next":next}))
}

pub fn preview(patch: &V) -> Vec<String> {
    let mut lines = vec![];
    for item in patch.as_object().unwrap().values() {
        let name = item["path"].as_str().unwrap();
        lines.push(format!("--- {name}"));
        let before = item["base"].as_str().unwrap_or("");
        let after = item["next"].as_str().unwrap();
        let old: Vec<_> = before.split_inclusive('\n').collect();
        let new: Vec<_> = after.split_inclusive('\n').collect();
        let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let tail = old[head..]
            .iter()
            .rev()
            .zip(new[head..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        lines.push(format!(
            "@@ {} · {} @@ ",
            head + 1,
            if item["base"].is_null() {
                "new"
            } else {
                "edit"
            }
        ));
        for (sign, src) in [("-", &old), ("+", &new)] {
            for line in &src[head..src.len() - tail] {
                lines.push(format!("{sign} {}", line.escape_debug()))
            }
        }
    }
    lines
}
fn save(path: &Path, base: &V, next: &V) -> Result<()> {
    ensure!(read(path)? == *base, "Conflict: file changed before apply");
    if next.is_null() {
        fs::remove_file(path)?;
        return Ok(());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("Invalid directory")?)?;
    tmp.write_all(next.as_str().context("Missing text")?.as_bytes())?;
    tmp.as_file().sync_all()?;
    if base.is_null() {
        tmp.persist_noclobber(path)?;
    } else {
        ensure!(read(path)? == *base, "Conflict: file changed during apply");
        tmp.persist(path)?;
    }
    Ok(())
}
fn mark(db: &Connection, rid: &str, status: &str, n: usize) -> Result<()> {
    ensure!(
        db.execute(
            "UPDATE agent_patch SET status=?,written=? WHERE run=?",
            params![status, n as i64, rid]
        )? == 1,
        "Missing patch"
    );
    Ok(())
}
pub fn apply(
    db: &Connection,
    rid: &str,
    d: &str,
    patch: &V,
    token: &CancellationToken,
) -> Result<()> {
    let entries = patch
        .as_object()
        .context("Invalid patch")?
        .values()
        .map(|item| {
            let file = target(d, item["path"].as_str().context("Missing path")?)?;
            ensure!(
                read(&file)? == item["base"],
                "Conflict: file changed. Patch not applied."
            );
            Ok((file, item))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut written = 0;
    mark(db, rid, "applying", 0)?;
    for (file, item) in &entries {
        let write = || -> Result<()> {
            ensure!(!token.is_cancelled(), "Cancelled");
            ensure!(
                target(d, item["path"].as_str().unwrap())? == *file,
                "Changed target"
            );
            save(file, &item["base"], &item["next"])
        };
        if let Err(err) = write() {
            let mut clean = true;
            for (file, item) in entries[..written].iter().rev() {
                if target(d, item["path"].as_str().unwrap()).ok().as_ref() != Some(file)
                    || save(file, &item["next"], &item["base"]).is_err()
                {
                    clean = false
                }
            }
            mark(
                db,
                rid,
                if clean { "rolled_back" } else { "conflict" },
                written,
            )?;
            return Err(err);
        }
        written += 1;
        mark(db, rid, "applying", written)?;
    }
    mark(db, rid, "applied", written)
}
pub fn reconcile(db: &Connection) -> Result<()> {
    let mut st=db.prepare("SELECT p.run,r.directory,p.data FROM agent_patch p JOIN agent_run r ON p.run=r.id WHERE p.status='applying'")?;
    let mut rows = st.query([])?;
    while let Some(row) = rows.next()? {
        let patch: V = serde_json::from_str(&row.get::<_, String>(2)?)?;
        let items = patch.as_object().context("Invalid patch")?;
        let d: String = row.get(1)?;
        let mut applied = 0;
        let mut original = 0;
        for item in items.values() {
            let state =
                target(&d, item["path"].as_str().context("Missing path")?).and_then(|f| read(&f));
            if let Ok(value) = state {
                if value == item["next"] {
                    applied += 1
                } else if value == item["base"] {
                    original += 1
                }
            }
        }
        mark(
            db,
            &row.get::<_, String>(0)?,
            if applied == items.len() {
                "applied"
            } else if original == items.len() {
                "rolled_back"
            } else {
                "conflict"
            },
            applied,
        )?;
    }
    Ok(())
}
