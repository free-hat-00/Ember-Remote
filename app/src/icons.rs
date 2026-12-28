//! Vector icons drawn with the egui painter so the remote stays sharp on high-DPI displays.

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2};

#[derive(Clone, Copy, Debug)]
pub enum Icon {
    Power,
    Home,
    Back,
    Menu,
    Search,
    Up,
    Down,
    Left,
    Right,
    VolUp,
    VolDown,
    Mute,
    Play,
    Pause,
    PlayPause,
    Rewind,
    Forward,
    Stop,
    ChannelUp,
    ChannelDown,
    Settings,
    Mini,
    Expand,
    Close,
    Plus,
    Edit,
    Paste,
    Camera,
    Timer,
    Keyboard,
    Apps,
    Link,
    Collapse,
    Drag,
}

pub fn paint(painter: &egui::Painter, icon: Icon, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new((s * 0.09).clamp(1.4, 2.4), color);
    match icon {
        Icon::Power => {
            painter.circle_stroke(c + Vec2::new(0.0, s * 0.04), s * 0.28, stroke);
            painter.line_segment(
                [c + Vec2::new(0.0, -s * 0.34), c + Vec2::new(0.0, -s * 0.02)],
                stroke,
            );
        }
        Icon::Home => {
            let roof = [
                c + Vec2::new(-s * 0.32, s * 0.02),
                c + Vec2::new(0.0, -s * 0.30),
                c + Vec2::new(s * 0.32, s * 0.02),
            ];
            painter.add(Shape::line(roof.to_vec(), stroke));
            painter.rect_stroke(
                Rect::from_center_size(c + Vec2::new(0.0, s * 0.14), Vec2::new(s * 0.38, s * 0.30)),
                1.5,
                stroke,
            );
        }
        Icon::Back => chevron(painter, c, s, color, -1.0, 0.0),
        Icon::Left => chevron(painter, c, s, color, -1.0, 0.0),
        Icon::Right => chevron(painter, c, s, color, 1.0, 0.0),
        Icon::Up => chevron(painter, c, s, color, 0.0, -1.0),
        Icon::Down => chevron(painter, c, s, color, 0.0, 1.0),
        Icon::Menu => {
            for i in [-1.0, 0.0, 1.0] {
                painter.line_segment(
                    [
                        c + Vec2::new(-s * 0.26, i * s * 0.16),
                        c + Vec2::new(s * 0.26, i * s * 0.16),
                    ],
                    stroke,
                );
            }
        }
        Icon::Search => {
            painter.circle_stroke(c + Vec2::new(-s * 0.06, -s * 0.06), s * 0.20, stroke);
            painter.line_segment(
                [
                    c + Vec2::new(s * 0.08, s * 0.08),
                    c + Vec2::new(s * 0.28, s * 0.28),
                ],
                stroke,
            );
        }
        Icon::VolUp | Icon::VolDown | Icon::Mute => {
            let body = [
                c + Vec2::new(-s * 0.28, -s * 0.10),
                c + Vec2::new(-s * 0.12, -s * 0.10),
                c + Vec2::new(s * 0.04, -s * 0.24),
                c + Vec2::new(s * 0.04, s * 0.24),
                c + Vec2::new(-s * 0.12, s * 0.10),
                c + Vec2::new(-s * 0.28, s * 0.10),
            ];
            painter.add(Shape::closed_line(body.to_vec(), stroke));
            if matches!(icon, Icon::Mute) {
                painter.line_segment(
                    [c + Vec2::new(s * 0.12, -s * 0.14), c + Vec2::new(s * 0.30, s * 0.14)],
                    stroke,
                );
                painter.line_segment(
                    [c + Vec2::new(s * 0.30, -s * 0.14), c + Vec2::new(s * 0.12, s * 0.14)],
                    stroke,
                );
            } else {
                painter.circle_stroke(c + Vec2::new(s * 0.10, 0.0), s * 0.16, stroke);
                if matches!(icon, Icon::VolUp) {
                    painter.circle_stroke(c + Vec2::new(s * 0.10, 0.0), s * 0.26, stroke);
                }
            }
        }
        Icon::Play => {
            let tri = [
                c + Vec2::new(-s * 0.16, -s * 0.24),
                c + Vec2::new(s * 0.24, 0.0),
                c + Vec2::new(-s * 0.16, s * 0.24),
            ];
            painter.add(Shape::convex_polygon(tri.to_vec(), color, Stroke::NONE));
        }
        Icon::Pause => {
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(-s * 0.10, 0.0), Vec2::new(s * 0.12, s * 0.42)),
                1.5,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(s * 0.10, 0.0), Vec2::new(s * 0.12, s * 0.42)),
                1.5,
                color,
            );
        }
        Icon::PlayPause => {
            let tri = [
                c + Vec2::new(-s * 0.28, -s * 0.20),
                c + Vec2::new(-s * 0.02, 0.0),
                c + Vec2::new(-s * 0.28, s * 0.20),
            ];
            painter.add(Shape::convex_polygon(tri.to_vec(), color, Stroke::NONE));
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(s * 0.12, 0.0), Vec2::new(s * 0.08, s * 0.36)),
                1.0,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(s * 0.24, 0.0), Vec2::new(s * 0.08, s * 0.36)),
                1.0,
                color,
            );
        }
        Icon::Rewind | Icon::Forward => {
            let dir = if matches!(icon, Icon::Forward) { 1.0 } else { -1.0 };
            for ox in [-0.12, 0.12] {
                let tri = [
                    c + Vec2::new((ox - 0.12) * s * dir, -s * 0.18),
                    c + Vec2::new((ox + 0.12) * s * dir, 0.0),
                    c + Vec2::new((ox - 0.12) * s * dir, s * 0.18),
                ];
                painter.add(Shape::convex_polygon(tri.to_vec(), color, Stroke::NONE));
            }
        }
        Icon::Stop => {
            painter.rect_filled(
                Rect::from_center_size(c, Vec2::splat(s * 0.36)),
                2.0,
                color,
            );
        }
        Icon::ChannelUp => chevron(painter, c, s, color, 0.0, -1.0),
        Icon::ChannelDown => chevron(painter, c, s, color, 0.0, 1.0),
        Icon::Settings => {
            painter.circle_stroke(c, s * 0.14, stroke);
            painter.circle_stroke(c, s * 0.28, stroke);
        }
        Icon::Mini => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(s * 0.46, s * 0.34)),
                2.0,
                stroke,
            );
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(s * 0.08, s * 0.04), Vec2::new(s * 0.20, s * 0.16)),
                1.5,
                color,
            );
        }
        Icon::Expand => {
            painter.line_segment(
                [c + Vec2::new(-s * 0.22, s * 0.06), c + Vec2::new(-s * 0.22, -s * 0.22)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-s * 0.22, -s * 0.22), c + Vec2::new(s * 0.06, -s * 0.22)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(s * 0.22, -s * 0.06), c + Vec2::new(s * 0.22, s * 0.22)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(s * 0.22, s * 0.22), c + Vec2::new(-s * 0.06, s * 0.22)],
                stroke,
            );
        }
        Icon::Close => {
            painter.line_segment(
                [c + Vec2::new(-s * 0.18, -s * 0.18), c + Vec2::new(s * 0.18, s * 0.18)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(s * 0.18, -s * 0.18), c + Vec2::new(-s * 0.18, s * 0.18)],
                stroke,
            );
        }
        Icon::Plus => {
            painter.line_segment(
                [c + Vec2::new(-s * 0.20, 0.0), c + Vec2::new(s * 0.20, 0.0)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(0.0, -s * 0.20), c + Vec2::new(0.0, s * 0.20)],
                stroke,
            );
        }
        Icon::Edit => {
            painter.line_segment(
                [c + Vec2::new(-s * 0.20, s * 0.20), c + Vec2::new(s * 0.18, -s * 0.18)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(s * 0.10, -s * 0.26), c + Vec2::new(s * 0.26, -s * 0.10)],
                stroke,
            );
        }
        Icon::Paste => {
            painter.rect_stroke(
                Rect::from_center_size(c + Vec2::new(0.0, s * 0.04), Vec2::new(s * 0.36, s * 0.42)),
                2.0,
                stroke,
            );
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(0.0, -s * 0.20), Vec2::new(s * 0.18, s * 0.10)),
                1.5,
                color,
            );
        }
        Icon::Camera => {
            painter.rect_stroke(
                Rect::from_center_size(c + Vec2::new(0.0, s * 0.04), Vec2::new(s * 0.50, s * 0.34)),
                3.0,
                stroke,
            );
            painter.circle_stroke(c + Vec2::new(0.0, s * 0.04), s * 0.10, stroke);
        }
        Icon::Timer => {
            painter.circle_stroke(c + Vec2::new(0.0, s * 0.04), s * 0.26, stroke);
            painter.line_segment([c + Vec2::new(0.0, s * 0.04), c + Vec2::new(0.0, -s * 0.10)], stroke);
            painter.line_segment(
                [c + Vec2::new(-s * 0.10, -s * 0.30), c + Vec2::new(s * 0.10, -s * 0.30)],
                stroke,
            );
        }
        Icon::Keyboard => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(s * 0.56, s * 0.34)),
                2.0,
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-s * 0.16, s * 0.06), c + Vec2::new(s * 0.16, s * 0.06)],
                stroke,
            );
        }
        Icon::Apps => {
            for (dx, dy) in [(-0.14, -0.14), (0.14, -0.14), (-0.14, 0.14), (0.14, 0.14)] {
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(dx * s, dy * s), Vec2::splat(s * 0.16)),
                    2.0,
                    color,
                );
            }
        }
        Icon::Link => {
            painter.circle_stroke(c + Vec2::new(-s * 0.10, 0.0), s * 0.14, stroke);
            painter.circle_stroke(c + Vec2::new(s * 0.10, 0.0), s * 0.14, stroke);
        }
        Icon::Collapse => {
            painter.line_segment(
                [c + Vec2::new(-s * 0.16, -s * 0.10), c + Vec2::new(0.0, s * 0.12)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(s * 0.16, -s * 0.10), c + Vec2::new(0.0, s * 0.12)],
                stroke,
            );
        }
        Icon::Drag => {
            for y in [-0.16, 0.0, 0.16] {
                painter.circle_filled(c + Vec2::new(-s * 0.08, y * s), 1.6, color);
                painter.circle_filled(c + Vec2::new(s * 0.08, y * s), 1.6, color);
            }
        }
    }
}

fn chevron(painter: &egui::Painter, c: Pos2, s: f32, color: Color32, dx: f32, dy: f32) {
    let stroke = Stroke::new((s * 0.10).clamp(1.6, 2.6), color);
    if dx.abs() > dy.abs() {
        painter.line_segment(
            [
                c + Vec2::new(-dx * s * 0.10, -s * 0.20),
                c + Vec2::new(dx * s * 0.16, 0.0),
            ],
            stroke,
        );
        painter.line_segment(
            [
                c + Vec2::new(dx * s * 0.16, 0.0),
                c + Vec2::new(-dx * s * 0.10, s * 0.20),
            ],
            stroke,
        );
    } else {
        painter.line_segment(
            [
                c + Vec2::new(-s * 0.20, -dy * s * 0.10),
                c + Vec2::new(0.0, dy * s * 0.16),
            ],
            stroke,
        );
        painter.line_segment(
            [
                c + Vec2::new(0.0, dy * s * 0.16),
                c + Vec2::new(s * 0.20, -dy * s * 0.10),
            ],
            stroke,
        );
    }
}
