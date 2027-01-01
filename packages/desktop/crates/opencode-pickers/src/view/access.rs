//! Approvals are a per-chat choice in this window, never a model setting.
use super::*;
use rune::TextStyle;

pub const OPTIONS: [&str; 3] = ["ask", "auto", "full"];
fn ru() -> bool {
    opencode_i18n::locale().id().starts_with("ru")
}

pub fn heading() -> &'static str {
    if ru() {
        "Доступ к ПК"
    } else {
        "PC access"
    }
}

fn warning(p: &Pal) -> Color {
    if p.forced || p.readable {
        p.warning
    } else if p.dark {
        Color::srgb(0xff9048)
    } else {
        Color::srgb(0xa83e00)
    }
}

fn labels(id: &str) -> (&'static str, &'static str, &'static str) {
    match (ru(), id) {
        (true, "auto") => (
            "Авто",
            "Подтверждать за меня",
            "Чтение проекта без запроса. Запись и команды — с разрешения.",
        ),
        (true, "full") => (
            "Полный доступ",
            "Полный доступ",
            "Команды, файлы и интернет без запросов в пределах прав Windows.",
        ),
        (true, _) => (
            "Доступ к ПК",
            "Запрашивать разрешение",
            "Спрашивать перед действиями с файлами и запуском команд.",
        ),
        (false, "auto") => (
            "Auto",
            "Approve for me",
            "Allow project reads. Ask before writing or running commands.",
        ),
        (false, "full") => (
            "Full access",
            "Full access",
            "Allow commands, files and internet within your Windows permissions.",
        ),
        _ => (
            "PC access",
            "Ask for permission",
            "Ask before file operations and running commands.",
        ),
    }
}

pub fn items() -> Vec<Item> {
    OPTIONS
        .iter()
        .map(|&key| Item::new(key, labels(key).1))
        .collect()
}

pub fn selected<S: PickerHost>(s: &S) -> &'static str {
    s.pickers()
        .access
        .get(&s.picker_scope())
        .copied()
        .unwrap_or("ask")
}

pub fn control<S: PickerHost>(s: &S, p: &Pal, short: bool) -> El {
    let id = selected(s);
    let (caption, label, _) = labels(id);
    let color = match id {
        "full" => warning(p),
        "auto" => p.accent,
        _ => p.muted,
    };
    let face = row()
        .center_y()
        .gap(5.0)
        .child(icon(&ic::LOCK, 14.0).color(color))
        .children((!short).then(|| text(caption).font(BUTTON).color(color)));
    let button = crate::chrome::ghost_with(
        p,
        Kind::Access.key(),
        face,
        !short,
        s.pickers().open() == Some(Kind::Access),
    );
    wrap(s, p, Kind::Access, label, button).help(label)
}

pub(super) fn panel<S: PickerHost>(s: &S, p: &Pal) -> El {
    let picked = selected(s);
    let active = s.picker_active();
    let width =
        (rune::memo::layout_with("zoom", |r| r[2]).unwrap_or(720.0) - 24.0).clamp(240.0, 458.0);
    let heading = if ru() {
        "Как подтверждать действия в этом чате?"
    } else {
        "How should actions in this chat be approved?"
    };
    let mut card = pop::surface::<S>(p, MENU, format!("picker-{}", Kind::Access.key()), heading)
        .w(width)
        .radius(17.0)
        .padding(6.0)
        .gap(2.0)
        .focusable(true)
        .tab_index(-1)
        .no_focus_ring()
        .on_key(|s: &mut S, ev, tx| s.picker_key(ev, tx))
        .child(text(heading).font(BUTTON).color(p.muted).px(10.0).py(6.0));
    for id in OPTIONS {
        let (_, title, sub) = labels(id);
        let checked = picked == id;
        let fg = if id == "full" { warning(p) } else { p.text };
        let mut option =
            row()
                .key(id)
                .role("button")
                .label(format!("{title}. {sub}"))
                .w_full()
                .radius(11.0)
                .px(10.0)
                .py(7.0)
                .gap(8.0)
                .center_y()
                .hover(p.hover)
                .press(p.pressed)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(title)
                                .font(TextStyle::new(13.5, 600.0).lh(18.0))
                                .color(fg),
                        )
                        .child(
                            text(sub)
                                .font(TextStyle::new(12.0, 440.0).lh(16.0))
                                .color(if id == "full" { fg } else { p.muted }),
                        ),
                )
                .child(row().w(16.0).children(checked.then(|| {
                    icon(&ic::CHECK, 16.0).color(if id == "full" { fg } else { p.accent })
                })))
                .on_press(move |s: &mut S, tx: &mut Tx| s.choose_picker_tx(id, tx));
        if active.as_deref() == Some(id) || (active.is_none() && checked) {
            option = option.fill(p.hover);
        }
        card = card.child(option);
    }
    let note = if ru() {
        "Со следующего сообщения до закрытия приложения. Plan — только чтение."
    } else {
        "Applies to new messages until the app closes. Plan stays read-only."
    };
    card = card.child(
        text(note)
            .color(p.muted)
            .font(TextStyle::new(11.5, 440.0).lh(16.0))
            .px(10.0)
            .py(5.0),
    );
    pop::place(
        s.knobs(),
        card,
        &s.picker_anchor(Kind::Access),
        Side::Top,
        Align::Start,
        7.0,
    )
}
