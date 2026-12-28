//! Mini-mode dock geometry: sizes, snapping, and edge tabs.

use crate::config::DockEdge;

pub const SNAP_PX: f32 = 40.0;
pub const TAB_THICKNESS: f32 = 48.0;
pub const TAB_LENGTH: f32 = 128.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn mini_size(dock: DockEdge, collapsed: bool) -> Size {
    if collapsed {
        return match dock {
            DockEdge::Top | DockEdge::Bottom => Size {
                w: TAB_LENGTH,
                h: TAB_THICKNESS,
            },
            _ => Size {
                w: TAB_THICKNESS,
                h: TAB_LENGTH,
            },
        };
    }
    match dock {
        DockEdge::Top | DockEdge::Bottom => Size { w: 640.0, h: 118.0 },
        _ => Size { w: 260.0, h: 360.0 },
    }
}

pub fn is_horizontal(dock: DockEdge) -> bool {
    matches!(dock, DockEdge::Top | DockEdge::Bottom)
}

pub fn nearest_dock(pos: Point, size: Size, monitor: Monitor) -> DockEdge {
    let left = (pos.x - monitor.x).abs();
    let right = (monitor.x + monitor.w - (pos.x + size.w)).abs();
    let top = (pos.y - monitor.y).abs();
    let bottom = (monitor.y + monitor.h - (pos.y + size.h)).abs();
    let mut best = DockEdge::Free;
    let mut best_d = SNAP_PX;
    for (edge, dist) in [
        (DockEdge::Left, left),
        (DockEdge::Right, right),
        (DockEdge::Top, top),
        (DockEdge::Bottom, bottom),
    ] {
        if dist <= best_d {
            best_d = dist;
            best = edge;
        }
    }
    best
}

pub fn snap_position(pos: Point, size: Size, monitor: Monitor, dock: DockEdge) -> Point {
    let mut x = pos.x;
    let mut y = pos.y;
    match dock {
        DockEdge::Left => x = monitor.x,
        DockEdge::Right => x = monitor.x + monitor.w - size.w,
        DockEdge::Top => y = monitor.y,
        DockEdge::Bottom => y = monitor.y + monitor.h - size.h,
        DockEdge::Free => {}
    }
    clamp_to_monitor(Point { x, y }, size, monitor)
}

/// Decide where a dragged mini window lands: the monitor it mostly
/// sits on (or the nearest one), snapped to an edge when it is within
/// SNAP_PX of one, or forced to the nearest edge when too much of it
/// hangs off-screen (<60% visible) so it can never get lost.
pub fn snap_decision(pos: Point, size: Size, monitors: &[Monitor]) -> (Monitor, DockEdge, Point) {
    let center = Point {
        x: pos.x + size.w / 2.0,
        y: pos.y + size.h / 2.0,
    };
    let monitor = monitors
        .iter()
        .copied()
        .find(|m| {
            center.x >= m.x && center.x < m.x + m.w && center.y >= m.y && center.y < m.y + m.h
        })
        .unwrap_or_else(|| {
            *monitors
                .iter()
                .min_by(|a, b| {
                    let da = (center.x - (a.x + a.w / 2.0)).powi(2)
                        + (center.y - (a.y + a.h / 2.0)).powi(2);
                    let db = (center.x - (b.x + b.w / 2.0)).powi(2)
                        + (center.y - (b.y + b.h / 2.0)).powi(2);
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or(&Monitor {
                    x: 0.0,
                    y: 0.0,
                    w: 1920.0,
                    h: 1080.0,
                })
        });
    // Visible fraction on that monitor.
    let vis_w = (pos.x + size.w).min(monitor.x + monitor.w) - pos.x.max(monitor.x);
    let vis_h = (pos.y + size.h).min(monitor.y + monitor.h) - pos.y.max(monitor.y);
    let visible = (vis_w.max(0.0) * vis_h.max(0.0)) / (size.w * size.h).max(1.0);
    let mut edge = nearest_dock(pos, size, monitor);
    if edge == DockEdge::Free && visible < 0.6 {
        // Too far off-screen: force the closest edge.
        let dists = [
            (DockEdge::Left, (pos.x - monitor.x).abs()),
            (DockEdge::Right, (monitor.x + monitor.w - (pos.x + size.w)).abs()),
            (DockEdge::Top, (pos.y - monitor.y).abs()),
            (DockEdge::Bottom, (monitor.y + monitor.h - (pos.y + size.h)).abs()),
        ];
        edge = dists
            .iter()
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|d| d.0)
            .unwrap_or(DockEdge::Right);
    }
    let snapped = snap_position(pos, size, monitor, edge);
    (monitor, edge, snapped)
}

pub fn clamp_to_monitor(pos: Point, size: Size, monitor: Monitor) -> Point {
    let max_x = (monitor.x + monitor.w - size.w).max(monitor.x);
    let max_y = (monitor.y + monitor.h - size.h).max(monitor.y);
    Point {
        x: pos.x.clamp(monitor.x, max_x),
        y: pos.y.clamp(monitor.y, max_y),
    }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor() -> Monitor {
        Monitor {
            x: 0.0,
            y: 0.0,
            w: 1920.0,
            h: 1080.0,
        }
    }

    #[test]
    fn snaps_to_right_edge() {
        let size = mini_size(DockEdge::Right, false);
        let pos = Point {
            x: 1920.0 - size.w - 10.0,
            y: 200.0,
        };
        assert_eq!(nearest_dock(pos, size, monitor()), DockEdge::Right);
        let snapped = snap_position(pos, size, monitor(), DockEdge::Right);
        assert!((snapped.x - (1920.0 - size.w)).abs() < 0.01);
    }

    #[test]
    fn collapsed_tab_is_slim() {
        let tab = mini_size(DockEdge::Left, true);
        assert_eq!(tab.w, TAB_THICKNESS);
        let bar = mini_size(DockEdge::Bottom, false);
        assert!(bar.w > bar.h);
    }

    #[test]
    fn snap_decision_uses_second_monitor() {
        let monitors = [
            monitor(),
            Monitor { x: 1920.0, y: 0.0, w: 1920.0, h: 1080.0 },
        ];
        let size = mini_size(DockEdge::Right, false);
        // Near the right edge of monitor 2.
        let pos = Point { x: 3840.0 - size.w - 12.0, y: 300.0 };
        let (m, edge, snapped) = snap_decision(pos, size, &monitors);
        assert_eq!(m.x, 1920.0);
        assert_eq!(edge, DockEdge::Right);
        assert!((snapped.x - (3840.0 - size.w)).abs() < 0.01);
    }

    #[test]
    fn snap_decision_rescues_offscreen_drag() {
        let size = mini_size(DockEdge::Right, false);
        // Mostly off the right edge: must force-snap back on screen.
        let pos = Point { x: 1920.0 - 40.0, y: 300.0 };
        let (_, edge, snapped) = snap_decision(pos, size, &[monitor()]);
        assert_eq!(edge, DockEdge::Right);
        assert!(snapped.x + size.w <= 1920.0 + 0.01);
        // Comfortably on screen, away from edges: stays free.
        let pos = Point { x: 800.0, y: 300.0 };
        let (_, edge, _) = snap_decision(pos, size, &[monitor()]);
        assert_eq!(edge, DockEdge::Free);
    }

    #[test]
    fn clamp_keeps_widget_on_screen() {
        let size = Size { w: 200.0, h: 200.0 };
        let p = clamp_to_monitor(Point { x: -40.0, y: 2000.0 }, size, monitor());
        assert_eq!(p.x, 0.0);
        assert_eq!(p.y, 880.0);
    }
}
