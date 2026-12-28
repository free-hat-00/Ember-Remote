//! Visual tokens for the remote.

use eframe::egui::{self, Color32, FontId, TextStyle};

pub const BG: Color32 = Color32::from_rgb(12, 14, 20);
pub const BODY: Color32 = Color32::from_rgb(18, 21, 30);
pub const CARD: Color32 = Color32::from_rgb(26, 30, 42);
pub const CARD_HI: Color32 = Color32::from_rgb(34, 40, 56);
pub const BTN: Color32 = Color32::from_rgb(42, 49, 68);
pub const BTN_HI: Color32 = Color32::from_rgb(58, 68, 94);
pub const BTN_PRESS: Color32 = Color32::from_rgb(32, 37, 52);
pub const ACCENT: Color32 = Color32::from_rgb(255, 154, 31);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(196, 112, 18);
pub const POWER: Color32 = Color32::from_rgb(196, 52, 52);
pub const PLAY: Color32 = Color32::from_rgb(46, 158, 98);
pub const TEXT: Color32 = Color32::from_rgb(240, 243, 248);
pub const MUTED: Color32 = Color32::from_rgb(148, 156, 176);
pub const OK: Color32 = Color32::from_rgb(61, 220, 132);
pub const WARN: Color32 = Color32::from_rgb(240, 180, 41);
pub const BAD: Color32 = Color32::from_rgb(232, 84, 74);
pub const LINE: Color32 = Color32::from_rgb(48, 56, 76);

pub fn apply(ctx: &egui::Context) {
    // egui defaults to the Windows theme. On a light desktop that replaces our
    // dark style and leaves text fields, buttons, and combo boxes white.
    ctx.set_theme(egui::ThemePreference::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = Color32::from_rgb(16, 18, 26);
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.widgets.inactive.bg_fill = BTN;
    visuals.widgets.hovered.bg_fill = BTN_HI;
    visuals.widgets.active.bg_fill = BTN_PRESS;
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.rounding = egui::Rounding::same(10.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(10.0);
    visuals.widgets.active.rounding = egui::Rounding::same(10.0);
    visuals.window_rounding = egui::Rounding::same(14.0);
    ctx.set_visuals(visuals.clone());
    ctx.style_mut(|style| {
        style.visuals = visuals;
    });

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(20.0));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
    ctx.set_style(style);
}

pub fn tile_color(i: usize) -> Color32 {
    const COLORS: [Color32; 8] = [
        Color32::from_rgb(214, 32, 42),
        Color32::from_rgb(0, 113, 235),
        Color32::from_rgb(17, 52, 140),
        Color32::from_rgb(120, 60, 200),
        Color32::from_rgb(0, 150, 86),
        Color32::from_rgb(210, 120, 20),
        Color32::from_rgb(40, 140, 160),
        Color32::from_rgb(90, 90, 110),
    ];
    COLORS[i % COLORS.len()]
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

pub fn with_alpha(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}
