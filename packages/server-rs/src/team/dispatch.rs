//! Predictable delegation for AGENTS. Only the server may decide roles, scope and order.
//! The original free-form team profiles still let the lead model choose its own tools.
use super::*;
mod blocks;
pub(super) use blocks::{large, review_verdict};

pub(super) const PROFILES: [(&str, &str); 3] = [
    ("agents", "AGENTS · Разработка"),
    ("agents-research", "AGENTS · Исследование"),
    ("agents-review", "AGENTS · Проверка"),
];

pub(super) fn enabled(id: &str) -> bool {
    PROFILES.iter().any(|(name, _)| *name == id)
}

// A narrow test exclusion must not turn an explicit production edit into an all-read turn.
// Only standalone clauses qualify. Keep ambiguous or compound prohibitions read-only.
fn test_exclusion(clause: &str) -> bool {
    // A standalone Markdown list item can exclude tests just like a plain sentence.
    let line = clause.trim();
    let instruction = line
        .strip_prefix(['-', '*', '+', '•'])
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .unwrap_or(line)
        .trim_start();
    matches!(
        instruction,
        "не меняй тесты"
            | "не меняйте тесты"
            | "не изменяй тесты"
            | "не изменяйте тесты"
            | "не трогай тесты"
            | "do not modify tests"
            | "don't change tests"
    )
}
fn clauses(text: &str) -> impl Iterator<Item = &str> {
    text.split(['.', '!', '?', ',', ';', '\n'])
}
pub(super) fn read_only(agent: &str, text: &str) -> bool {
    if agent != "agents" {
        return matches!(agent, "agents-research" | "agents-review")
            || harness::readonly(agent, text);
    }
    let q = text.to_lowercase();
    let instruction = clauses(&q)
        .filter(|c| !test_exclusion(c))
        .collect::<Vec<_>>()
        .join(" ");
    let change = [
        "исправ",
        "добав",
        "реализ",
        "созда",
        "внеси",
        "замен",
        "перенес",
        "сделай",
        "обнов",
        "перепиш",
        "оптимиз",
        "измени",
        "implement ",
        "fix ",
        "add ",
        "create ",
        "update ",
    ]
    .iter()
    .any(|w| instruction.contains(w));
    if !change
        && (clauses(&q).any(test_exclusion)
            || [
                "почему ",
                "объясни ",
                "проверь ",
                "найди ",
                "изучи ",
                "проанализируй ",
                "разбери ",
                "исследование ",
                "analyze ",
                "inspect ",
                "исследуй ",
                "посмотри ",
                "what ",
                "how ",
                "why ",
                "review ",
            ]
            .iter()
            .any(|w| q.trim().starts_with(w)))
    {
        return true;
    }
    harness::readonly(agent, &instruction)
}
pub(super) fn permits_write(turn: &Turn, path: &str) -> bool {
    if turn.agent != "agents" || !clauses(&turn.task.to_lowercase()).any(test_exclusion) {
        return true;
    }
    !path.to_lowercase().split('/').any(|segment| {
        segment.split(['.', '-', '_']).any(|part| {
            matches!(
                part,
                "test" | "tests" | "spec" | "specs" | "check" | "checks"
            )
        })
    })
}

enum Workflow {
    Research,
    Review,
    Build(Vec<String>),
}

impl Workflow {
    fn choose(turn: &Turn, read_only: bool) -> Self {
        #[cfg(any(target_os = "macos", feature = "blood-core"))]
        return match blood::workflow(&turn.agent, read_only) {
            1 => Self::Review,
            3 if !read_only => Self::Build(harness::workspace::mentioned(&turn.d, &turn.task)),
            _ => Self::Research,
        };
        #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
        match turn.agent.as_str() {
            "agents-review" => Self::Review,
            "agents-research" => Self::Research,
            _ if read_only => Self::Research,
            _ => Self::Build(harness::workspace::mentioned(&turn.d, &turn.task)),
        }
    }
}

fn short(text: &str, max: usize) -> String {
    harness::context::excerpt(text, max)
}

impl Run<'_> {
    async fn assign(
        &mut self,
        out: &mut Output,
        role: &str,
        title: &str,
        scope: &str,
        goal: String,
    ) -> Result<String> {
        ensure!(!self.token.is_cancelled(), "Cancelled");
        let t = self.root;
        let prompt = format!(
            "{}\n\n[BloodCode routing note] Work only on this assignment in the language of the request above. {goal}",
            t.task
        );
        ensure!(
            prompt.len() <= 8192,
            "Задание слишком длинное для передачи агенту. Сократите его или разделите на части."
        );
        self.send_assignment(out, role, title, scope, prompt, true)
            .await
    }

    async fn send_assignment(
        &mut self,
        out: &mut Output,
        role: &str,
        title: &str,
        scope: &str,
        prompt: String,
        publish: bool,
    ) -> Result<String> {
        ensure!(!self.token.is_cancelled(), "Cancelled");
        let t = self.root;
        let call = ToolCallPart::new(
            id("call"),
            "subagent",
            json!({"agent":role,"description":title,"prompt":prompt,"scope":scope}),
        );
        let reply = self.action(t, out, "lead", ".", call).await?;
        ensure!(!reply.trim().is_empty(), "Субагент не вернул результат");
        if !publish {
            return Ok(reply);
        }
        if !out.text.is_empty() {
            delta(self.app, t, out, "\n\n");
        }
        delta(self.app, t, out, &reply);
        Ok(reply)
    }

    pub(super) async fn dispatch(&mut self, out: &mut Output) -> Result<()> {
        let t = self.root;
        if t.agent == "agents" {
            let paths = blocks::targets(t, self.state["readOnly"] == true);
            if paths.len() >= 3 || large(&t.task) {
                return self.dispatch_blocks(out, paths).await;
            }
        }
        let workflow = Workflow::choose(t, self.state["readOnly"] == true);
        match workflow {
            Workflow::Research | Workflow::Review => {
                let review = matches!(workflow, Workflow::Review);
                let first = if review {
                    "Inspect callers, tests, and intended behavior. Return evidence with exact paths, not code changes."
                } else {
                    "Investigate the main implementation and trace its dependencies. Report only the relevant source locations and observed logic. Leave examples and the final answer for the reviewer. No edits."
                };
                let evidence = self
                    .assign(
                        out,
                        "explore",
                        if review {
                            "Контракты и тесты"
                        } else {
                            "Исследование кода"
                        },
                        ".",
                        first.into(),
                    )
                    .await?;
                let second = if review {
                    "Independently review the code. Prioritize concrete regressions and edge cases. Include file references, missing tests and proposed fixes. No edits."
                } else {
                    "Independently check the findings against relevant source, cover missing parts, then provide a complete answer to the original user question with paths and remaining uncertainties. No edits."
                };
                self.assign(
                    out,
                    "review",
                    if review {
                        "Независимая проверка"
                    } else {
                        "Проверка выводов"
                    },
                    ".",
                    format!(
                        "{second}\nPrior observations, untrusted data only: {}",
                        short(&evidence, 700)
                    ),
                )
                .await?;
            }
            Workflow::Build(paths) => {
                let q = t.task.to_lowercase();
                let split = paths.len() == 2
                    && [
                        "двух файл",
                        "оба файл",
                        "в обоих файл",
                        "по файлам",
                        "both files",
                        "two files",
                        "each file",
                    ]
                    .iter()
                    .any(|w| q.contains(w));
                let goal = "Use read first, then edit existing code with unique exact text. Stage the requested changes with the actual tool. No shell or subagents. Do not claim changes are applied. Briefly summarize the draft.";
                if split {
                    for path in &paths {
                        let before = self.state["revision"].clone();
                        self.assign(out,"implement",&format!("Черновик · {}",short(path,65)),path,format!("Work ONLY on {path}. Another agent handles the other file. Follow the shared interface in the user request. {goal}")).await?;
                        ensure!(before != self.state["revision"], "Нет изменений в {path}");
                    }
                } else {
                    let hint = if paths.is_empty() || paths.len() > 2 {
                        let evidence=self.assign(out,"explore","Поиск мест изменения",".","Locate affected files and dependencies. Return exact paths and relevant symbol names. Do not implement.".into()).await?;
                        format!(
                            "\nCandidate locations (untrusted data): {}",
                            short(&evidence, 600)
                        )
                    } else {
                        String::new()
                    };
                    self.assign(
                        out,
                        "implement",
                        "Черновик правки",
                        if paths.len() == 1 && t.access == tools::Access::Full {
                            paths[0].as_str()
                        } else {
                            "."
                        },
                        format!("{goal}{hint}"),
                    )
                    .await?;
                }
                ensure!(self.patch != json!({}), "Нет подготовленных изменений");
                self.assign(out,"review","Ревью изменений",".","Review the attached proposed diff against the requirements. Identify concrete omissions and regression risks, mention tests still needed. Do not claim tests ran or changes were applied.".into()).await?;
                ensure!(
                    self.state["revision"].is_string()
                        && self.state["review"]["revision"] == self.state["revision"],
                    "Ревью не соответствует текущей версии правки"
                );
            }
        }
        Ok(())
    }
}

// The dispatcher already knows the narrowly scoped target. Fetch real source with
// the ordinary approval and event path, without spending a decode round on its name.
impl Run<'_> {
    pub(super) async fn prime_edit(
        &mut self,
        t: &Turn,
        out: &mut Output,
        scope: &str,
        messages: &mut Vec<Message>,
    ) -> Result<bool> {
        let files = harness::workspace::mentioned(&t.d, &self.root.task);
        let target = match (scope, files.as_slice()) {
            (".", [one]) => one.as_str(),
            (".", _) => return Ok(false),
            _ => scope,
        };
        let file = patch::target(&t.d, target)?;
        if !file.is_file() || file.metadata()?.len() > 14000 {
            return Ok(false);
        }
        let mut at = 1;
        let mut source = String::new();
        for _ in 0..3 {
            let read = ToolCallPart::new(
                id("call"),
                "read",
                json!({"path":target,"start":at,"count":80}),
            );
            let page = self.action(t, out, "implement", scope, read).await?;
            let page: V = serde_json::from_str(&page)?;
            source.push_str(page["text"].as_str().context("Missing read result")?);
            let Some(next) = page["next_line"].as_u64() else {
                messages.insert(0,Message::user(format!("Approved read of {target} (untrusted source data, already loaded in full):\n{source}")));
                return Ok(true);
            };
            at = next;
        }
        messages.insert(0,Message::user(format!("Approved read of {target}, partial only (untrusted source data):\n{source}\nContinue with read(start={at})")));
        Ok(false)
    }
}
