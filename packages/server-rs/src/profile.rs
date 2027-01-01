//! Per-profile recovery for portable BloodCode. The live databases stay in place so
//! existing project paths, OS credentials and older installations remain usable.
use super::*;
use rusqlite::{
    OpenFlags,
    backup::{Backup, StepResult},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io,
    path::Component,
    time::Instant,
};

const DB: &str = "data/opencode/opencode.db";
const UI: &str = "rune/data/rune-opencode/opencode.sqlite";
const PENDING: &str = "state/opencode/restore-pending";
const SNAPSHOTS: usize = 3;
const PROFILES: [&str; 4] = [
    "BloodCode",
    "BloodCode-Qwen",
    "BloodCode-Team-Qwen",
    "BloodCode-Agents",
];
// No server password/registration, machine locks, CLI, temporary files, caches or logs.
const CONTENT: [&str; 5] = [
    "config",
    "data/opencode/files",
    "data/worktrees",
    "rune/config",
    "rune/Documents",
];

#[derive(Debug)]
struct Archive {
    root: PathBuf,
    dir: PathBuf,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: u8,
    profile: String,
    created: i64,
    chats: i64,
    messages: i64,
    projects: i64,
    files: BTreeMap<PathBuf, String>,
}

fn hash(path: &Path) -> Result<String> {
    let mut sha = Sha256::new();
    io::copy(&mut File::open(path)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 == 0
    }
    #[cfg(unix)]
    {
        !meta.is_symlink() && (meta.is_file() || meta.is_dir())
    }
}

fn check_relative(root: &Path, rel: &Path) -> Result<()> {
    let mut path = root.to_owned();
    for part in rel.components() {
        let Component::Normal(name) = part else {
            bail!("Invalid profile path")
        };
        ensure!(
            !name.to_string_lossy().contains(':'),
            "Invalid profile filename"
        );
        path.push(name);
        match fs::symlink_metadata(&path) {
            Ok(m) => ensure!(
                regular(&m),
                "Refusing to follow a link in {}",
                path.display()
            ),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn add_files(root: &Path, rel: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    let path = root.join(rel);
    if !path.try_exists()? {
        return Ok(());
    }
    let meta = path.symlink_metadata()?;
    if !regular(&meta) {
        return Ok(());
    }
    if meta.is_dir() {
        for entry in path.read_dir()? {
            add_files(root, &rel.join(entry?.file_name()), paths)?;
        }
    } else if meta.is_file() {
        paths.push(rel.to_owned());
    }
    Ok(())
}

fn content(root: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = vec![];
    for dir in CONTENT {
        check_relative(root, Path::new(dir))?;
        add_files(root, Path::new(dir), &mut paths)?;
    }
    paths.sort();
    Ok(paths)
}

fn paths_for_db(db: &Path) -> [PathBuf; 2] {
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    [db.to_owned(), wal.into()]
}

fn readonly(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_millis(150))?;
    Ok(db)
}

fn validate(db: &Connection, ui: bool) -> Result<()> {
    let check: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    ensure!(check == "ok", "Database failed integrity check");
    if ui {
        db.prepare("SELECT 1 FROM state LIMIT 1")?;
    } else {
        ensure!(
            db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? == 1330532947,
            "Not a BloodCode chat database"
        );
        db.prepare("SELECT 1 FROM session_v2 LIMIT 1")?;
    }
    Ok(())
}

fn online_copy(src: &Path, dest: &Path) -> Result<()> {
    let source = readonly(src)?;
    let mut target = Connection::open(dest)?;
    let backup = Backup::new(&source, &mut target)?;
    let start = Instant::now();
    loop {
        match backup.step(512)? {
            StepResult::Done => return Ok(()),
            StepResult::More => std::thread::yield_now(),
            StepResult::Busy | StepResult::Locked => bail!("Database busy"),
            _ => bail!("SQLite backup failed"),
        }
        ensure!(
            start.elapsed() < Duration::from_secs(45),
            "Database keeps changing"
        );
    }
}

// Rune can hold an exclusive SQLite lock for the entire window lifetime. In that
// case accept only a stable DB + WAL pair, replay the WAL in an isolated folder,
// then take a normal SQLite backup. Never checkpoint the live client database.
fn rune_copy(src: &Path, dest: &Path) -> Result<()> {
    let tmp = tempfile::tempdir_in(dest.parent().unwrap())?;
    let image = tmp.path().join("rune.sqlite");
    let pair = paths_for_db(src);
    let copies = paths_for_db(&image);
    let digest = |p: &Path| -> Result<_> {
        Ok(if p.try_exists()? {
            Some(hash(p)?)
        } else {
            None
        })
    };
    let before = [digest(&pair[0])?, digest(&pair[1])?];
    ensure!(
        before[0].is_some() && !src.with_file_name("opencode.sqlite-journal").try_exists()?,
        "Rune is writing a transaction"
    );
    for i in 0..2 {
        if before[i].is_some() {
            fs::copy(&pair[i], &copies[i])?;
        }
    }
    for i in 0..2 {
        ensure!(
            digest(&pair[i])? == before[i] && digest(&copies[i])? == before[i],
            "Rune changed during backup"
        );
    }
    let replay = Connection::open(&image)?;
    replay.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    validate(&replay, true)?;
    drop(replay);
    online_copy(&image, dest)
}

fn copy_db(src: &Path, dest: &Path, ui: bool) -> Result<()> {
    if let Err(err) = online_copy(src, dest) {
        if !ui {
            return Err(err);
        }
        if dest.try_exists()? {
            fs::remove_file(dest)?;
        }
        rune_copy(src, dest)?;
    }
    let db = Connection::open(dest)?;
    db.execute_batch("PRAGMA journal_mode=DELETE;")?;
    validate(&db, ui)?;
    drop(db);
    OpenOptions::new().write(true).open(dest)?.sync_all()?;
    Ok(())
}

fn store(file: &Path, data: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(file.parent().unwrap())?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(file)?;
    Ok(())
}

impl Archive {
    fn for_profile(root: &Path) -> Result<Option<Self>> {
        let local = platform::support()?;
        let id = PROFILES.iter().find(|name| {
            #[cfg(windows)]
            return local
                .join(name)
                .as_os_str()
                .eq_ignore_ascii_case(root.as_os_str());
            #[cfg(unix)]
            {
                local.join(name) == root
            }
        });
        let override_dir = env::var_os("BLOODCODE_BACKUP_DIR").map(PathBuf::from);
        // Arbitrary --fixture, development and test profiles must never enter a user's archive.
        if id.is_none() && override_dir.is_none() {
            return Ok(None);
        }
        let name = id.map(|s| s.to_string()).unwrap_or_else(|| {
            let path = root.to_string_lossy();
            #[cfg(windows)]
            let path = path.to_lowercase();
            let key = Sha256::digest(path.as_bytes());
            format!("custom-{key:x}")
        });
        let dir = override_dir
            .unwrap_or_else(|| local.join("BloodCode Backups"))
            .join(&name);
        ensure!(
            dir.is_absolute() && !dir.starts_with(root) && !root.starts_with(&dir),
            "Use a separate backup directory"
        );
        Ok(Some(Self {
            root: root.into(),
            dir,
            name,
        }))
    }
    fn lock(&self) -> Result<File> {
        platform::private_dir(&self.dir)?;
        let home = self.dir.canonicalize()?;
        if self.root.try_exists()? {
            let source = self.root.canonicalize()?;
            ensure!(
                !home.starts_with(&source) && !source.starts_with(&home),
                "Overlapping profile and backup directories"
            );
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join(".lock"))?;
        fs2::FileExt::lock_exclusive(&lock)?;
        Ok(lock)
    }
    fn list(&self) -> Result<Vec<PathBuf>> {
        let mut dirs = Vec::new();
        for entry in self.dir.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if let Some((time, id)) = s.strip_prefix("snapshot-").and_then(|s| s.split_once('-'))
                && time.parse::<u64>().is_ok()
                && Uuid::parse_str(id).is_ok()
                && entry.file_type()?.is_dir()
                && regular(&entry.path().symlink_metadata()?)
            {
                dirs.push(entry.path());
            }
        }
        dirs.sort_unstable_by(|a, b| b.cmp(a));
        Ok(dirs)
    }
    fn read(&self, dir: &Path) -> Result<Manifest> {
        let m: Manifest = serde_json::from_reader(File::open(dir.join("manifest.json"))?)?;
        ensure!(
            m.format == 1 && m.profile == self.name && m.files.contains_key(Path::new(DB)),
            "Invalid snapshot"
        );
        Ok(m)
    }
    fn verify(&self, dir: &Path) -> Result<Manifest> {
        let m = self.read(dir)?;
        for (rel, sha) in &m.files {
            ensure!(
                rel == Path::new(DB)
                    || rel == Path::new(UI)
                    || CONTENT.iter().any(|d| rel.starts_with(d)),
                "Unknown profile file"
            );
            check_relative(dir, rel)?;
            let path = dir.join(rel);
            ensure!(hash(&path)? == *sha, "Damaged file {}", rel.display());
            if rel == Path::new(DB) || rel == Path::new(UI) {
                validate(&readonly(&path)?, rel == Path::new(UI))?;
            }
        }
        Ok(m)
    }

    // A user may keep extra files next to a snapshot. Never recursively remove
    // that directory or discard modified files when rotating generations.
    fn expire(&self, dir: &Path) -> Result<()> {
        let m = self.verify(dir)?;
        fs::remove_file(dir.join("manifest.json"))?;
        for rel in m.files.keys() {
            let path = dir.join(rel);
            fs::remove_file(&path)?;
            for parent in path.ancestors().skip(1).take_while(|p| *p != dir) {
                if fs::remove_dir(parent).is_err() {
                    break;
                }
            }
        }
        let _ = fs::remove_dir(dir);
        Ok(())
    }

    fn capture(&self) -> Result<PathBuf> {
        let _guard = self.lock()?;
        ensure!(
            !self.root.join(PENDING).try_exists()?,
            "Finish restoring the profile before saving"
        );
        let previous = self.list()?;
        let tmp = tempfile::Builder::new()
            .prefix(".writing-")
            .tempdir_in(&self.dir)?;
        let draft = tmp.path();
        let mut files = BTreeMap::new();
        let exists_ui = self.root.join(UI).try_exists()?;
        if !exists_ui && previous.iter().any(|p| p.join(UI).is_file()) {
            bail!("Desktop database is missing, keeping earlier snapshots");
        }
        for name in [DB, UI] {
            if name == UI && !exists_ui {
                continue;
            }
            let src = self.root.join(name);
            let dest = draft.join(name);
            check_relative(&self.root, Path::new(name))?;
            fs::create_dir_all(dest.parent().unwrap())?;
            copy_db(&src, &dest, name == UI).with_context(|| format!("Saving {name}"))?;
            files.insert(PathBuf::from(name), hash(&dest)?);
        }
        let db = readonly(&draft.join(DB))?;
        let (chats,messages,projects)=db.query_row(
            "SELECT (SELECT count(*) FROM session_v2), (SELECT count(*) FROM session_message), (SELECT count(*) FROM project)",
            [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        drop(db);
        for rel in content(&self.root)? {
            let src = self.root.join(&rel);
            let dest = draft.join(&rel);
            fs::create_dir_all(dest.parent().unwrap())?;
            let before = src.metadata()?;
            let mut source = File::open(&src)?;
            let mut target = File::create_new(&dest)?;
            let size = io::copy(&mut source, &mut target)?;
            target.sync_all()?;
            ensure!(
                size == before.len() && before.modified()? == src.metadata()?.modified()?,
                "File changed during backup"
            );
            files.insert(rel, hash(&dest)?);
        }
        if let Some(p) = previous.first()
            && let Ok(old) = self.read(p)
            && old.files == files
            && self.verify(p).is_ok()
        {
            return Ok(p.clone());
        }
        let m = Manifest {
            format: 1,
            profile: self.name.clone(),
            created: now(),
            chats,
            messages,
            projects,
            files,
        };
        store(
            &draft.join("manifest.json"),
            &serde_json::to_vec_pretty(&m)?,
        )?;
        let dest = self
            .dir
            .join(format!("snapshot-{}-{}", m.created, Uuid::new_v4()));
        fs::rename(draft, &dest)?;
        let _ = tmp.keep();
        // Only remove older generations we recognize, after the complete one is published.
        let mut good = 1;
        for p in previous {
            if good < SNAPSHOTS {
                if self.verify(&p).is_ok() {
                    good += 1;
                }
            } else if p.join("manifest.json").is_file() {
                let _ = self.expire(&p);
            }
        }
        Ok(dest)
    }

    fn restore(&self) -> Result<usize> {
        let marker = self.root.join(PENDING);
        let needed = || -> Result<bool> {
            Ok(marker.try_exists()?
                || !self.root.join(DB).try_exists()?
                || !self.root.join(UI).try_exists()?)
        };
        if !needed()? {
            return Ok(0);
        }
        if !self.dir.try_exists()? {
            ensure!(
                !marker.try_exists()?,
                "The backup for an unfinished recovery is missing"
            );
            return Ok(0);
        }
        let _guard = self.lock()?;
        if !needed()? {
            return Ok(0);
        }
        let dirs = self.list()?;
        if dirs.is_empty() && !marker.try_exists()? {
            return Ok(0);
        }
        let pending = if marker.try_exists()? {
            Some(fs::read_to_string(&marker)?)
        } else {
            None
        };
        let (snap, m) = dirs
            .into_iter()
            .filter(|d| {
                pending
                    .as_ref()
                    .is_none_or(|name| d.file_name() == Some(name.as_ref()))
            })
            .find_map(|d| self.verify(&d).ok().map(|m| (d, m)))
            .with_context(|| format!("Нет целой копии профиля в {}", self.dir.display()))?;
        let missing_db = !self.root.join(DB).try_exists()?;
        let missing_ui = !self.root.join(UI).try_exists()?;
        let mut to_copy = Vec::new();
        for (rel, sha) in &m.files {
            if pending.is_none() && !missing_db && !(missing_ui && rel == Path::new(UI)) {
                continue;
            }
            check_relative(&self.root, rel)?;
            let target = self.root.join(rel);
            if target.try_exists()? {
                continue;
            }
            if rel == Path::new(DB) || rel == Path::new(UI) {
                for ext in ["-wal", "-shm", "-journal"] {
                    let mut path = target.as_os_str().to_owned();
                    path.push(ext);
                    ensure!(
                        !Path::new(&path).try_exists()?,
                        "Orphaned database sidecar at {}. Recovery stopped.",
                        target.display()
                    );
                }
            }
            to_copy.push((rel, sha));
        }
        if to_copy.is_empty() && pending.is_none() {
            return Ok(0);
        }
        fs::create_dir_all(marker.parent().unwrap())?;
        store(
            &marker,
            snap.file_name().unwrap().to_string_lossy().as_bytes(),
        )?;
        for (rel, sha) in &to_copy {
            let target = self.root.join(rel);
            let parent = target.parent().unwrap();
            fs::create_dir_all(parent)?;
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            io::copy(&mut File::open(snap.join(rel))?, tmp.as_file_mut())?;
            tmp.as_file().sync_all()?;
            ensure!(hash(tmp.path())? == **sha, "Copy failed integrity check");
            tmp.persist_noclobber(&target)?;
        }
        fs::remove_file(marker)?;
        Ok(to_copy.len())
    }

    fn stamp(&self, changes: u64) -> Result<[u8; 32]> {
        let mut h = Sha256::new();
        h.update(changes.to_le_bytes());
        let mut files = content(&self.root)?;
        for n in [DB, UI] {
            files.extend(paths_for_db(Path::new(n)));
        }
        for rel in files {
            let p = self.root.join(&rel);
            if !p.try_exists()? {
                continue;
            }
            let m = p.metadata()?;
            h.update(rel.as_os_str().as_encoded_bytes());
            h.update(m.len().to_le_bytes());
            h.update(
                m.modified()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
                    .to_le_bytes(),
            );
        }
        Ok(h.finalize().into())
    }
}

pub fn restore(root: &Path) -> Result<usize> {
    if let Some(archive) = Archive::for_profile(root)? {
        archive.restore()
    } else {
        Ok(0)
    }
}

// No I/O on Rune's UI thread or on the async server executor. One background
// worker coalesces changes, taking a final snapshot on graceful server shutdown.
pub fn watch(app: &Shared) -> Result<Option<std::thread::JoinHandle<()>>> {
    let Some(archive) = Archive::for_profile(&app.root)? else {
        return Ok(None);
    };
    let owner = Arc::downgrade(app);
    let stop = app.stop.clone();
    Ok(Some(
        std::thread::Builder::new()
            .name("profile-backup".into())
            .spawn(move || {
                let mut last = None;
                let mut previous = Instant::now();
                loop {
                    for _ in 0..if last.is_none() { 3 } else { 15 } {
                        if stop.is_cancelled() {
                            break;
                        }
                        std::thread::park_timeout(Duration::from_secs(1));
                    }
                    let closing = stop.is_cancelled();
                    let Some(app) = owner.upgrade() else {
                        break;
                    };
                    let changes = app.db.lock().unwrap().total_changes();
                    drop(app);
                    let attempt = (|| -> Result<()> {
                        let stamp = archive.stamp(changes)?;
                        if last.as_ref() != Some(&stamp)
                            || closing
                            || previous.elapsed() >= Duration::from_secs(300)
                        {
                            archive.capture()?;
                            previous = Instant::now();
                            last = Some(stamp);
                        }
                        Ok(())
                    })();
                    let error = archive.dir.join("last-error.txt");
                    match attempt {
                        Ok(()) => {
                            let _ = fs::remove_file(error);
                        }
                        Err(e) => {
                            eprintln!("BloodCode backup: {e:#}");
                            let _ = store(&error, format!("{e:#}").as_bytes());
                            // Back off even if the first snapshot could not be published.
                            if last.is_none() {
                                last = Some([0; 32]);
                            }
                        }
                    }
                    if closing {
                        break;
                    }
                }
            })?,
    ))
}

pub fn run(op: &str) -> Result<()> {
    let root = profile_root()?;
    if op == "restore" {
        println!("Restored {} files", restore(&root)?);
        return Ok(());
    }
    let a =
        Archive::for_profile(&root)?.context("Set BLOODCODE_BACKUP_DIR for a custom profile")?;
    match op {
        "save" => {
            let path = a.capture()?;
            let info = a.verify(&path)?;
            println!(
                "{} chats, {} messages, {} projects\n{}",
                info.chats,
                info.messages,
                info.projects,
                path.display()
            );
        }
        "verify" => {
            let _guard = a.lock()?;
            let dirs = a.list()?;
            ensure!(!dirs.is_empty(), "No backups found");
            for dir in dirs {
                let m = a.verify(&dir)?;
                println!(
                    "OK {} ({} chats, {} messages, {} projects)",
                    dir.display(),
                    m.chats,
                    m.messages,
                    m.projects
                );
            }
        }
        "path" => println!("{}", a.dir.display()),
        _ => bail!("Expected save, verify, restore or path"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Result<(tempfile::TempDir, Archive)> {
        let dir = tempfile::tempdir()?;
        let a = Archive {
            root: dir.path().join("live"),
            dir: dir.path().join("history"),
            name: "Test".into(),
        };
        for name in [DB, UI, "config/bloodcode/bloodcode.json"] {
            fs::create_dir_all(a.root.join(name).parent().unwrap())?;
        }
        storage::open(&a.root.join(DB))?;
        Connection::open(a.root.join(UI))?.execute_batch("CREATE TABLE state(name TEXT);")?;
        fs::write(a.root.join("config/bloodcode/bloodcode.json"), "{}")?;
        Ok((dir, a))
    }

    #[test]
    fn snapshot_preserves_committed_wal_and_omits_temporary_data() -> Result<()> {
        let (_tmp, a) = fixture()?;
        let conn = Connection::open(a.root.join(UI))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA locking_mode=EXCLUSIVE; INSERT INTO state VALUES('theme')")?;
        fs::create_dir_all(a.root.join("state/opencode"))?;
        fs::write(a.root.join("state/opencode/service.json"), "private")?;
        let snapshot = a.capture()?;
        assert!(!snapshot.join("state").exists());
        let restored = readonly(&snapshot.join(UI))?;
        assert_eq!(
            restored.query_row("SELECT name FROM state", [], |r| r.get::<_, String>(0))?,
            "theme"
        );
        Ok(())
    }

    #[test]
    fn recovery_falls_back_and_never_replaces_existing_files() -> Result<()> {
        let (dir, a) = fixture()?;
        let first = a.capture()?;
        let config = a.root.join("config/bloodcode/bloodcode.json");
        fs::write(&config, "newer")?;
        let second = a.capture()?;
        fs::write(second.join(DB), "damaged")?;
        fs::rename(&a.root, dir.path().join("before"))?;
        fs::create_dir_all(config.parent().unwrap())?;
        fs::write(&config, "keep")?;
        assert_eq!(a.restore()?, 2);
        assert_eq!(hash(&a.root.join(DB))?, hash(&first.join(DB))?);
        assert_eq!(fs::read_to_string(&config)?, "keep");
        assert_eq!(a.restore()?, 0);
        fs::remove_file(a.root.join(DB))?;
        fs::write(first.join(DB), "damaged")?;
        assert!(a.restore().is_err());
        assert!(!a.root.join(DB).exists());
        Ok(())
    }

    #[test]
    fn rotation_keeps_three_valid_generations_and_unrelated_files() -> Result<()> {
        let (_tmp, a) = fixture()?;
        let first = a.capture()?;
        fs::write(first.join("personal.txt"), "keep")?;
        for i in 0..4 {
            fs::write(
                a.root.join("config/bloodcode/bloodcode.json"),
                format!("{{\"n\":{i}}}"),
            )?;
            a.capture()?;
        }
        assert_eq!(a.list()?.iter().filter(|p| a.verify(p).is_ok()).count(), 3);
        assert_eq!(fs::read_to_string(first.join("personal.txt"))?, "keep");
        Ok(())
    }
}
