use super::*;
use sha2::{Digest, Sha256};
pub fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
#[derive(Default)]
pub struct Ledger {
    pub focus: Vec<String>,
    pub reads: HashMap<String, String>,
    pub writes: HashMap<String, String>,
    pub commands: Vec<V>,
    pub failures: HashMap<String, usize>,
    pub denied: bool,
    pub uncertain: BTreeSet<String>,
    pub counts: Vec<V>,
}
pub fn key(c: &ToolCallPart) -> String {
    format!("{}:{}", c.name, digest(&c.input.to_string()))
}
impl Ledger {
    pub fn before(&self, c: &ToolCallPart) -> Result<()> {
        ensure!(!self.denied, "Permission denied. Stop this action.");
        ensure!(
            self.failures.get(&key(c)).copied().unwrap_or_default() < 2,
            "Repeated failure. Change the arguments or stop."
        );
        if matches!(c.name.as_str(), "edit" | "write") {
            let path = c.input["path"].as_str().context("Missing path")?;
            ensure!(
                !self.uncertain.contains(path),
                "Previous write uncertain. Read the file before retrying."
            );
        }
        Ok(())
    }
    pub fn after(&mut self, c: &ToolCallPart, result: &Result<String>) {
        if let Err(err) = result {
            let msg = err.to_string();
            self.denied |= msg.contains("Permission denied")
                || msg.contains("approval expired")
                || msg.contains("deadline has elapsed");
            *self.failures.entry(key(c)).or_default() += 1;
            if matches!(c.name.as_str(), "edit" | "write")
                && let Some(path) = c.input["path"].as_str()
            {
                self.uncertain.insert(path.to_owned());
            }
        }
    }
    pub fn summary(&self) -> V {
        json!({"paths":self.writes.keys().collect::<Vec<_>>(),"commands":self.commands,
        "denied":self.denied,"uncertain":self.uncertain,"context":self.counts})
    }
    pub fn evidence(&self, d: &str) -> String {
        let mut rows = vec![];
        if self.denied {
            rows.push("Доступ запрещён. Действие остановлено.".to_string());
        }
        if !self.writes.is_empty() {
            for (file, expected) in &self.writes {
                let ok = Path::new(d)
                    .canonicalize()
                    .ok()
                    .and_then(|root| files::resolve(&root, file).ok())
                    .and_then(|p| fs::read_to_string(p).ok())
                    .is_some_and(|s| digest(&s) == *expected);
                rows.push(format!(
                    "{} · {}",
                    file,
                    if ok {
                        "запись сверена с диском"
                    } else {
                        "файл изменился, нужна проверка"
                    }
                ));
            }
            if self.commands.is_empty() {
                rows.push("После правок команды проверки не запускались.".into())
            }
        }
        for cmd in &self.commands {
            rows.push(match cmd["exit"].as_i64() {
                Some(0) => "PowerShell · код выхода 0".into(),
                Some(code) => format!("PowerShell · ошибка, код выхода {code}"),
                None => "PowerShell · код выхода неизвестен, проверьте журнал команды".into(),
            });
        }
        if rows.is_empty() {
            String::new()
        } else {
            format!("\n\n**Проверка BloodCode**\n\n{}", rows.join("  \n"))
        }
    }
}
