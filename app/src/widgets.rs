//! Animated remote controls: hover, press, and command-flash feedback.

use eframe::egui::{self, Color32, Id, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use crate::icons::{self, Icon};
use crate::theme::{self, ACCENT, BTN, BTN_HI, BTN_PRESS, TEXT};

pub struct ButtonStyle {
    pub fill: Color32,
    pub icon: Option<Icon>,
    pub label: Option<String>,
    pub rounding: f32,
    pub icon_size: f32,
}

impl ButtonStyle {
    pub fn icon(icon: Icon, fill: Color32) -> Self {
        Self {
            fill,
            icon: Some(icon),
            label: None,
            rounding: 14.0,
            icon_size: 22.0,
        }
    }

    pub fn labeled(icon: Icon, label: impl Into<String>, fill: Color32) -> Self {
        Self {
            fill,
            icon: Some(icon),
            label: Some(label.into()),
            rounding: 14.0,
            icon_size: 18.0,
        }
    }
}

pub fn remote_button(ui: &mut Ui, id_salt: impl std::hash::Hash, size: Vec2, style: ButtonStyle) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let id = Id::new(id_salt);
    let hover = ui.ctx().animate_bool(id.with("hover"), response.hovered());
    let press = ui.ctx().animate_bool(id.with("press"), response.is_pointer_button_down_on());
    let flash = ui.ctx().animate_bool_with_time(id.with("flash"), false, 0.18);
    let _ = flash;

    let fill = if press > 0.01 {
        theme::lerp_color(style.fill, BTN_PRESS, press)
    } else {
        theme::lerp_color(style.fill, BTN_HI, hover * 0.85)
    };
    let shrink = 1.0 - press * 0.045;
    let draw = Rect::from_center_size(rect.center(), rect.size() * shrink);
    let rounding = if (draw.width() - draw.height()).abs() < 1.0 {
        draw.width() * 0.5
    } else {
        style.rounding
    };
    ui.painter().rect(
        draw,
        rounding,
        fill,
        Stroke::new(1.0, theme::with_alpha(Color32::WHITE, 0.14 + hover * 0.18)),
    );
    if hover > 0.01 {
        ui.painter().rect_stroke(
            draw.expand(1.0),
            rounding + 1.0,
            Stroke::new(1.2, theme::with_alpha(ACCENT, hover * 0.55)),
        );
    }

    let icon_color = TEXT;
    if let Some(icon) = style.icon {
        if let Some(label) = &style.label {
            let icon_rect = Rect::from_center_size(
                Pos2::new(draw.center().x, draw.center().y - 8.0),
                Vec2::splat(style.icon_size),
            );
            icons::paint(ui.painter(), icon, icon_rect, icon_color);
            ui.painter().text(
                Pos2::new(draw.center().x, draw.bottom() - 11.0),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(10.5),
                theme::MUTED,
            );
        } else {
            let icon_rect = Rect::from_center_size(draw.center(), Vec2::splat(style.icon_size));
            icons::paint(ui.painter(), icon, icon_rect, icon_color);
        }
    } else if let Some(label) = &style.label {
        ui.painter().text(
            draw.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(13.0),
            TEXT,
        );
    }
    response
}

pub fn flash_button(ui: &mut Ui, id_salt: impl std::hash::Hash + Copy, fired: bool) {
    if fired {
        ui.ctx()
            .animate_bool_with_time(Id::new(id_salt).with("flash"), true, 0.01);
    }
}

pub fn dpad(ui: &mut Ui, diameter: f32) -> Option<DpadHit> {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());
    let center = rect.center();
    let radius = diameter * 0.5;
    let painter = ui.painter();
    theme::paint_aurora_glow(painter, center, radius * 1.25);
    painter.circle_filled(center, radius, theme::with_alpha(Color32::BLACK, 0.55));
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.2, theme::with_alpha(Color32::WHITE, 0.35)),
    );
    theme::paint_gradient_circle(painter, center, radius * 0.34);

    let pointer = response.interact_pointer_pos();
    let mut hover_dir = None;
    if let Some(pos) = pointer {
        hover_dir = hit_dir(center, radius, pos);
    }

    for (dir, icon, offset) in [
        (DpadHit::Up, Icon::Up, Vec2::new(0.0, -radius * 0.62)),
        (DpadHit::Down, Icon::Down, Vec2::new(0.0, radius * 0.62)),
        (DpadHit::Left, Icon::Left, Vec2::new(-radius * 0.62, 0.0)),
        (DpadHit::Right, Icon::Right, Vec2::new(radius * 0.62, 0.0)),
    ] {
        let hot = hover_dir == Some(dir);
        let col = if hot { ACCENT } else { theme::with_alpha(TEXT, 0.85) };
        icons::paint(
            painter,
            icon,
            Rect::from_center_size(center + offset, Vec2::splat(diameter * 0.16)),
            col,
        );
    }
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        "OK",
        egui::FontId::proportional((diameter * 0.13).clamp(12.0, 18.0)),
        Color32::WHITE,
    );

    if response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            return hit_dir(center, radius, pos);
        }
    }
    if response.drag_stopped() {
        if let Some(pos) = response.interact_pointer_pos() {
            let delta = pos - center;
            if delta.length() > radius * 0.28 {
                return Some(dir_from_delta(delta));
            }
        }
    }
    let _ = BTN;
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DpadHit {
    Up,
    Down,
    Left,
    Right,
    Ok,
}

fn hit_dir(center: Pos2, radius: f32, pos: Pos2) -> Option<DpadHit> {
    let delta = pos - center;
    let dist = delta.length();
    if dist > radius {
        return None;
    }
    if dist < radius * 0.34 {
        return Some(DpadHit::Ok);
    }
    Some(dir_from_delta(delta))
}

fn dir_from_delta(delta: Vec2) -> DpadHit {
    if delta.x.abs() > delta.y.abs() {
        if delta.x < 0.0 {
            DpadHit::Left
        } else {
            DpadHit::Right
        }
    } else if delta.y < 0.0 {
        DpadHit::Up
    } else {
        DpadHit::Down
    }
}

pub fn status_dot(ui: &mut Ui, color: Color32, pulse: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let glow = if pulse {
        ui.ctx().request_repaint();
        0.45 + 0.55 * ((t * 4.0).sin() * 0.5 + 0.5)
    } else {
        1.0
    };
    ui.painter()
        .circle_filled(rect.center(), 4.2, theme::with_alpha(color, glow));
    if pulse {
        ui.painter().circle_stroke(
            rect.center(),
            6.0 + glow * 1.5,
            Stroke::new(1.0, theme::with_alpha(color, 0.35 * glow)),
        );
    }
}
