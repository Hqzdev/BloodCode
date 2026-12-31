//! Presentation defaults for prose. Never rewrite a streamed answer or a tool payload.

const SHORT: &str = " Answer in 1-3 plain sentences, no heading, filler or emoji. Follow the user's requested format, length and language instead when specified.";

const CHAT: &str = concat!(
    " Reply in the user's language. Follow requested format and detail over these prose defaults.",
    " Lead with the answer. Simple question: 1-3 plain sentences, no heading or emoji.",
    " Longer answer: short paragraphs or 2-5 Markdown bullets. Avoid repeating the same point.",
    " Use **bold** sparingly, backticks for paths, commands and names, fenced code with a language tag for snippets.",
    " Default to zero emoji, at most one useful status icon in a long answer.",
    " No filler, closing offers or tool narration. Progress only for a meaningful change, one sentence.",
    " If blocked, state what failed and the next step. Ask one focused question only if needed.",
    " These defaults never change tool calls or exact output such as raw JSON.",
);

pub fn chat(direct: bool, plan: bool, request: &str) -> String {
    if direct {
        return SHORT.into();
    }
    let mut instructions = CHAT.to_owned();
    if !plan {
        instructions.push_str(" After edits summarize the change, checks actually run and remaining gaps. Do not duplicate the server report.");
    }
    // Put only the relevant layout at the end. This is a style hint, never a tool policy.
    let q = request
        .trim_start()
        .chars()
        .take(32)
        .collect::<String>()
        .to_lowercase();
    let layout = if q.starts_with("сравни") || q.starts_with("сопоставь") {
        " Для сравнения по умолчанию дай только одну компактную таблицу Markdown. Начни сразу с |. Одна строка на критерий. Без вступления, разделов и повтора после таблицы."
    } else if q.starts_with("compare ") || q.starts_with("contrast ") {
        " For comparisons default to one Markdown table only. Start with | and use one row per criterion."
    } else if q.starts_with("составь план") || q.starts_with("распиши план") {
        " План по умолчанию состоит только из 3–6 пунктов. Начни с 1. Один пункт — одно короткое предложение. Последний пункт — проверка. Без заголовка и подпунктов. Работа ещё не выполнена."
    } else if plan || q.starts_with("plan ") {
        " If asked for a plan, output only 3-6 numbered steps. Start with 1. and write one short sentence per step. End with verification. No headings, sublists or completion claims."
    } else {
        " Be concise unless more detail is requested."
    };
    instructions.push_str(layout);
    instructions
}

pub fn team(role: &str, plan: bool) -> String {
    if role == "lead" {
        return format!("{CHAT} Give one combined result. Omit repeated subagent reports.");
    }
    let focus = match role {
        "explore" => "Give the finding and its source. Flag unknowns.",
        "implement" => {
            "Summarize the staged draft in 1-2 sentences. Explicitly label it a proposed change awaiting approval. Omit the diff."
        }
        "review" if plan => {
            "Answer each question. Separate verified facts from gaps. Check numerical examples. Correct earlier errors."
        }
        "review" => {
            "Reads already include the staged patch. Compare the removed and added lines of the diff. List only evidenced defects and missing checks. Never assume tests exist or ran."
        }
        _ => "Report the observed outcome of each check.",
    };
    format!(
        " For the final report, prefer 1-3 short Markdown bullets, no heading, emoji or preamble. Put paths and symbols in backticks. Cover the assigned scope. Respect explicit output formats. {focus} Match the original user's language, ignoring the language of routing notes and tool data."
    )
}
