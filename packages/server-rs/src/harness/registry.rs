use super::*;
pub(super) fn schema(
    name: &str,
    description: &str,
    properties: V,
    required: &[&str],
) -> ToolDefinition {
    ToolDefinition::new(
        name,
        description,
        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
    )
}
pub fn reader() -> ToolDefinition {
    schema(
        "read",
        "Read UTF-8 lines, starting at line 1 by default. Continue with next_line. Up to 80 lines per call. Use exact identifier matches if available, never guess from similar names.",
        json!({"path":{"type":"string"},"start":{"type":"integer","minimum":1},"count":{"type":"integer","minimum":1,"maximum":80}}),
        &["path"],
    )
}
pub fn research() -> Vec<ToolDefinition> {
    [
       ("find_file","Locate files by name or path in the project index. Example: query=main.rs."),
       ("search_code","Find literal text in source files. Returns relative paths, line numbers and matching code."),
       ("find_symbol","Find definitions, calls and nearby tests for an identifier. Example: query=load_config.")
    ].into_iter().map(|(name,desc)|schema(name,desc,json!({"query":{"type":"string"},"path":{"type":"string","description":"Optional folder or file, default ."}}),&["query"])).collect()
}
pub fn team_defs(role: &str, plan: bool, local: bool) -> Vec<ToolDefinition> {
    let mut defs = tools::definitions(role != "implement" || plan);
    defs.retain(|d| d.name != "shell");
    if local {
        defs.retain(|d| d.name != "read");
        defs.push(reader());
        defs.extend(research());
    }
    if role == "lead" {
        let roles = if plan {
            json!(["explore", "review"])
        } else {
            json!(["explore", "implement", "review", "verify"])
        };
        if local {
            defs.push(schema("subagent","Assign a focused task to a specialist. Include paths in the prompt. The server derives file scope from the assignment.",
                json!({"agent":{"type":"string","enum":roles},"description":{"type":"string"},"prompt":{"type":"string"}}),
                &["agent","description","prompt"]));
        } else {
            defs.push(schema("subagent","Delegate one distinct assignment. Set agent to a lowercase role. Omit optional fields unless needed. Scope must be an existing relative path, never a wildcard. Example: agent=explore, description=Inspect, prompt=Read src/main.rs.",
          json!({"agent":{"type":"string","enum":roles},"description":{"type":"string"},"prompt":{"type":"string"},"scope":{"type":"string"},"model":{"type":"string","description":"Optional known local model id"},"dependsOn":{"type":"array","items":{"type":"string"}}}),&["agent","description","prompt"]));
        }
    }
    if !plan && matches!(role, "verify" | "lead") {
        defs.push(schema("check","Check staged UTF-8 data without executing software.",json!({"path":{"type":"string"},"kind":{"enum":["json","conflicts","contains"]},"expected":{"type":"string"}}),&["path","kind"]));
    }
    defs
}
pub struct Catalog {
    all: Vec<ToolDefinition>,
    enabled: BTreeSet<String>,
    pub invalid: u8,
}
impl Catalog {
    pub fn new(a: &App, t: &Turn, plan: bool, direct: bool) -> Self {
        let mut all = tools::definitions(plan || t.agent == "agents");
        all.retain(|d| d.name != "read");
        if let Some(write) = all.iter_mut().find(|d| d.name == "write") {
            write.description =
                "Create a new UTF-8 workspace file. For an existing file use edit.".into();
        }
        if plan && diagnostic(t) {
            all.extend(
                tools::definitions(false)
                    .into_iter()
                    .filter(|d| d.name == "shell"),
            );
        }
        all.push(reader());
        all.extend(research());
        all.push(schema("search_tools","Search the allowed tool catalog by name or purpose. Matching tools are enabled next step.",json!({"query":{"type":"string"}}),&["query"]));
        all.push(schema(
            "memory",
            "Read the saved task and last verification record of this session.",
            json!({}),
            &[],
        ));
        all.extend(extensions::definitions(plan));
        if !plan {
            all.extend(a.mcp.definitions(&t.d));
        }
        if !plan && t.agent != "agents" {
            for (id, desc) in [
                (
                    "run_tests",
                    "Run a project test command in the system shell with approval, returning exit status and diagnostics.",
                ),
                (
                    "get_errors",
                    "Run a compiler or linter in PowerShell with approval and summarize errors.",
                ),
            ] {
                all.push(schema(
                    id,
                    desc,
                    json!({"command":{"type":"string"}}),
                    &["command"],
                ));
            }
        }
        let q = t.task.to_lowercase();
        let mut enabled = BTreeSet::new();
        if !direct {
            enabled.extend(
                [
                    "list",
                    "read",
                    "find_file",
                    "search_code",
                    "find_symbol",
                    "search_tools",
                ]
                .map(str::to_string),
            );
            if plan && diagnostic(t) {
                enabled.insert("shell".to_string());
            }
            if !plan && t.agent != "agents" {
                enabled.extend(["edit", "write", "shell"].map(str::to_string));
                if contains(&q, &["тест", "test "]) {
                    enabled.insert("run_tests".into());
                }
                if contains(&q, &["диагност", "linter", "lint ", "компилятор"]) {
                    enabled.insert("get_errors".into());
                }
            }
            extensions::enable(&q, &all, &mut enabled);
            if contains(&q, &["помним", "вспомни", "проверял", "remember", "памят"])
            {
                enabled.insert("memory".into());
            }
        }
        Self {
            all,
            enabled,
            invalid: 0,
        }
    }
    pub fn enable_mcp(&mut self, alias: &str) -> bool {
        if !self
            .all
            .iter()
            .any(|d| d.name == alias && serde_json::to_vec(d).is_ok_and(|val| val.len() <= 4096))
        {
            return false;
        }
        self.enabled.insert(alias.to_owned());
        true
    }
    pub fn refresh_mcp(&mut self, a: &App, t: &Turn) {
        self.all.retain(|d| {
            !d.name.starts_with("mcp_") || matches!(d.name.as_str(), "mcp_list" | "mcp_connect")
        });
        self.all.extend(a.mcp.definitions(&t.d));
    }
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.all
            .iter()
            .filter(|d| self.enabled.contains(&d.name))
            .cloned()
            .collect()
    }
    pub fn validate(&mut self, c: &ToolCallPart) -> Result<()> {
        let def = self
            .all
            .iter()
            .find(|d| d.name == c.name && self.enabled.contains(&c.name))
            .context("Tool unavailable. Use search_tools for available tools.")?;
        validate(def, &c.input)
    }
    pub fn discover(&mut self, c: &ToolCallPart) -> Result<String> {
        let query = c.input["query"]
            .as_str()
            .context("Missing query")?
            .to_lowercase();
        let mut selected = vec![];
        for def in &self.all {
            let name = def.name.to_lowercase();
            if !query.is_empty()
                && query != "*"
                && !name.contains(&query)
                && !def.description.to_lowercase().contains(&query)
            {
                continue;
            }
            let size = serde_json::to_vec(def)?.len();
            if size > 12000 {
                continue;
            }
            self.enabled.insert(def.name.clone());
            selected.push(json!({"tool":def.name,"usage":def.description.chars().take(160).collect::<String>()}));
            if selected.len() == 6 {
                break;
            }
        }
        if selected.is_empty() || query == "*" {
            return Ok(json!({"available":self.all.iter().map(|d|&d.name).take(120).collect::<Vec<_>>(),"hint":"Search exact tool name for its schema"}).to_string());
        }
        Ok(json!(selected).to_string())
    }
}
pub fn validate(def: &ToolDefinition, input: &V) -> Result<()> {
    let obj = input
        .as_object()
        .context("Arguments must be a JSON object")?;
    let schema = &def.input_schema;
    if let Some(required) = schema["required"].as_array() {
        for key in required.iter().filter_map(V::as_str) {
            ensure!(obj.contains_key(key), "Missing required argument {key}")
        }
    }
    for (k, v) in obj {
        let p = &schema["properties"][k];
        ensure!(
            schema["additionalProperties"] != false || !p.is_null(),
            "Unknown argument {k}"
        );
        let ok = match p["type"].as_str() {
            Some("string") => v.is_string(),
            Some("integer") => v.is_i64() || v.is_u64(),
            Some("object") => v.is_object(),
            Some("array") => v.is_array(),
            Some("boolean") => v.is_boolean(),
            Some("number") => v.is_number(),
            _ => true,
        };
        ensure!(
            ok && p["enum"].as_array().is_none_or(|vs| vs.contains(v)),
            "Invalid {k}, expected {p}"
        );
        if let Some(n) = v.as_i64() {
            ensure!(
                p["minimum"].as_i64().is_none_or(|min| n >= min)
                    && p["maximum"].as_i64().is_none_or(|max| n <= max),
                "Out of range {k}: {p}"
            )
        }
    }
    Ok(())
}
