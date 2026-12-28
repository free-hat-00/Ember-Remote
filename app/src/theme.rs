//! Visual tokens for the remote.

use eframe::egui::{self, Color32, FontId, TextStyle};

// Fire OLED: true-black base, hairline outlines, Fire orange + Prime blue.
pub const BG: Color32 = Color32::from_rgb(0, 0, 0);
pub const BODY: Color32 = Color32::from_rgb(4, 5, 9);
pub const CARD: Color32 = Color32::from_rgb(10, 12, 19);
pub const CARD_HI: Color32 = Color32::from_rgb(18, 21, 32);
pub const BTN: Color32 = Color32::from_rgb(8, 10, 16);
pub const BTN_HI: Color32 = Color32::from_rgb(22, 26, 40);
pub const BTN_PRESS: Color32 = Color32::from_rgb(16, 20, 34);
pub const ACCENT: Color32 = Color32::from_rgb(255, 153, 0); // Fire orange
pub const ACCENT_DIM: Color32 = Color32::from_rgb(190, 105, 0);
pub const AURORA_GREEN: Color32 = Color32::from_rgb(255, 190, 70); // amber
pub const AURORA_BLUE: Color32 = Color32::from_rgb(0, 168, 225); // Prime blue
pub const AURORA_VIOLET: Color32 = Color32::from_rgb(0, 85, 175); // deep Prime blue
pub const POWER: Color32 = Color32::from_rgb(120, 32, 38);
pub const PLAY: Color32 = Color32::from_rgb(120, 62, 4);
pub const TEXT: Color32 = Color32::from_rgb(242, 245, 250);
pub const MUTED: Color32 = Color32::from_rgb(138, 146, 164);
pub const OK: Color32 = Color32::from_rgb(61, 220, 132);
pub const WARN: Color32 = Color32::from_rgb(240, 180, 41);
pub const BAD: Color32 = Color32::from_rgb(232, 84, 74);
pub const LINE: Color32 = Color32::from_rgb(42, 48, 64);

pub fn apply(ctx: &egui::Context) {
    // egui defaults to the Windows theme. On a light desktop that replaces our
    // dark style and leaves text fields, buttons, and combo boxes white.
    ctx.set_theme(egui::ThemePreference::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = Color32::from_rgb(6, 7, 12);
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
    // Dark OLED tiles with a faint brand tint, not saturated blocks.
    const COLORS: [Color32; 8] = [
        Color32::from_rgb(38, 14, 18),
        Color32::from_rgb(10, 26, 48),
        Color32::from_rgb(12, 20, 44),
        Color32::from_rgb(30, 18, 52),
        Color32::from_rgb(10, 36, 28),
        Color32::from_rgb(42, 28, 12),
        Color32::from_rgb(10, 34, 42),
        Color32::from_rgb(24, 26, 34),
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

/// Fire gradient: amber -> Fire orange -> Prime blue -> deep blue.
pub fn aurora_color(t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.45 {
        lerp_color(AURORA_GREEN, ACCENT, t / 0.45)
    } else if t < 0.75 {
        lerp_color(ACCENT, AURORA_BLUE, (t - 0.45) / 0.30)
    } else {
        lerp_color(AURORA_BLUE, AURORA_VIOLET, (t - 0.75) / 0.25)
    }
}

/// Soft fire glow: layered translucent discs, orange left / Prime blue right.
pub fn paint_aurora_glow(painter: &egui::Painter, center: egui::Pos2, radius: f32) {
    for (offset, color) in [
        (egui::vec2(-radius * 0.35, 0.0), ACCENT),
        (egui::vec2(radius * 0.35, 0.0), AURORA_VIOLET),
    ] {
        for i in (1..=10).rev() {
            let f = i as f32 / 10.0;
            painter.circle_filled(
                center + offset,
                radius * f,
                with_alpha(color, 0.016 * (1.0 - f) + 0.004),
            );
        }
    }
}

/// Circle filled with a left-to-right aurora gradient (triangle-fan mesh).
pub fn paint_gradient_circle(painter: &egui::Painter, center: egui::Pos2, radius: f32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, aurora_color(0.5));
    let steps = 48;
    for i in 0..=steps {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        let pos = center + egui::vec2(a.cos(), a.sin()) * radius;
        let t = (pos.x - (center.x - radius)) / (radius * 2.0);
        mesh.colored_vertex(pos, aurora_color(t));
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Rounded bar filled with a left-to-right aurora gradient.
pub fn paint_gradient_bar(painter: &egui::Painter, rect: egui::Rect) {
    let segments = 24;
    for i in 0..segments {
        let f0 = i as f32 / segments as f32;
        let f1 = (i + 1) as f32 / segments as f32;
        let seg = egui::Rect::from_min_max(
            egui::pos2(rect.left() + rect.width() * f0, rect.top()),
            egui::pos2(rect.left() + rect.width() * f1 + 0.5, rect.bottom()),
        );
        painter.rect_filled(seg, 0.0, aurora_color((f0 + f1) * 0.5));
    }
}
