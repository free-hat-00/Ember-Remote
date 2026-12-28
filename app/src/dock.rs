//! Mini-mode dock geometry: sizes, snapping, and edge tabs.

use crate::config::DockEdge;

pub const SNAP_PX: f32 = 28.0;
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
    fn clamp_keeps_widget_on_screen() {
        let size = Size { w: 200.0, h: 200.0 };
        let p = clamp_to_monitor(Point { x: -40.0, y: 2000.0 }, size, monitor());
        assert_eq!(p.x, 0.0);
        assert_eq!(p.y, 880.0);
    }
}
