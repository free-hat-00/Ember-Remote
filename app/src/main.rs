//! Ember - desktop Fire TV remote.
// No terminal window behind the app in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//!
//! Talks to a Fire TV / Firestick on the same network over ADB.
//! All ADB work runs on a background thread; the UI never blocks on it.

mod adb;
mod app_icons;
mod app;
mod config;
mod dock;
mod icons;
mod keys;
mod theme;
mod ui;
mod widgets;

use std::path::PathBuf;

use eframe::egui;

use crate::app::{LaunchOpts, RemoteApp, ShotView};

fn parse_args() -> LaunchOpts {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot_path = None;
    let mut view = ShotView::Remote;
    let mut demo = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--screenshot" if i + 1 < args.len() => {
                screenshot_path = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--view" if i + 1 < args.len() => {
                view = ShotView::parse(&args[i + 1]);
                i += 1;
            }
            "--demo" => demo = true,
            _ => {}
        }
        i += 1;
    }
    if screenshot_path.is_some() {
        demo = true;
    }
    LaunchOpts {
        screenshot_path,
        view,
        demo,
    }
}

fn main() -> eframe::Result<()> {
    let opts = parse_args();
    let screenshot_mode = opts.screenshot_path.is_some();
    let start_mini = matches!(
        opts.view,
        ShotView::Mini | ShotView::MiniBar | ShotView::MiniTab
    );

    let (w, h) = if start_mini {
        match opts.view {
            ShotView::MiniBar => (640.0, 118.0),
            ShotView::MiniTab => (48.0, 128.0),
            _ => (260.0, 360.0),
        }
    } else if screenshot_mode {
        // Taller so README shots include the full app grid.
        (412.0, 1060.0)
    } else {
        (412.0, 680.0)
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([w, h])
        .with_min_inner_size(if start_mini { [20.0, 20.0] } else { [320.0, 480.0] })
        .with_title("Ember")
        .with_transparent(start_mini)
        .with_decorations(!start_mini);
    if start_mini {
        viewport = viewport.with_always_on_top().with_resizable(false);
    }
    if let Ok(img) = image::load_from_memory(include_bytes!("../assets/icon.png")) {
        let rgba = img.to_rgba8();
        let (iw, ih) = rgba.dimensions();
        viewport = viewport.with_icon(egui::IconData {
            rgba: rgba.into_raw(),
            width: iw,
            height: ih,
        });
    }
    if screenshot_mode {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    if screenshot_mode {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::ActiveEventLoopExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }

    eframe::run_native(
        "Ember",
        options,
        Box::new(move |cc| Ok(Box::new(RemoteApp::new(cc, opts)))),
    )
}
