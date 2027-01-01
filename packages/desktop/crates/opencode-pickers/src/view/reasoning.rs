//! BloodCode's five-position reasoning control.
use super::*;
use crate::presets::BOLT;
use rune::{GridTrack, TextStyle};
use rune_kit::headless::Slider;

pub const LEVELS: [&str; 5] = ["light", "medium", "high", "very-high", "ultra"];
pub const NATIVE: bool = cfg!(any(windows, target_os = "macos")) && option_env!("OPENCODE_RUST_SERVER").is_some();

// For the native levels, Medium already represents the default. The model
// menu and its keyboard navigation must agree about the first visible item.
pub(crate) fn show_default(variants: &[String]) -> bool {
    !NATIVE || variants.is_empty()
}

fn index(id: &str) -> usize {
    LEVELS.iter().position(|v| *v == id).unwrap_or(1)
}

pub fn control<S: PickerHost>(s: &S, p: &Pal, model: &ModelRef) -> El {
    let level = effort_label(LEVELS[index(&model.variant)]);
    let name = s.pickers().model_name(model);
    let face = row()
        .center_y()
        .gap(5.0)
        .child(icon(&BOLT, 14.0).color(p.accent))
        .child(text(&level).font(BUTTON).color(p.text));
    let button = crate::chrome::ghost_with(
        p,
        Kind::Effort.key(),
        face,
        true,
        s.pickers().open() == Some(Kind::Effort),
    );
    wrap(s, p, Kind::Effort, &level, button).help(name)
}

fn rail(p: &Pal, position: f32, width: f32) -> El {
    let diameter = 30.0;
    let stop = position / 4.0;
    let mut track = el()
        .w(width)
        .h(36.0)
        .grid_columns(&[
            GridTrack::new(0.0, stop * 2.0),
            GridTrack::fixed(diameter),
            GridTrack::new(0.0, (1.0 - stop) * 2.0),
        ])
        .child(
            el().key("rail")
                .grid_place(0, 3, 0, 1)
                .h(26.0)
                .mt(5.0)
                .radius(13.0)
                .fill(if p.dark {
                    Color::WHITE.alpha(0.12)
                } else {
                    Color::BLACK.alpha(0.1)
                }),
        )
        .child(
            el().key("progress")
                .motion(Spring::new(0.16, 0.0))
                .grid_place(0, 2, 0, 1)
                .mr(diameter * 0.5)
                .h(26.0)
                .mt(5.0)
                .radius(13.0)
                .fill(p.accent),
        );
    for i in 0..LEVELS.len() {
        let offset = (width - diameter) * i as f32 / 4.0;
        track = track.child(
            el().key(format!("tick-{i}"))
                .grid_place(0, 3, 0, 1)
                .w(4.0)
                .h(4.0)
                .mt(16.0)
                .ml(offset + 13.0)
                .radius(2.0)
                .fill(if (i as f32) <= position {
                    Color::WHITE.alpha(0.85)
                } else {
                    p.muted.alpha(0.65)
                }),
        );
    }
    track.child(
        el().key("thumb")
            .motion(Spring::new(0.16, 0.0))
            .grid_place(1, 1, 0, 1)
            .w(diameter)
            .h(diameter)
            .mt(3.0)
            .radius(diameter * 0.5)
            .fill(Color::WHITE),
    )
}

pub(super) fn panel<S: PickerHost>(s: &S, p: &Pal) -> El {
    let model = s.picker_selection().model;
    let position = s
        .pickers()
        .effort_preview
        .unwrap_or_else(|| index(&model.variant) as f32);
    let selected = position.round() as usize;
    let level = effort_label(LEVELS[selected]);
    let name = s.pickers().model_name(&model);
    let width =
        (rune::memo::layout_with("zoom", |r| r[2]).unwrap_or(720.0) - 28.0).clamp(190.0, 296.0);
    let slider = Slider::new("bloodcode-effort", position)
        .range(0.0..=4.0)
        .keyboard_step(1.0)
        .knob_size(30.0)
        .label(Kind::Effort.choose_label())
        .value_text(level.clone())
        .on_change_tx(|s: &mut S, v, done, tx| {
            let at = (v.round() as usize).min(LEVELS.len() - 1);
            s.pickers_mut().effort_preview = (!done).then_some(v.clamp(0.0, 4.0));
            if done {
                s.apply_selection_for(Kind::Effort, LEVELS[at]);
            }
            tx.animated();
            tx.motion(Spring::new(if done { 0.18 } else { 0.10 }, 0.0));
        })
        .on_cancel_tx(|s: &mut S, tx| {
            s.pickers_mut().effort_preview = None;
            tx.animated();
            tx.motion(Spring::new(0.16, 0.0));
        })
        .content(rail(p, position, width - 28.0))
        .build();
    let heading = row()
        .center_y()
        .w_full()
        .child(icon(&BOLT, 17.0).color(p.accent))
        .child(
            row().grow(1.0).justify_center().child(
                text(&level)
                    .font(TextStyle::new(16.0, 650.0).lh(21.0))
                    .color(p.accent),
            ),
        )
        .child(el().w(17.0));
    let switch = row()
        .key("reasoning-model")
        .role("button")
        .label(&name)
        .center_y()
        .justify_center()
        .h(24.0)
        .w_full()
        .radius(9.0)
        .gap(2.0)
        .hover(p.hover)
        .press(p.pressed)
        .focus_inset(p)
        .child(
            text(&name)
                .font(BUTTON)
                .color(p.muted)
                .truncate_fade()
                .shrink()
                .min_w(0.0),
        )
        .child(icon(&ic::CHEVRON_RIGHT, 13.0).color(p.icon_muted))
        .on_press(|s: &mut S, tx: &mut Tx| open(s, Kind::Model, tx));
    let card = pop::surface::<S>(
        p,
        MENU,
        format!("picker-{}", Kind::Effort.key()),
        Kind::Effort.choose_label(),
    )
    .w(width)
    .radius(20.0)
    .px(14.0)
    .py(12.0)
    .focusable(true)
    .tab_index(-1)
    .no_focus_ring()
    .on_key(|s: &mut S, ev, tx| s.picker_key(ev, tx))
    .child(heading)
    .child(switch)
    .child(slider.mt(8.0));
    pop::place(
        s.knobs(),
        card,
        &s.picker_anchor(Kind::Effort),
        Side::Top,
        Align::Start,
        7.0,
    )
}
