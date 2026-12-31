//! BloodCode's shared wordmark, palette and surface radii.
use crate::palette::Pal;
use rune::{Color, El, el};

pub const ROW: f32 = 9.0;
pub const CONTROL: f32 = 11.0;
pub const PANEL: f32 = 15.0;
pub const DIALOG: f32 = 20.0;

// Chat surfaces. Joined corners retain the grouping of consecutive prompts.
pub const MESSAGE: f32 = 19.0;
pub const JOINED: f32 = 13.0;
pub const CODE: f32 = 17.0;
pub const TABLE: f32 = 16.0;
pub const NESTED: f32 = 12.0;

fn ink(hex: &str) -> Color { rune::color::hex(hex).unwrap_or(Color::WHITE) }

/// Preserve the system high-contrast mode, syntax and user-selected themes.
pub(crate) fn apply(p: &mut Pal) {
    let pair = |night: &str, day: &str| ink(if p.dark { night } else { day });
    p.bg_deep = pair("#100e11", "#f4f0f1");
    p.bg_base = pair("#171517", "#fcfafb");
    p.code_bg = pair("#100f11", "#f4f1f3");
    p.layer1 = pair("#252225", "#ffffff");
    p.layer2 = pair("#2d292d", "#f5f0f2");
    p.layer3 = pair("#363035", "#efe7ea");
    p.q.layer4 = pair("#40383d", "#ebe2e6");
    p.frost = p.bg_base.alpha(0.92);
    p.text = pair("#f7f4f5", "#231e22");
    p.muted = pair("#c4bfc2", "#5a5056");
    p.faint = pair("#a39ca1", "#776870");
    p.accent = pair("#ff5966", "#b91934");
    p.accent_hover = pair("#ff8490", "#97162a");
    p.bg_accent = pair("#df203d", "#c71934");
    p.icon = p.text;
    p.icon_muted = p.muted;
    p.icon_faint = p.faint;
    p.interactive = p.accent;
    p.border = pair("#453c42", "#dcd2d7");
    p.border_muted = pair("#332e32", "#ece4e7");
    p.q.border_strong = pair("#58474e", "#cababf");
    p.hover = p.accent.alpha(0.09);
    p.pressed = p.accent.alpha(0.18);
    p.row_active = p.accent.alpha(0.14);
    p.selection = p.accent.alpha(0.28);
    p.timeline_selection = p.selection;
    p.q.selected = p.accent.alpha(0.14);
    p.q.focus = p.accent;
    p.v2.border_focus = p.accent;
    p.v2.icon_accent = p.accent;
    p.v2.icon_accent_hover = p.accent_hover;
    p.q.submit = p.bg_accent;
    p.q.submit_text = Color::WHITE;
    p.q.submit_ring = p.accent.alpha(0.38);
    p.standard.hover = p.hover;
    p.standard.surface = p.layer1;
    p.standard.text = p.text;
    p.standard.weak = p.muted;
    p.standard.icon = p.icon_muted;
    p.v1_text_base = p.muted;
    p.v1_text_weak = p.faint;
}

/// Rectangles on a 234 by 42 grid. Keep the final e at x=210 for the existing interactive hit area.
/// The short dark fills in the counters mirror the lower face of the application icon.
pub const BLOCKS: &[(f64, f64, f64, f64, bool)] = &[
    (0., 0., 6., 36., false), (6., 6., 16., 6., false), (16., 12., 6., 24., false), (6., 30., 10., 6., false), (6., 18., 10., 12., true),
    (29., 0., 6., 36., false),
    (42., 6., 22., 6., false), (42., 12., 6., 24., false), (58., 12., 6., 24., false), (48., 30., 10., 6., false), (48., 18., 10., 12., true),
    (70., 6., 22., 6., false), (70., 12., 6., 24., false), (86., 12., 6., 24., false), (76., 30., 10., 6., false), (76., 18., 10., 12., true),
    (98., 6., 16., 6., false), (114., 0., 6., 36., false), (98., 12., 6., 24., false), (104., 30., 10., 6., false), (104., 18., 10., 12., true),
    (126., 6., 22., 6., false), (126., 12., 6., 18., false), (126., 30., 22., 6., false), (132., 18., 16., 12., true),
    (154., 6., 22., 6., false), (154., 12., 6., 24., false), (170., 12., 6., 24., false), (160., 30., 10., 6., false), (160., 18., 10., 12., true),
    (182., 6., 16., 6., false), (198., 0., 6., 36., false), (182., 12., 6., 24., false), (188., 30., 10., 6., false), (188., 18., 10., 12., true),
    (210., 6., 24., 6., false), (210., 12., 6., 24., false), (228., 12., 6., 12., false), (216., 18., 12., 6., false), (216., 30., 18., 6., false), (216., 24., 18., 6., true),
];

pub fn colors(p: &Pal) -> [Color; 4] {
    if p.forced { return [p.text, p.bg_base, p.text, p.bg_base]; }
    if p.dark {
        [ink("#ff354b"), ink("#531826"), ink("#e6e0e3"), ink("#342e33")]
    } else {
        [ink("#d51332"), ink("#ffcbd2"), ink("#312b30"), ink("#e6dfe2")]
    }
}

pub fn wordmark(p: &Pal, k: f32) -> El {
    let colors = colors(p);
    let mut logo = el().role("img").label_static("BloodCode").size(234.0 * k, 42.0 * k).dir(rune::Direction::Ltr);
    for &(x, y, w, h, counter) in BLOCKS {
        let tone = (if x < 126.0 { 0 } else { 2 }) + usize::from(counter);
        let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
        logo = logo.child(el().absolute(x * k, y * k).size(w * k, h * k).fill(colors[tone]));
    }
    logo
}
