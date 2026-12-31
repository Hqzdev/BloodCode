//! Durable records for the extended v2 API. All data belongs to the private profile.
use super::*;
pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS native_record(
        category TEXT NOT NULL, key TEXT NOT NULL, data TEXT NOT NULL,
        updated INTEGER NOT NULL, PRIMARY KEY(category,key)) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS record_page ON native_record(category,updated,key);
        CREATE TABLE IF NOT EXISTS native_blob(key TEXT PRIMARY KEY, content BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS native_space(space TEXT NOT NULL,key TEXT NOT NULL,value TEXT,rev INTEGER NOT NULL,PRIMARY KEY(space,key)) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS space_rev ON native_space(space,rev);")?;
    Ok(())
}
pub fn get(db: &Connection, cat: &str, k: &str) -> Result<Option<V>> {
    let s: Option<String> = db
        .prepare_cached("SELECT data FROM native_record WHERE category=? AND key=?")?
        .query_row([cat, k], |r| r.get(0))
        .optional()?;
    Ok(s.map(|s| serde_json::from_str(&s)).transpose()?)
}
pub fn need(db: &Connection, cat: &str, k: &str) -> Result<V> {
    get(db, cat, k)?.with_context(|| format!("Missing {cat}"))
}
pub fn put(db: &Connection, cat: &str, k: &str, v: &V) -> Result<()> {
    ensure!(k.len() <= 8192 && !k.contains('\0'), "Invalid record key");
    db.prepare_cached("INSERT INTO native_record VALUES(?,?,?,?) ON CONFLICT(category,key) DO UPDATE SET data=excluded.data,updated=excluded.updated")?
        .execute(params![cat,k,v.to_string(),now()])?;
    Ok(())
}
pub fn del(db: &Connection, cat: &str, k: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("DELETE FROM native_record WHERE category=? AND key=?")?
        .execute([cat, k])?
        != 0)
}
pub fn list(db: &Connection, cat: &str) -> Result<Vec<V>> {
    let mut q = db.prepare_cached(
        "SELECT data FROM native_record WHERE category=? ORDER BY updated DESC,key DESC",
    )?;
    let it = q.query_map([cat], |r| r.get::<_, String>(0))?;
    it.map(|s| Ok(serde_json::from_str(&s?)?)).collect()
}
pub fn key(v: &V, k: &str) -> Result<String> {
    v[k].as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .with_context(|| format!("Expected {k}"))
}
pub fn data(v: impl Into<V>) -> V {
    let mut o = json!({});
    o["data"] = v.into();
    o
}
pub fn merge(v: &mut V, patch: &V, fields: &[&str]) {
    for &f in fields {
        if let Some(x) = patch.get(f) {
            v[f] = x.clone()
        }
    }
}
pub fn decoded(s: &str) -> Result<String> {
    Ok(percent_encoding::percent_decode_str(s)
        .decode_utf8()?
        .into_owned())
}
pub fn local_name(s: &str) -> Result<()> {
    ensure!(
        !s.is_empty()
            && s.len() <= 200
            && s.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
            && s != "."
            && s != "..",
        "Invalid local name"
    );
    Ok(())
}
pub fn encoded(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}
pub fn sha(bytes: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(bytes))
}
pub fn url(s: &str) -> Result<url::Url> {
    let u = url::Url::parse(s)?;
    ensure!(
        u.username().is_empty()
            && u.password().is_none()
            && (u.scheme() == "https"
                || u.scheme() == "http"
                    && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))),
        "Use HTTPS or loopback HTTP"
    );
    Ok(u)
}
pub fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}
pub fn response(res: reqwest::blocking::Response) -> Result<V> {
    ensure!(
        res.status().is_success(),
        "Provider returned {}",
        res.status()
    );
    ensure!(
        res.content_length().unwrap_or(0) < 64 * 1024 * 1024,
        "Provider response too large"
    );
    Ok(res.json()?)
}
pub fn absolute(d: &str) -> Result<PathBuf> {
    let p = Path::new(d);
    ensure!(p.is_absolute() && p.is_dir(), "Invalid workspace path");
    Ok(p.canonicalize()?)
}
pub fn raw(content: Vec<u8>, mime: &str) -> Response {
    ([("content-type",mime),("cache-control","private, no-store"),("x-content-type-options","nosniff"),("content-security-policy","sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:")],content).into_response()
}
pub fn write_config(root: &Path, cfg: &V) -> Result<()> {
    let path = config_file(root);
    let dir = path.parent().context("Missing configuration directory")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut tmp, cfg)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
