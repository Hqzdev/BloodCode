use super::Item;

/// Keep the serialized profile ID stable across language changes.
pub fn agent_label(id: &str, profiles: &[String]) -> String {
    if crate::view::reasoning::NATIVE && id == "agents" { return "Agents".to_owned(); }
    if let Some((label, _)) = agent_team_info(id) {
        return label.to_owned();
    }
    if profiles.iter().any(|p| p == "build-fast") {
        let ru = opencode_i18n::locale().id().starts_with("ru");
        let words = match id {
            "build-fast" => if ru { "Быстро" } else { "Fast" },
            "build" => if ru { "Авто" } else { "Auto" },
            "build-deep" => if ru { "Вдумчиво" } else { "Deep" },
            "auto" => if ru { "Команда · Авто" } else { "Team · Auto" },
            _ => return opencode_kit::model::capitalize(id),
        };
        return words.to_owned();
    }
    opencode_kit::model::capitalize(id)
}

/// Labels and short descriptions for the server's opt-in dispatch modes.
fn agent_team_info(id: &str) -> Option<(&'static str, &'static str)> {
    let ru = opencode_i18n::locale().id().starts_with("ru");
    Some(match (id, ru) {
        ("agents", true) => ("AGENTS · Разработка", "Исполнитель и ревью"),
        ("agents-research", true) => ("AGENTS · Исследование", "Поиск и анализ"),
        ("agents-review", true) => ("AGENTS · Проверка", "Код и тесты"),
        ("agents", false) => ("AGENTS · Build", "Implement and review"),
        ("agents-research", false) => ("AGENTS · Research", "Explore and analyze"),
        ("agents-review", false) => ("AGENTS · Review", "Code and tests"),
        _ => return None,
    })
}

pub(super) fn agent_item(id: &str, profiles: &[String]) -> Item {
    let mut item = Item::new(id, agent_label(id, profiles));
    if !crate::view::reasoning::NATIVE && let Some((_, description)) = agent_team_info(id) {
        item.note = description.to_owned();
    }
    item
}
