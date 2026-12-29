//! Full remote, mini dock, and overlay panels.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::app::RemoteApp;
use crate::config::{self, DockEdge, Shortcut};
use crate::dock;
use crate::icons::{self, Icon};
use crate::keys;
use crate::theme::{self, ACCENT, BAD, BG, BODY, CARD, MUTED, OK, PLAY, POWER, TEXT, WARN};
use crate::widgets::{self, ButtonStyle, DpadHit};

pub fn draw_full(app: &mut RemoteApp, ctx: &egui::Context, text_focused: &mut bool) {
    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(BG).inner_margin(10.0))
        .show(ctx, |ui| {
            ui.set_opacity(app.transition_alpha);
            let panel = ui.max_rect();
            theme::paint_aurora_glow(
                ui.painter(),
                Pos2::new(panel.center().x, panel.top() + panel.height() * 0.34),
                panel.width() * 0.62,
            );
            let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if app.scroll_apps {
                scroll = scroll.vertical_scroll_offset(360.0);
            }
            let content_w = ui.available_width();
            scroll.show(ui, |ui| {
                    ui.set_max_width(content_w);
                    ui.set_width(content_w);
                    header(app, ui);
                    ui.add_space(8.0);
                    if content_w >= 900.0 {
                        // Wide / fullscreen: Stream Deck dashboard reflow.
                        // Hero left, remote center, app macro grid right.
                        let gap = 18.0;
                        // Reserve room for the scrollbar so the right
                        // column (and its Edit/Done button) is not cut off.
                        let avail = content_w - 16.0;
                        let left_w = (avail * 0.30).clamp(280.0, 430.0);
                        let center_w = (avail * 0.34).clamp(320.0, 470.0);
                        let right_w = (avail - left_w - center_w - gap * 2.0).max(240.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_w, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(left_w);
                                    now_playing_strip(app, ui);
                                    ui.add_space(12.0);
                                    type_bar(app, ui, text_focused);
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(center_w, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(center_w);
                                    remote_body(app, ui);
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(right_w, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(right_w);
                                    apps_section(app, ui, text_focused);
                                    ui.add_space(8.0);
                                    footer_tools(app, ui);
                                },
                            );
                        });
                    } else {
                        now_playing_strip(app, ui);
                        ui.add_space(8.0);
                        remote_body(app, ui);
                        ui.add_space(10.0);
                        apps_section(app, ui, text_focused);
                        ui.add_space(8.0);
                        type_bar(app, ui, text_focused);
                        ui.add_space(6.0);
                        footer_tools(app, ui);
                    }
                    ui.add_space(8.0);
                });
        });
}

fn header(app: &mut RemoteApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("EMBER")
                .size(10.0)
                .color(MUTED)
                .strong(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_chip(ui, "settings", Icon::Settings, "Settings") {
                app.show_settings = !app.show_settings;
            }
            if icon_chip(ui, "mini", Icon::Mini, "Mini mode  Ctrl+Shift+M") {
                app.set_mini(ui.ctx(), true);
            }
            if icon_chip(ui, "help", Icon::Keyboard, "Keyboard shortcuts  F1") {
                app.show_help = !app.show_help;
            }
        });
    });
    ui.add_space(2.0);
    let (color, label, pulse) = status_bits(app);
    let resp = ui
        .vertical_centered(|ui| {
            ui.horizontal(|ui| {
                let total = 14.0 + app.device_label().len() as f32 * 10.5;
                ui.add_space(((ui.available_width() - total) * 0.5).max(0.0));
                widgets::status_dot(ui, color, pulse);
                ui.label(
                    RichText::new(app.device_label())
                        .size(20.0)
                        .color(TEXT)
                        .strong(),
                );
            });
            ui.label(
                RichText::new(label.to_uppercase())
                    .size(10.0)
                    .color(MUTED)
                    .strong(),
            )
            .on_hover_text("Tap to manage connection");
        })
        .response
        .interact(Sense::click());
    if resp.clicked() {
        app.show_connect = !app.show_connect;
    }
}

fn status_bits(app: &RemoteApp) -> (Color32, String, bool) {
    if app.demo {
        return (OK, "Connected".into(), false);
    }
    match app.adb_found {
        Some(false) => (BAD, "ADB not found".into(), false),
        None => (MUTED, "Checking for ADB…".into(), true),
        Some(true) if app.connecting => (WARN, "Connecting…".into(), true),
        Some(true) if app.connected() => (OK, "Connected".into(), false),
        Some(true) => (WARN, "Not connected".into(), false),
    }
}

fn connect_card(app: &mut RemoteApp, ui: &mut egui::Ui) {
    egui::Frame::none()
        .fill(CARD)
        .rounding(14.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.label(RichText::new("Connection").size(14.0).strong().color(ACCENT));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Address");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut app.cfg.host_port)
                        .desired_width(160.0)
                        .hint_text("192.168.1.50:5555"),
                );
                app.text_focused |= r.has_focus();
                if ui.button("Connect").clicked() {
                    app.connect_now();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Name");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut app.cfg.device_name)
                        .desired_width(160.0)
                        .hint_text("Living Room"),
                );
                app.text_focused |= r.has_focus();
                if ui.button("Refresh").clicked() {
                    app.send_job_list();
                }
                if ui.button("Disconnect").clicked() {
                    app.disconnect_now();
                }
            });
            ui.checkbox(&mut app.cfg.auto_reconnect, "Auto-reconnect to the last device");
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!app.discovering, egui::Button::new("Find on network"))
                    .clicked()
                {
                    app.discover_now();
                }
                if app.discovering {
                    ui.label(RichText::new("Scanning…").color(MUTED).size(12.0));
                }
            });
            if !app.discovered_hosts.is_empty() {
                ui.label(RichText::new("Found on your network").size(12.0).color(MUTED));
                for host in app.discovered_hosts.clone() {
                    if ui
                        .selectable_label(app.cfg.host_port == host, format!("Fire TV candidate  ·  {host}"))
                        .clicked()
                    {
                        app.cfg.host_port = host;
                        app.connect_now();
                    }
                }
            }
            if !app.cfg.saved_devices.is_empty() {
                ui.label(RichText::new("Saved devices").size(12.0).color(MUTED));
                let saved = app.cfg.saved_devices.clone();
                for d in saved {
                    if ui
                        .selectable_label(app.cfg.host_port == d.host_port, format!("{}  ·  {}", d.name, d.host_port))
                        .clicked()
                    {
                        app.cfg.host_port = d.host_port.clone();
                        app.cfg.device_name = d.name.clone();
                        app.cfg.selected_serial = d.serial.clone();
                        app.connect_now();
                    }
                }
            }
            if app.devices.is_empty() {
                ui.label(RichText::new("No devices yet — Connect or Refresh.").color(MUTED).size(12.0));
            } else {
                for d in app.devices.clone() {
                    let label = if d.model.is_empty() {
                        format!("{}  [{}]", d.serial, d.state)
                    } else {
                        format!("{} ({})  [{}]", d.model, d.serial, d.state)
                    };
                    if ui.selectable_label(app.serial() == d.serial, label).clicked() {
                        app.cfg.selected_serial = d.serial.clone();
                        app.persist();
                    }
                }
            }
            ui.horizontal(|ui| {
                ui.label("Pair");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut app.pair_code)
                        .desired_width(80.0)
                        .hint_text("123456"),
                );
                app.text_focused |= r.has_focus();
                if ui.button("Pair with TV").clicked() {
                    app.pair_now();
                }
            });
            ui.label(
                RichText::new("Pairing uses the host:port shown on the TV, not port 5555.")
                    .size(11.0)
                    .color(MUTED),
            );
            if app.adb_found == Some(false) {
                ui.colored_label(
                    BAD,
                    "ADB was not found. Install platform-tools, set ADB, or place adb.exe beside this app.",
                );
            }
            egui::CollapsingHeader::new("One-time Firestick setup")
                .id_salt("setup_help")
                .show(ui, |ui| {
                    ui.label("1. Settings > My Fire TV > Developer options > ADB debugging on.");
                    ui.label("2. Same Wi-Fi as this PC. IP is under About > Network.");
                    ui.label("3. Enter IP:5555 and Connect. Accept the USB debugging prompt on the TV.");
                    ui.label("4. Fire OS 8+ may need wireless pairing with the on-screen code.");
                    ui.label("Tip: reserve a fixed IP on your router so the address stays valid.");
                });
        });
}

fn now_playing_strip(app: &RemoteApp, ui: &mut egui::Ui) {
    let frame = egui::Frame::none()
        .fill(theme::with_alpha(CARD, 0.85))
        .rounding(16.0)
        .stroke(Stroke::new(1.0, theme::with_alpha(Color32::WHITE, 0.14)))
        .inner_margin(egui::Margin::symmetric(14.0, 10.0));
    let resp = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if app.now_playing.title.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new("NOW").size(10.0).color(ACCENT).strong());
                ui.label(RichText::new("Nothing playing").color(MUTED).size(12.5));
            });
            return;
        }
        ui.label(
            RichText::new(&app.now_playing.title)
                .strong()
                .size(15.0)
                .color(TEXT),
        )
        .on_hover_text(&app.now_playing.title);
        let mut sub = String::new();
        if !app.now_playing.app.is_empty() {
            sub.push_str(&app.now_playing.app);
        }
        if !app.now_playing.state.is_empty() {
            if !sub.is_empty() {
                sub.push_str(" · ");
            }
            sub.push_str(&app.now_playing.state);
        }
        if !sub.is_empty() {
            ui.label(RichText::new(sub).color(MUTED).size(12.0));
        }
        ui.add_space(6.0);
        let (bar, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 3.0),
            Sense::hover(),
        );
        ui.painter()
            .rect_filled(bar, 1.5, theme::with_alpha(Color32::WHITE, 0.12));
        theme::paint_gradient_bar(ui.painter(), bar);
    });
    let _ = resp;
}

fn remote_body(app: &mut RemoteApp, ui: &mut egui::Ui) {
    let w = ui.available_width();
    let gap = 12.0;
    // Large Back/Home/Menu stack left of the D-pad (most-used controls),
    // D-pad nudged right, one transport row underneath.
    let stack_btn = (w * 0.19).clamp(56.0, 76.0);
    let dpad_size = (w - stack_btn - gap - 8.0).clamp(170.0, 260.0);
    let total_w = stack_btn + gap + dpad_size;
    ui.horizontal(|ui| {
        ui.add_space(((w - total_w) * 0.5).max(0.0));
        ui.spacing_mut().item_spacing.x = gap;
        ui.vertical(|ui| {
            ui.set_width(stack_btn);
            let stack_h = stack_btn * 3.0 + gap * 2.0;
            ui.add_space(((dpad_size - stack_h) * 0.5).max(0.0));
            ui.spacing_mut().item_spacing.y = gap;
            big_key_btn(app, ui, "back", Icon::Back, "Back", stack_btn, keys::BACK);
            big_key_btn(app, ui, "home", Icon::Home, "Home", stack_btn, keys::HOME);
            big_key_btn(app, ui, "menu", Icon::Menu, "Menu", stack_btn, keys::MENU);
        });
        let hit = widgets::dpad(ui, dpad_size);
        apply_dpad(app, hit);
    });
    ui.add_space(14.0);
    let btn = ((w - gap * 4.0) / 5.0).clamp(44.0, 58.0);
    let row_w = btn * 5.0 + gap * 4.0;
    ui.horizontal(|ui| {
        ui.add_space(((w - row_w) * 0.5).max(0.0));
        ui.spacing_mut().item_spacing.x = gap;
        key_btn(app, ui, "power", Icon::Power, "Power", POWER, Vec2::splat(btn), keys::POWER);
        key_btn(app, ui, "rew", Icon::Rewind, "Rewind", theme::BTN, Vec2::splat(btn), keys::MEDIA_REWIND);
        key_btn(app, ui, "play", Icon::PlayPause, "Play / Pause", PLAY, Vec2::splat(btn), keys::MEDIA_PLAY_PAUSE);
        key_btn(app, ui, "ff", Icon::Forward, "Fast-forward", theme::BTN, Vec2::splat(btn), keys::MEDIA_FAST_FORWARD);
        key_btn(app, ui, "search", Icon::Search, "Search", theme::BTN, Vec2::splat(btn), keys::SEARCH);
    });
}

/// Large circle button with a proportionally larger icon, for the
/// Back/Home/Menu stack beside the D-pad.
fn big_key_btn(
    app: &mut RemoteApp,
    ui: &mut egui::Ui,
    id: &str,
    icon: Icon,
    label: &str,
    size: f32,
    code: i32,
) {
    let mut style = ButtonStyle::icon(icon, theme::BTN);
    style.icon_size = size * 0.42;
    let resp = widgets::remote_button(ui, id, Vec2::splat(size), style);
    if resp.on_hover_text(label).clicked() {
        app.send_key(code, keys::key_name(code));
    }
}

fn apps_section(app: &mut RemoteApp, ui: &mut egui::Ui, text_focused: &mut bool) {
    egui::Frame::none()
        .fill(Color32::TRANSPARENT)
        .inner_margin(egui::Margin::symmetric(2.0, 6.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Apps").size(15.0).strong().color(TEXT));
                ui.label(RichText::new("Ctrl+1–8").size(11.0).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(4.0);
                    let label = if app.edit_mode { "Done" } else { "Edit" };
                    if ui.button(label).clicked() {
                        app.edit_mode = !app.edit_mode;
                        app.show_apps_editor = app.edit_mode;
                    }
                    if icon_chip(ui, "syncapps", Icon::Apps, "Sync sideloaded apps") {
                        app.sync_packages();
                    }
                });
            });
            ui.label(
                RichText::new("Favorites and sideloaded apps. Click a tile to open it on the TV.")
                    .size(11.5)
                    .color(MUTED),
            );
            ui.add_space(4.0);
            let shortcuts = app.cfg.shortcuts.clone();
            let visible_w = (ui.clip_rect().width() - 28.0).max(120.0);
            let row_w = ui.available_width().min(visible_w);
            let gap = 8.0;
            let tile_w = tile_width(row_w);
            let cols = (((row_w + gap) / (tile_w + gap)).floor() as usize).max(1);
            let mut cells: Vec<Option<usize>> = (0..shortcuts.len()).map(Some).collect();
            cells.push(None);
            for row in cells.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let grid_w = cols as f32 * tile_w + (cols - 1) as f32 * gap;
                    ui.add_space(((row_w - grid_w) * 0.5).max(0.0));
                    for cell in row {
                        match cell {
                            Some(idx) => {
                                let sc = &shortcuts[*idx];
                                ui.vertical(|ui| {
                                    ui.set_width(tile_w);
                                    let resp = shortcut_tile(ui, *idx, &sc.label, tile_w, app.icon_texture(&sc.package));
                                    if resp.clicked() && !app.edit_mode {
                                        app.launch(sc);
                                    }
                                    if app.edit_mode {
                                        ui.horizontal(|ui| {
                                            if ui.small_button("<").clicked() && *idx > 0 {
                                                config::move_shortcut(
                                                    &mut app.cfg.shortcuts,
                                                    *idx,
                                                    *idx - 1,
                                                );
                                                app.persist();
                                            }
                                            if ui.small_button(">").clicked()
                                                && *idx + 1 < app.cfg.shortcuts.len()
                                            {
                                                config::move_shortcut(
                                                    &mut app.cfg.shortcuts,
                                                    *idx,
                                                    *idx + 1,
                                                );
                                                app.persist();
                                            }
                                            if ui.small_button("x").clicked() {
                                                app.cfg.shortcuts.remove(*idx);
                                                app.persist();
                                            }
                                        });
                                        if ui.small_button("Edit").clicked() {
                                            app.edit_index = Some(*idx);
                                            app.new_label = sc.label.clone();
                                            app.new_package = sc.package.clone();
                                            app.new_activity = sc.activity.clone();
                                        }
                                    }
                                });
                            }
                            None => {
                                let add = widgets::remote_button(
                                    ui,
                                    "tile_add",
                                    Vec2::splat(tile_w),
                                    ButtonStyle::icon(Icon::Plus, theme::BTN),
                                );
                                if add.on_hover_text("Add a shortcut").clicked() {
                                    app.edit_mode = true;
                                    app.show_apps_editor = true;
                                }
                            }
                        }
                    }
                });
                ui.add_space(gap);
            }

            if app.edit_mode || app.show_apps_editor {
                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new(if app.edit_index.is_some() {
                    "Edit shortcut"
                } else {
                    "Add a shortcut"
                }).strong());
                labeled_edit(ui, "Label", &mut app.new_label, "My app", text_focused);
                labeled_edit(ui, "Package", &mut app.new_package, "com.example.app", text_focused);
                labeled_edit(
                    ui,
                    "Activity",
                    &mut app.new_activity,
                    "optional, com.example.app/.Main",
                    text_focused,
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button(if app.edit_index.is_some() { "Save" } else { "Add" }).clicked() {
                        save_shortcut(app);
                    }
                    if ui.button("Defaults").clicked() {
                        app.cfg.shortcuts = config::default_shortcuts();
                        app.persist();
                        app.request_icons();
                    }
                    if ui.button("Sync from Firestick").clicked() {
                        app.sync_packages();
                    }
                    if ui.button("Add all synced").clicked() {
                        add_all_synced(app);
                    }
                });
                if app.discovered.is_empty() {
                    ui.label(
                        RichText::new("Sync lists third-party packages installed on the device.")
                            .size(12.0)
                            .color(MUTED),
                    );
                } else {
                    egui::ComboBox::from_id_salt("discovered_pick")
                        .selected_text(if app.pick_package.is_empty() {
                            "Pick a synced app…".to_string()
                        } else {
                            config::pretty_package(&app.pick_package)
                        })
                        .width((ui.available_width() - 8.0).clamp(140.0, 280.0))
                        .show_ui(ui, |ui| {
                            for p in app.discovered.clone() {
                                let _ = ui.selectable_value(
                                    &mut app.pick_package,
                                    p.clone(),
                                    format!("{} ({})", config::pretty_package(&p), p),
                                );
                            }
                        });
                    if ui.button("Add picked app").clicked() && !app.pick_package.is_empty() {
                        if !app.cfg.shortcuts.iter().any(|s| s.package == app.pick_package) {
                            app.cfg.shortcuts.push(Shortcut {
                                label: config::pretty_package(&app.pick_package),
                                package: app.pick_package.clone(),
                                activity: String::new(),
                            });
                            app.persist();
                            app.request_icons();
                        }
                        app.pick_package.clear();
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Mini favorites").size(12.0).color(MUTED));
                    fav_picker(app, ui, 0);
                    fav_picker(app, ui, 1);
                    fav_picker(app, ui, 2);
                });
            }
        });
}

fn fav_picker(app: &mut RemoteApp, ui: &mut egui::Ui, slot: usize) {
    let current = app
        .cfg
        .shortcuts
        .get(app.cfg.mini.favorites[slot])
        .map(|s| s.label.clone())
        .unwrap_or_else(|| "None".into());
    egui::ComboBox::from_id_salt(format!("fav{slot}"))
        .selected_text(current)
        .width(96.0)
        .show_ui(ui, |ui| {
            for (i, sc) in app.cfg.shortcuts.iter().enumerate() {
                if ui
                    .selectable_label(app.cfg.mini.favorites[slot] == i, &sc.label)
                    .clicked()
                {
                    app.cfg.mini.favorites[slot] = i;
                    app.persist();
                }
            }
        });
}

fn type_bar(app: &mut RemoteApp, ui: &mut egui::Ui, text_focused: &mut bool) {
    egui::Frame::none()
        .fill(CARD)
        .rounding(14.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let field_w = (ui.available_width() - 92.0).max(72.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut app.send_text)
                        .desired_width(field_w)
                        .hint_text("Type on the TV…"),
                );
                *text_focused |= r.has_focus();
                app.text_focused |= r.has_focus();
                if ui.button("Send").clicked() {
                    app.send_typed();
                }
                if icon_chip(ui, "paste", Icon::Paste, "Paste clipboard to TV  Ctrl+Shift+V") {
                    app.paste_clipboard();
                }
            });
        });
}

fn footer_tools(app: &mut RemoteApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        if icon_chip(ui, "tools", Icon::Timer, "Sleep, screenshot, log") {
            app.show_tools = !app.show_tools;
        }
        if let Some(left) = app.sleep_remaining() {
            let secs = left.as_secs();
            ui.label(
                RichText::new(format!("Sleep {:02}:{:02}", secs / 60, secs % 60))
                    .color(WARN)
                    .size(12.0),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !app.last_action.is_empty() {
                ui.label(RichText::new(&app.last_action).color(MUTED).size(12.0));
            }
        });
    });
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(concat!(
                "Ember v",
                env!("CARGO_PKG_VERSION"),
                " · by Eric Stevenson"
            ))
            .color(MUTED)
            .size(11.0),
        );
    });
}

fn tools_card(app: &mut RemoteApp, ui: &mut egui::Ui) {
    egui::Frame::none()
        .fill(CARD)
        .rounding(14.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.label(RichText::new("Tools").strong().color(ACCENT));
            ui.horizontal(|ui| {
                if ui.button("TV screenshot").clicked() {
                    app.capture_tv();
                }
                if ui.button("Wake").clicked() {
                    app.send_key(keys::WAKEUP, "Wake");
                }
            });
            ui.horizontal(|ui| {
                ui.label("Sleep in");
                for m in [15_u32, 30, 60, 90] {
                    if ui.button(format!("{m}m")).clicked() {
                        app.start_sleep(m);
                    }
                }
                if app.sleep_deadline.is_some() && ui.button("Cancel").clicked() {
                    app.cancel_sleep();
                }
            });
            egui::CollapsingHeader::new("Activity log")
                .id_salt("log_help")
                .show(ui, |ui| {
                    if app.log.is_empty() {
                        ui.label(RichText::new("Nothing yet.").color(MUTED));
                    } else {
                        egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                            for line in app.log.iter() {
                                ui.label(RichText::new(line.as_str()).size(12.0).monospace());
                            }
                        });
                    }
                });
        });
}

pub fn draw_mini(app: &mut RemoteApp, ctx: &egui::Context, _text_focused: &mut bool) {
    let dock_edge = app.cfg.mini.dock;
    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(Color32::TRANSPARENT))
        .show(ctx, |ui| {
            ui.set_opacity(app.transition_alpha);
            let rect = ui.max_rect();
            if app.mini_collapsed {
                draw_mini_tab(app, ui, rect, dock_edge);
                return;
            }
            let appear = ui.ctx().animate_bool_with_time(egui::Id::new("mini_appear"), true, 0.28);
            ui.painter().rect(
                rect.shrink(2.0),
                18.0,
                theme::with_alpha(BODY, 0.35 + 0.65 * appear),
                Stroke::new(1.0_f32, theme::with_alpha(Color32::WHITE, 0.16)),
            );
            theme::paint_aurora_glow(
                ui.painter(),
                rect.center(),
                rect.width().max(rect.height()) * 0.42,
            );
            if dock::is_horizontal(dock_edge) {
                draw_mini_bar(app, ui, rect);
            } else {
                draw_mini_vertical(app, ui, rect);
            }
        });
}

fn draw_mini_tab(app: &mut RemoteApp, ui: &mut egui::Ui, rect: Rect, dock_edge: DockEdge) {
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    let pill = rect.shrink(4.0);
    ui.painter().rect(
        pill,
        16.0,
        theme::with_alpha(Color32::BLACK, 0.9),
        Stroke::new(1.0_f32, theme::with_alpha(Color32::WHITE, 0.22)),
    );
    theme::paint_gradient_circle(ui.painter(), pill.center(), 13.0);
    let icon = if dock::is_horizontal(dock_edge) {
        Icon::Up
    } else {
        Icon::Left
    };
    icons::paint(
        ui.painter(),
        icon,
        Rect::from_center_size(pill.center(), Vec2::splat(14.0)),
        Color32::WHITE,
    );
    if resp.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if resp.clicked() {
        app.collapse_mini(ui.ctx(), false);
    } else if resp.hovered() && !app.demo {
        app.collapse_mini(ui.ctx(), false);
    }
}

fn mini_chrome_row(app: &mut RemoteApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let grip = ui.allocate_response(Vec2::new(22.0, 22.0), Sense::click_and_drag());
        icons::paint(ui.painter(), Icon::Drag, grip.rect, MUTED);
        if grip.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        widgets::status_dot(
            ui,
            if app.connected() { OK } else { WARN },
            app.connecting,
        );
        ui.label(RichText::new(app.device_label()).size(12.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_chip(ui, "expand", Icon::Expand, "Full remote") {
                app.set_mini(ui.ctx(), false);
            }
            if icon_chip(ui, "collapse", Icon::Collapse, "Collapse to edge tab") {
                app.collapse_mini(ui.ctx(), true);
            }
        });
    });
}

fn draw_mini_vertical(app: &mut RemoteApp, ui: &mut egui::Ui, rect: Rect) {
    ui.allocate_ui_at_rect(rect.shrink(10.0), |ui| {
        mini_chrome_row(app, ui);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let btn = 52.0;
            ui.add_space(((ui.available_width() - (btn * 3.0 + 20.0)) * 0.5).max(0.0));
            big_key_btn(app, ui, "m_back", Icon::Back, "Back", btn, keys::BACK);
            key_btn(app, ui, "m_play", Icon::PlayPause, "Play / Pause", PLAY, Vec2::splat(btn), keys::MEDIA_PLAY_PAUSE);
            big_key_btn(app, ui, "m_home", Icon::Home, "Home", btn, keys::HOME);
        });
        ui.add_space(4.0);
        ui.vertical_centered(|ui| {
            let hit = widgets::dpad(ui, 148.0);
            apply_dpad(app, hit);
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let fav = 64.0;
            let row_w = fav * 3.0 + 16.0;
            ui.add_space(((ui.available_width() - row_w) * 0.5).max(0.0));
            mini_fav(app, ui, 0, fav);
            mini_fav(app, ui, 1, fav);
            mini_fav(app, ui, 2, fav);
        });
    });
}

fn draw_mini_bar(app: &mut RemoteApp, ui: &mut egui::Ui, rect: Rect) {
    ui.allocate_ui_at_rect(rect.shrink2(Vec2::new(10.0, 8.0)), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let grip = ui.allocate_response(Vec2::new(18.0, 96.0), Sense::click_and_drag());
            icons::paint(ui.painter(), Icon::Drag, grip.rect, MUTED);
            if grip.drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            ui.vertical(|ui| {
                ui.set_width(250.0);
                ui.horizontal(|ui| {
                    widgets::status_dot(ui, if app.connected() { OK } else { WARN }, app.connecting);
                    ui.label(RichText::new(app.device_label()).size(12.0).strong());
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    big_key_btn(app, ui, "b_back", Icon::Back, "Back", 48.0, keys::BACK);
                    key_btn(app, ui, "b_play", Icon::PlayPause, "Play / Pause", PLAY, Vec2::splat(48.0), keys::MEDIA_PLAY_PAUSE);
                    big_key_btn(app, ui, "b_home", Icon::Home, "Home", 48.0, keys::HOME);
                });
            });
            let hit = widgets::dpad(ui, 96.0);
            apply_dpad(app, hit);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    if icon_chip(ui, "b_expand", Icon::Expand, "Full remote") {
                        app.set_mini(ui.ctx(), false);
                    }
                    if icon_chip(ui, "b_collapse", Icon::Collapse, "Collapse to edge tab") {
                        app.collapse_mini(ui.ctx(), true);
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    mini_fav(app, ui, 0, 46.0);
                    mini_fav(app, ui, 1, 46.0);
                    mini_fav(app, ui, 2, 46.0);
                });
            });
        });
    });
}

fn mini_fav(app: &mut RemoteApp, ui: &mut egui::Ui, slot: usize, size: f32) {
    let idx = app.cfg.mini.favorites[slot];
    if let Some(sc) = app.cfg.shortcuts.get(idx).cloned() {
        if let Some(tex) = app.icon_texture(&sc.package) {
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
            ui.painter().rect(
                rect,
                10.0,
                theme::tile_color(idx),
                Stroke::new(1.0_f32, theme::with_alpha(Color32::WHITE, 0.16)),
            );
            let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.7));
            ui.painter().image(
                tex,
                icon_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            if resp.on_hover_text(&sc.label).clicked() {
                app.launch(&sc);
            }
            return;
        }
        let resp = widgets::remote_button(
            ui,
            format!("mfav{slot}"),
            Vec2::splat(size),
            ButtonStyle {
                fill: theme::tile_color(idx),
                icon: None,
                label: Some(sc.label.clone()),
                rounding: 10.0,
                icon_size: 14.0,
            },
        );
        if resp.clicked() {
            app.launch(&sc);
        }
    }
}

pub fn draw_overlays(app: &mut RemoteApp, ctx: &egui::Context, text_focused: &mut bool) {
    if app.show_connect {
        egui::Window::new("Connection")
            .collapsible(false)
            .resizable(false)
            .frame(egui::Frame::window(&ctx.style()).fill(CARD).stroke(Stroke::new(1.0_f32, theme::LINE)))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                connect_card(app, ui);
                if ui.button("Close").clicked() {
                    app.show_connect = false;
                }
            });
    }
    if app.show_settings {
        egui::Window::new("Settings")
            .collapsible(false)
            .resizable(false)
            .frame(egui::Frame::window(&ctx.style()).fill(CARD).stroke(Stroke::new(1.0_f32, theme::LINE)))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.checkbox(&mut app.cfg.auto_reconnect, "Auto-reconnect on launch");
                ui.checkbox(&mut app.cfg.mini.fade_idle, "Fade mini remote when the mouse is away");
                ui.checkbox(&mut app.cfg.mini.snap, "Snap mini remote to screen edges");
                ui.checkbox(&mut app.cfg.start_in_mini, "Start in mini mode");
                ui.label(RichText::new("Mini mode stays on top, remembers its dock, and can collapse to a slim edge tab.").size(12.0).color(MUTED));
                if ui.button("Close").clicked() {
                    app.persist();
                    app.show_settings = false;
                }
            });
    }
    if app.show_tools {
        egui::Window::new("Tools")
            .collapsible(false)
            .resizable(false)
            .frame(egui::Frame::window(&ctx.style()).fill(CARD).stroke(Stroke::new(1.0_f32, theme::LINE)))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                tools_card(app, ui);
                if ui.button("Close").clicked() {
                    app.show_tools = false;
                }
            });
    }
    if app.show_help {
        egui::Window::new("Keyboard")
            .collapsible(false)
            .resizable(false)
            .frame(egui::Frame::window(&ctx.style()).fill(CARD).stroke(Stroke::new(1.0_f32, theme::LINE)))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Arrows = D-pad · Enter = OK · Esc / Backspace = Back · Home = Home");
                ui.label("Space = Play/Pause · , = Rewind · . = Fast forward · M = Mute");
                ui.label("= / − = Volume · PgUp / PgDn = Channel");
                ui.label("Ctrl or Alt + 1–8 = open app shortcut");
                ui.label("Ctrl+Shift+M = mini mode · Ctrl+Shift+V = paste clipboard to TV");
                ui.label("F1 = this overlay");
                if ui.button("Close").clicked() {
                    app.show_help = false;
                }
            });
    }
    if let Some((msg, _)) = &app.toast {
        egui::Area::new(egui::Id::new("toast"))
            .anchor(
                if app.mini {
                    egui::Align2::CENTER_BOTTOM
                } else {
                    egui::Align2::CENTER_TOP
                },
                if app.mini { [0.0, -10.0] } else { [0.0, 52.0] },
            )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(Color32::from_rgb(20, 24, 34))
                    .rounding(16.0)
                    .stroke(Stroke::new(1.0_f32, ACCENT))
                    .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                    .show(ui, |ui| {
                        ui.set_min_width(120.0);
                        ui.label(RichText::new(msg).strong().color(TEXT));
                    });
            });
    }
    let _ = text_focused;
}

fn apply_dpad(app: &mut RemoteApp, hit: Option<DpadHit>) {
    match hit {
        Some(DpadHit::Up) => app.send_key(keys::DPAD_UP, "Up"),
        Some(DpadHit::Down) => app.send_key(keys::DPAD_DOWN, "Down"),
        Some(DpadHit::Left) => app.send_key(keys::DPAD_LEFT, "Left"),
        Some(DpadHit::Right) => app.send_key(keys::DPAD_RIGHT, "Right"),
        Some(DpadHit::Ok) => app.send_key(keys::DPAD_CENTER, "OK"),
        None => {}
    }
}

fn key_btn(
    app: &mut RemoteApp,
    ui: &mut egui::Ui,
    id: &str,
    icon: Icon,
    label: &str,
    fill: Color32,
    size: Vec2,
    code: i32,
) {
    let resp = widgets::remote_button(ui, id, size, ButtonStyle::icon(icon, fill));
    let resp = if label.is_empty() {
        resp
    } else {
        resp.on_hover_text(label)
    };
    if resp.clicked() {
        app.send_key(code, keys::key_name(code));
    }
}

fn hold_btn(
    app: &mut RemoteApp,
    ui: &mut egui::Ui,
    id: &str,
    icon: Icon,
    label: &str,
    fill: Color32,
    size: Vec2,
    code: i32,
) {
    let resp = widgets::remote_button(ui, id, size, ButtonStyle::icon(icon, fill));
    let resp = if label.is_empty() {
        resp
    } else {
        resp.on_hover_text(label)
    };
    if resp.is_pointer_button_down_on() {
        // First frame of the press sends once; later frames repeat after a delay.
        if ui.input(|i| i.pointer.primary_pressed()) {
            app.begin_hold(code, keys::key_name(code));
        }
        ui.ctx().request_repaint();
    }
}

fn icon_chip(ui: &mut egui::Ui, id: &str, icon: Icon, tip: &str) -> bool {
    let resp = widgets::remote_button(ui, id, Vec2::splat(32.0), ButtonStyle::icon(icon, theme::BTN));
    resp.on_hover_text(tip).clicked()
}

fn tile_width(available: f32) -> f32 {
    if available >= 520.0 {
        108.0
    } else if available >= 360.0 {
        100.0
    } else {
        ((available - 8.0) / 2.0).clamp(92.0, 120.0)
    }
}

fn shortcut_tile(
    ui: &mut egui::Ui,
    idx: usize,
    label: &str,
    width: f32,
    icon: Option<egui::TextureId>,
) -> egui::Response {
    let size = Vec2::splat(width);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let id = egui::Id::new(("shortcut-tile", idx));
    let hover = ui.ctx().animate_bool(id.with("hover"), response.hovered());
    let fill = theme::lerp_color(theme::tile_color(idx), Color32::WHITE, hover * 0.08);
    ui.painter().rect(
        rect,
        14.0,
        fill,
        Stroke::new(1.0_f32, theme::with_alpha(Color32::WHITE, 0.08 + hover * 0.12)),
    );
    if let Some(tex) = icon {
        // Real app icon instead of the name; name lives in the tooltip.
        let side = (width * 0.62).clamp(40.0, 72.0);
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(side));
        ui.painter().image(
            tex,
            icon_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        // No icon fetched yet: monogram + name so the tile is still usable.
        let initial: String = label.chars().take(1).collect::<String>().to_uppercase();
        let galley = ui.ctx().fonts(|fonts| {
            fonts.layout_no_wrap(
                initial,
                egui::FontId::proportional(20.0),
                TEXT,
            )
        });
        let pos = Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5 - 8.0,
        );
        ui.painter().galley(pos, galley, TEXT);
        let text_w = (width - 14.0).max(24.0);
        let mut job = egui::text::LayoutJob::simple(
            label.to_string(),
            egui::FontId::proportional(10.5),
            theme::with_alpha(TEXT, 0.85),
            text_w,
        );
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        job.halign = egui::Align::Center;
        let galley = ui.ctx().fonts(|fonts| fonts.layout_job(job));
        let pos = Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.bottom() - galley.size().y - 5.0,
        );
        ui.painter().galley(pos, galley, TEXT);
    }
    response.on_hover_text(label)
}

fn labeled_edit(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    hint: &str,
    text_focused: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.add_sized(
            Vec2::new(64.0, 22.0),
            egui::Label::new(RichText::new(label).color(MUTED).size(13.0)),
        );
        let width = (ui.available_width() - 4.0).max(80.0);
        let r = ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(width)
                .hint_text(hint)
                .margin(egui::Margin::symmetric(8.0, 6.0)),
        );
        *text_focused |= r.has_focus();
    });
}

fn save_shortcut(app: &mut RemoteApp) {
    let pkg = app.new_package.trim().to_string();
    if pkg.is_empty() {
        return;
    }
    let label = if app.new_label.trim().is_empty() {
        config::pretty_package(&pkg)
    } else {
        app.new_label.trim().to_string()
    };
    let sc = Shortcut {
        label,
        package: pkg,
        activity: app.new_activity.trim().to_string(),
    };
    if let Some(idx) = app.edit_index {
        if idx < app.cfg.shortcuts.len() {
            app.cfg.shortcuts[idx] = sc;
        }
        app.edit_index = None;
    } else {
        app.cfg.shortcuts.push(sc);
    }
    app.new_label.clear();
    app.new_package.clear();
    app.new_activity.clear();
    app.request_icons();
    app.persist();
}

fn add_all_synced(app: &mut RemoteApp) {
    let have: Vec<String> = app.cfg.shortcuts.iter().map(|s| s.package.clone()).collect();
    for p in app.discovered.clone() {
        if !have.contains(&p) {
            app.cfg.shortcuts.push(Shortcut {
                label: config::pretty_package(&p),
                package: p,
                activity: String::new(),
            });
        }
    }
    app.persist();
    app.request_icons();
}

impl RemoteApp {
    pub fn send_job_list(&mut self) {
        if self.demo {
            self.toast("Demo devices");
            return;
        }
        self.send_list_devices();
    }

    pub fn disconnect_now(&mut self) {
        if self.demo {
            self.toast("Disconnected");
            return;
        }
        self.send_disconnect();
    }

    pub fn pair_now(&mut self) {
        if self.demo {
            self.toast("Paired");
            return;
        }
        self.send_pair();
    }

    pub fn sync_packages(&mut self) {
        if self.demo {
            self.toast("Synced demo apps");
            return;
        }
        self.send_list_packages();
    }
}

#[allow(dead_code)]
fn _pos() -> Pos2 {
    Pos2::ZERO
}
