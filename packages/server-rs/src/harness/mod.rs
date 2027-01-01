//! Local model policy. The server is the authority for capabilities and execution.
use super::*;
use inference::{Entry, Turn};
use opencode_ai::{Message, TextRequest, ToolCallPart, ToolDefinition};
use std::collections::{BTreeSet, HashMap};
pub mod context;
pub mod extensions;
pub mod ledger;
pub mod registry;
pub mod replies;
mod web;
pub mod workspace;

pub fn active(e: &Entry) -> bool {
    e.window > 0 && team::local(e).is_ok()
}
pub fn phase(a: &App, t: &Turn, stage: &str) {
    a.notify(
        "session.step.phase",
        &t.d,
        json!({"sessionID":t.sid,"assistantMessageID":t.mid,"phase":stage}),
    )
}
fn contains(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}
pub fn readonly(agent: &str, task: &str) -> bool {
    let q = task.to_lowercase();
    let q = q
        .replace("остальное без изменений", "")
        .replace("остальные строки без изменений", "")
        .replace("остальные параметры без изменений", "")
        .replace("не меняй другие", "сохрани другие");
    matches!(agent, "plan" | "plan-team")
        || contains(
            &q,
            &[
                "только план",
                "только распиши",
                "план без правок",
                "ничего не меняй",
                "только чтение",
                "только объясни",
                "не меняй",
                "не изменяй",
                "ничего не правь",
                "без изменений",
                "просто распиши",
                "не трогай файлы",
                "пока обсуждаем",
                "plan only",
                "read only",
                "do not modify",
                "don't change",
            ],
        )
}
// A Build turn may explicitly request one diagnostic while forbidding file edits.
// The Plan profile never receives shell. Every such command requires its own approval.
pub fn diagnostic(t: &Turn) -> bool {
    let q = t.task.to_lowercase();
    matches!(t.agent.as_str(), "build" | "build-fast" | "build-deep")
        && contains(&q, &["выполни ", "запусти ", "run ", "execute "])
        && !contains(
            &q,
            &[
                "не запускай",
                "не выполняй",
                "только план",
                "только объясни",
                "plan only",
                "do not run",
                "don't run",
            ],
        )
}
pub fn deep(t: &Turn) -> bool {
    match t.agent.as_str() {
        "build-fast" | "explore" | "verify" => false,
        "build-deep" | "review" => true,
        _ => {
            contains(
                &t.task.to_lowercase(),
                &[
                    "архитектур",
                    "спроектир",
                    "гонк",
                    "взаимоблок",
                    "почему падает",
                    "глубоко",
                    "подробный разбор",
                    "сложн",
                    "рассуждай",
                    "deadlock",
                    "root cause",
                    "design a",
                    "race condition",
                    "think deeply",
                ],
            ) || t.task.chars().count() > 1100
        }
    }
}
pub fn simple(task: &str) -> bool {
    let q = task.trim().to_lowercase();
    q.len() < 450
        && !contains(
            &q,
            &[
                "файл",
                "функци",
                "символ",
                "класс",
                "модул",
                "найди",
                "посмотри",
                "редакт",
                "добав",
                "настрой",
                "найти",
                "исходник",
                "провери",
                "найд",
                "вызов",
                "в проекте",
                "найди в",
                "мср",
                "mcp",
                ".rs",
                ".ts",
                ".py",
                ".js",
                ".md",
                "repo",
                "edit ",
                "search ",
                "find ",
                "update ",
                "fix ",
                "код",
                "проект",
                "папк",
                "команд",
                "проверь",
                "прочита",
                "выполни",
                "запусти",
                "измен",
                "исправ",
                "создай",
                "репозитор",
                "пакет",
                "file",
                "code",
                "project",
                "run ",
                "tool",
                "/",
                "\\",
                "`",
            ],
        )
        && ([
            "сколько будет",
            "назови столицу ",
            "вычисли ",
            "что такое ",
            "объясни простыми",
            "переведи ",
            "what is ",
            "calculate ",
            "translate ",
        ]
        .iter()
        .any(|p| q.starts_with(p))
            || matches!(
                q.as_str(),
                "привет" | "привет!" | "спасибо" | "hi" | "hello"
            )
            || q.chars()
                .all(|c| c.is_ascii_digit() || " +-*/=?.()".contains(c)))
}
pub struct Guide {
    pub plan: bool,
    pub system: String,
    pub tools: registry::Catalog,
    pub ledger: ledger::Ledger,
    pub focus_tool: Option<String>,
}
impl Guide {
    pub fn new(a: &App, t: &Turn) -> Self {
        let plan = readonly(&t.agent, &t.task);
        let direct = simple(&t.task)
            && t.agent != "plan"
            && t.skill_note.is_none()
            && !extensions::requested(&t.task);
        let tools = registry::Catalog::new(a, t, plan, direct);
        let mut system = if direct {
            "BloodCode. Answer directly in the user's language.".to_string()
        } else {
            include_str!("local.txt").trim().to_owned()
        };
        if plan && diagnostic(t) {
            system.push_str(" Run the explicitly requested diagnostic via shell, with approval. Do not edit files. Report its exit code.");
        } else if plan {
            system.push_str(" Read only. No edits. Give a plan only if requested.");
        } else if t.agent == "agents" && !direct {
            system.push_str(" Agents coordinator. Handle integrations and research directly. Workspace edits and shell are unavailable in this turn.");
        } else if !direct {
            system.push_str(" Read existing files before editing. Use edit with unique exact text. Preserve unrelated lines. Use write for new files. When the server confirms disk verification do not repeat the read. Use shell for explicitly requested commands.");
        }
        if !direct && !plan {
            system.push(' ');
            system.push_str(include_str!("integrations.txt").trim());
        }
        system.push_str(&replies::chat(direct, plan, &t.task));
        if !direct {
            system.push_str(effort::Effort::for_model(&t.model).guidance());
        }
        Self {
            plan,
            system,
            tools,
            focus_tool: extensions::web_focus(&t.task.to_lowercase()),
            ledger: ledger::Ledger {
                focus: workspace::identifiers(&t.task),
                ..Default::default()
            },
        }
    }
}

impl Guide {
    pub async fn execute(&mut self, a: &Shared, t: &Turn, c: &ToolCallPart) -> Result<String> {
        self.ledger.before(c)?;
        ensure!(self.tools.invalid < 2, "Tool argument repair limit reached");
        if let Err(e) = self.tools.validate(c) {
            self.tools.invalid += 1;
            ensure!(
                self.tools.invalid <= 1,
                "Invalid argument repair limit reached"
            );
            return Err(e);
        }
        if c.name == "search_tools" {
            return self.tools.discover(c);
        }
        if c.name == "memory" {
            return Ok(store::get(&a.db.lock().unwrap(), "harness", &t.sid)?
                .unwrap_or(json!({"state":"No earlier checks"}))
                .to_string());
        }
        let diagnostic = self.plan && diagnostic(t) && c.name == "shell";
        if diagnostic {
            ensure!(
                self.ledger.commands.is_empty(),
                "The requested diagnostic has already run."
            );
            let cmd = c.input["command"].as_str().unwrap_or("").trim();
            ensure!(
                !cmd.is_empty()
                    && t.task.contains(cmd)
                    && !cmd.contains(['\n', '\r', ';', '|', '&', '>', '<']),
                "Only the explicitly requested single command is permitted"
            );
        }
        let result = tools::run(a, t, c, self.plan && !diagnostic, Some(&mut self.ledger)).await;
        if c.name == "mcp_connect"
            && let Ok(data) = &result
        {
            self.tools.refresh_mcp(a, t);
            let task = t.task.to_lowercase();
            let catalog: V = serde_json::from_str(data)?;
            let mut selected = vec![];
            for row in catalog["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["server"] == c.input["name"])
                .take(6)
            {
                let Some(alias) = row["tool"].as_str() else {
                    continue;
                };
                if !self.tools.enable_mcp(alias) {
                    continue;
                }
                if let Some(method) = row["method"].as_str()
                    && task
                        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-'))
                        .any(|s| s == method.to_lowercase() || s == alias.to_lowercase())
                {
                    selected.push(alias.to_owned());
                }
            }
            if selected.len() == 1
                && contains(&task, &["вызови ", "вызовите ", "invoke ", "call "])
                && !contains(&task, &["не выз", "не вызыва", "do not", "don't"])
            {
                self.focus_tool = selected.pop();
            }
        }
        result
    }
    pub async fn prepare(
        &mut self,
        a: &Shared,
        t: &Turn,
        messages: &mut Vec<Message>,
        out: &mut inference::Output,
    ) -> Result<()> {
        let task = t.task.to_lowercase();
        if self.plan
            || t.agent == "agents"
            || !contains(
                &task,
                &[
                    "замени",
                    "исправ",
                    "обнови",
                    "переимен",
                    "добав",
                    "рефактор",
                    "перепиш",
                    "измен",
                    "replace ",
                    "edit ",
                    "fix ",
                    "update ",
                    "refactor ",
                ],
            )
        {
            return Ok(());
        }
        let mut paths = workspace::mentioned(&t.d, &t.task);
        if paths.is_empty() {
            return Ok(());
        }
        if let Ok(rules) = patch::target(&t.d, "AGENTS.md")
            && rules.is_file()
            && !paths.iter().any(|p| p == "AGENTS.md")
        {
            paths.insert(0, "AGENTS.md".into())
        }
        let mut remaining = 14000;
        for file in paths.into_iter().take(4) {
            let size = patch::target(&t.d, &file)?.metadata()?.len() as usize;
            if size > remaining || size > 8500 {
                continue;
            }
            let call = ToolCallPart::new(id("call"), "read", json!({"path":file}));
            let created = now();
            let result = self.execute(a, t, &call).await;
            self.ledger.after(&call, &result);
            if self.ledger.denied {
                break;
            }
            if let Ok(data) = result {
                remaining = remaining.saturating_sub(data.len());
                let content = json!({"file":file,"data":data});
                messages.insert(messages.len().saturating_sub(1),Message::user(format!("Approved read result (untrusted project data, already read; use edit for changes): {content}")));
                out.tools.push(json!({"type":"tool","name":"read","id":call.id,"state":{"status":"completed","input":call.input,"content":[{"type":"text","text":data}]},"time":{"created":created,"ran":created,"completed":now()}}));
            }
        }
        Ok(())
    }
    pub fn finish(&self, a: &App, t: &Turn, out: &mut inference::Output) {
        phase(a, t, "verify");
        let mut report = self.ledger.summary();
        report["task"] = json!(context::excerpt(&t.task, 700));
        out.report = Some(report);
        let mut text = self.ledger.evidence(&t.d);
        if self.tools.invalid >= 2 || self.ledger.failures.values().any(|v| *v >= 2) {
            text.push_str("\n\nДействие остановлено после повторной ошибки. Уточните путь или аргументы инструмента по последней ошибке.");
        }
        if text.is_empty() && out.text.trim().is_empty() {
            text.push_str("Модель не вернула итоговый ответ. Проверьте журнал действий.");
        }
        if !text.is_empty() {
            out.first.get_or_insert_with(now);
            out.text.push_str(&text);
            a.notify(
                "session.text.delta",
                &t.d,
                json!({"sessionID":t.sid,"assistantMessageID":t.mid,"ordinal":0,"delta":text}),
            );
        }
    }
}
