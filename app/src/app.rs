//! Application state, ADB job dispatch, keyboard handling, and window modes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, Vec2};

use crate::adb::{self, DeviceInfo, Job, NowPlaying, WorkerMsg};
use crate::config::{self, Config, DockEdge, Shortcut};
use crate::dock::{self, Monitor, Point, Size};
use crate::keys;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotView {
    Remote,
    Apps,
    Connect,
    Tools,
    Settings,
    Mini,
    MiniBar,
    MiniTab,
    Help,
}

impl ShotView {
    pub fn parse(s: &str) -> Self {
        match s {
            "apps" => Self::Apps,
            "connect" => Self::Connect,
            "tools" => Self::Tools,
            "settings" => Self::Settings,
            "mini" => Self::Mini,
            "mini-bar" | "minibar" => Self::MiniBar,
            "mini-tab" | "minitab" => Self::MiniTab,
            "help" => Self::Help,
            _ => Self::Remote,
        }
    }
}

pub struct LaunchOpts {
    pub screenshot_path: Option<PathBuf>,
    pub view: ShotView,
    pub demo: bool,
}

struct WindowAnim {
    started: Instant,
    duration: f32,
    from_size: Vec2,
    to_size: Vec2,
    from_pos: Pos2,
    to_pos: Pos2,
}

#[derive(Clone, Copy)]
enum ModeSwitch {
    Idle,
    ApplyChrome { to_mini: bool },
    FadeIn { started: Instant },
}

struct HoldRepeat {
    code: i32,
    name: String,
    started: Instant,
    last: Instant,
}

pub struct RemoteApp {
    pub cfg: Config,
    job_tx: Option<Sender<Job>>,
    msg_rx: Receiver<WorkerMsg>,
    pub adb_found: Option<bool>,
    pub devices: Vec<DeviceInfo>,
    pub discovered: Vec<String>,
    pub log: VecDeque<String>,
    pub pair_code: String,
    pub send_text: String,
    pub new_label: String,
    pub new_package: String,
    pub new_activity: String,
    pub pick_package: String,
    pub edit_mode: bool,
    pub edit_index: Option<usize>,
    pub text_focused: bool,
    pub last_action: String,
    pub flash_at: f64,
    screenshot_path: Option<PathBuf>,
    shot_view: ShotView,
    screenshot_sent_at: u64,
    frames: u64,
    pub demo: bool,
    pub show_connect: bool,
    pub connecting: bool,
    pub show_settings: bool,
    pub show_help: bool,
    pub show_tools: bool,
    pub show_apps_editor: bool,
    pub scroll_apps: bool,
    pub now_playing: NowPlaying,
    last_now_playing: Instant,
    pub sleep_deadline: Option<Instant>,
    pub sleep_minutes: u32,
    pub mini: bool,
    pub mini_collapsed: bool,
    last_hover: Instant,
    window_anim: Option<WindowAnim>,
    mode_switch: ModeSwitch,
    pub transition_alpha: f32,
    full_geom: Option<(Pos2, Vec2)>,
    chrome_mini: bool,
    hold: Option<HoldRepeat>,
    pub toast: Option<(String, Instant)>,
    icon_textures: HashMap<String, egui::TextureHandle>,
    icons_requested: HashSet<String>,
    reconnect_attempted: bool,
    last_reconnect_try: Instant,
    reconnect_backoff: Duration,
    last_device_check: Instant,
    pub discovered_hosts: Vec<String>,
    pub discovering: bool,
    titlebar_themed: bool,
    last_opacity: u8,
    pending_view_applied: bool,
}

impl RemoteApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: LaunchOpts) -> Self {
        let mut cfg = if opts.demo {
            let mut c = Config::default();
            c.host_port = "192.168.1.50:5555".into();
            c.device_name = "Living Room".into();
            c.selected_serial = "192.168.1.50:5555".into();
            // Screenshot/demo tiles: apps whose real icons are commonly
            // already in the local cache, so shots show real artwork.
            let mk = |label: &str, package: &str| crate::config::Shortcut {
                label: label.into(),
                package: package.into(),
                activity: String::new(),
            };
            c.shortcuts = vec![
                mk("SmartTube", "org.smarttube.stable"),
                mk("TiviMate", "ar.tvplayer.tv"),
                mk("Plex", "com.plexapp.android"),
                mk("imdTV", "org.imdtv.iptvtv"),
                mk("Finally", "com.watchfinally.app"),
                mk("BYUtv", "org.byutv.android"),
                mk("Windscribe", "com.windscribe.vpn"),
                crate::config::Shortcut {
                    label: "Settings".into(),
                    package: "com.amazon.tv.settings.v2".into(),
                    activity: "com.amazon.tv.launcher/.ui.SettingsActivity".into(),
                },
            ];
            c
        } else {
            config::load_config()
        };
        if cfg.host_port.is_empty() {
            cfg.host_port = "192.168.1.50:5555".into();
        }

        let (job_tx, job_rx) = channel::<Job>();
        let (msg_tx, msg_rx) = channel::<WorkerMsg>();
        if !opts.demo {
            std::thread::spawn(move || adb::worker_loop(job_rx, msg_tx));
        } else {
            drop(job_rx);
            drop(msg_tx);
        }

        crate::theme::apply(&cc.egui_ctx);

        // Real app icons already cached from a previous session.
        let mut icon_textures: HashMap<String, egui::TextureHandle> = HashMap::new();
        {
            // Also in demo/screenshot mode: cached icons make shots real.
            for sc in &cfg.shortcuts {
                if let Some(img) = crate::app_icons::load_cached(&sc.package) {
                    icon_textures.insert(
                        sc.package.clone(),
                        cc.egui_ctx.load_texture(
                            format!("app-icon-{}", sc.package),
                            img,
                            egui::TextureOptions::LINEAR,
                        ),
                    );
                }
            }
        }

        let start_mini = matches!(
            opts.view,
            ShotView::Mini | ShotView::MiniBar | ShotView::MiniTab
        ) || (!opts.demo && cfg.start_in_mini);

        let mut app = Self {
            cfg,
            job_tx: if opts.demo { None } else { Some(job_tx) },
            msg_rx,
            adb_found: if opts.demo { Some(true) } else { None },
            devices: if opts.demo {
                vec![DeviceInfo {
                    serial: "192.168.1.50:5555".into(),
                    state: "device".into(),
                    model: "AFTKA".into(),
                }]
            } else {
                Vec::new()
            },
            discovered: if opts.demo {
                vec![
                    "com.example.sideload.player".into(),
                    "org.videolan.vlc".into(),
                ]
            } else {
                Vec::new()
            },
            log: VecDeque::new(),
            pair_code: String::new(),
            send_text: String::new(),
            new_label: String::new(),
            new_package: String::new(),
            new_activity: String::new(),
            pick_package: String::new(),
            edit_mode: matches!(opts.view, ShotView::Apps),
            edit_index: None,
            text_focused: false,
            last_action: String::new(),
            flash_at: 0.0,
            screenshot_path: opts.screenshot_path,
            shot_view: opts.view,
            screenshot_sent_at: 0,
            frames: 0,
            demo: opts.demo,
            show_connect: matches!(opts.view, ShotView::Connect) || (!opts.demo && false),
            connecting: false,
            show_settings: matches!(opts.view, ShotView::Settings),
            show_help: matches!(opts.view, ShotView::Help),
            show_tools: matches!(opts.view, ShotView::Tools),
            show_apps_editor: matches!(opts.view, ShotView::Apps),
            scroll_apps: matches!(opts.view, ShotView::Apps),
            now_playing: if opts.demo {
                NowPlaying {
                    title: "The Expanse".into(),
                    app: "Prime Video".into(),
                    state: "Playing".into(),
                }
            } else {
                NowPlaying::default()
            },
            last_now_playing: Instant::now() - Duration::from_secs(30),
            sleep_deadline: None,
            sleep_minutes: 30,
            mini: start_mini,
            mini_collapsed: matches!(opts.view, ShotView::MiniTab),
            last_hover: Instant::now(),
            window_anim: None,
            mode_switch: ModeSwitch::Idle,
            transition_alpha: 1.0,
            full_geom: None,
            chrome_mini: false,
            hold: None,
            toast: None,
            icon_textures,
            icons_requested: HashSet::new(),
            reconnect_attempted: opts.demo,
            last_reconnect_try: Instant::now() - Duration::from_secs(60),
            reconnect_backoff: Duration::from_secs(5),
            last_device_check: Instant::now(),
            discovered_hosts: Vec::new(),
            discovering: false,
            titlebar_themed: false,
            last_opacity: 255,
            pending_view_applied: false,
        };
        if matches!(opts.view, ShotView::MiniBar) {
            app.cfg.mini.dock = DockEdge::Bottom;
        }
        if matches!(opts.view, ShotView::Connect) {
            app.show_connect = true;
        }
        if !opts.demo && !app.connected() {
            app.show_connect = true;
        }
        app
    }

    pub fn connected(&self) -> bool {
        self.demo || !self.serial().is_empty()
    }

    pub fn serial(&self) -> String {
        if self.demo {
            return "192.168.1.50:5555".into();
        }
        if !self.cfg.selected_serial.is_empty() {
            // Pinned: once a device is chosen, never silently fall back to
            // some other adb device that happens to be attached.
            if self
                .devices
                .iter()
                .any(|d| d.serial == self.cfg.selected_serial && d.state == "device")
            {
                return self.cfg.selected_serial.clone();
            }
            return String::new();
        }
        if let Some(d) = self.devices.iter().find(|d| d.state == "device") {
            return d.serial.clone();
        }
        String::new()
    }

    pub fn device_label(&self) -> String {
        if !self.cfg.device_name.trim().is_empty() {
            return self.cfg.device_name.trim().to_string();
        }
        let serial = self.serial();
        if serial.is_empty() {
            "Firestick".into()
        } else {
            serial
        }
    }

    fn send(&self, job: Job) {
        if self.demo {
            return;
        }
        if let Some(tx) = &self.job_tx {
            let _ = tx.send(job);
        }
    }

    pub fn persist(&self) {
        if !self.demo {
            config::save_config(&self.cfg);
        }
    }

    pub fn push_log(&mut self, s: String) {
        self.log.push_back(s);
        while self.log.len() > 200 {
            self.log.pop_front();
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn send_key(&mut self, code: i32, name: &str) {
        self.last_action = name.to_string();
        self.flash_at = 0.0; // set from ctx later
        if self.demo {
            self.toast(name);
            return;
        }
        self.send(Job::Key {
            serial: self.serial(),
            code,
            name: name.to_string(),
        });
        self.toast(name);
    }

    pub fn begin_hold(&mut self, code: i32, name: &str) {
        self.send_key(code, name);
        self.hold = Some(HoldRepeat {
            code,
            name: name.to_string(),
            started: Instant::now(),
            last: Instant::now(),
        });
    }

    pub fn end_hold(&mut self) {
        self.hold = None;
    }

    pub fn launch(&mut self, sc: &Shortcut) {
        self.last_action = format!("Open {}", sc.label);
        self.toast(format!("Opening {}", sc.label));
        if self.demo {
            return;
        }
        self.send(Job::Launch {
            serial: self.serial(),
            label: sc.label.clone(),
            package: sc.package.clone(),
            activity: sc.activity.clone(),
        });
    }

    /// Texture for a shortcut's real app icon, once fetched/cached.
    pub fn icon_texture(&self, package: &str) -> Option<egui::TextureId> {
        self.icon_textures.get(package).map(|t| t.id())
    }

    /// Ask the worker to fetch icons for shortcuts that don't have one yet.
    pub fn request_icons(&mut self) {
        if self.demo || !self.connected() {
            return;
        }
        let missing: Vec<String> = self
            .cfg
            .shortcuts
            .iter()
            .map(|s| s.package.clone())
            .filter(|p| !self.icon_textures.contains_key(p) && !self.icons_requested.contains(p))
            .collect();
        if missing.is_empty() {
            return;
        }
        for p in &missing {
            self.icons_requested.insert(p.clone());
        }
        self.send(Job::FetchIcons {
            serial: self.serial(),
            packages: missing,
        });
    }

    pub fn discover_now(&mut self) {
        if self.demo {
            self.discovered_hosts = vec!["192.168.1.50:5555".into()];
            return;
        }
        self.discovering = true;
        self.send(Job::Discover);
    }

    pub fn connect_now(&mut self) {
        self.connecting = true;
        self.persist();
        config::remember_device(&mut self.cfg);
        self.persist();
        if self.demo {
            self.connecting = false;
            self.toast("Connected");
            return;
        }
        self.send(Job::Connect(self.cfg.host_port.clone()));
    }

    pub fn paste_clipboard(&mut self) {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(text) if !text.trim().is_empty() => {
                self.send_text = text.clone();
                if self.demo {
                    self.toast("Pasted clipboard");
                    return;
                }
                self.send(Job::SendText {
                    serial: self.serial(),
                    text,
                });
                self.toast("Pasted to TV");
            }
            Ok(_) => self.toast("Clipboard is empty"),
            Err(_) => self.toast("Could not read clipboard"),
        }
    }

    pub fn send_typed(&mut self) {
        let text = self.send_text.clone();
        if text.trim().is_empty() {
            return;
        }
        if self.demo {
            self.toast("Typed on TV");
            return;
        }
        self.send(Job::SendText {
            serial: self.serial(),
            text,
        });
        self.toast("Typed on TV");
    }

    pub fn capture_tv(&mut self) {
        if self.demo {
            self.toast("Screenshot saved");
            return;
        }
        self.send(Job::Screenshot {
            serial: self.serial(),
        });
        self.toast("Capturing TV…");
    }

    pub fn start_sleep(&mut self, minutes: u32) {
        self.sleep_minutes = minutes;
        self.sleep_deadline = Some(Instant::now() + Duration::from_secs(minutes as u64 * 60));
        self.toast(format!("Sleep in {minutes} min"));
    }

    pub fn cancel_sleep(&mut self) {
        self.sleep_deadline = None;
        self.toast("Sleep timer cancelled");
    }

    pub fn sleep_remaining(&self) -> Option<Duration> {
        self.sleep_deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
    }

    fn drain_worker(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.msg_rx.try_recv() {
            match msg {
                WorkerMsg::Log(s) => self.push_log(s),
                WorkerMsg::AdbFound(found) => self.adb_found = Some(found),
                WorkerMsg::Devices(devs) => {
                    self.devices = devs;
                    self.request_icons();
                }
                WorkerMsg::Packages(pkgs) => self.discovered = pkgs,
                WorkerMsg::Connected { serial, host } => {
                    self.connecting = false;
                    self.reconnect_backoff = Duration::from_secs(5);
                    self.cfg.selected_serial = serial;
                    self.cfg.host_port = host;
                    config::remember_device(&mut self.cfg);
                    self.persist();
                    self.show_connect = false;
                    self.toast("Connected");
                    self.icons_requested.clear();
                    self.request_icons();
                }
                WorkerMsg::ConnectFailed(err) => {
                    self.connecting = false;
                    if !err.is_empty() {
                        self.push_log(format!("Connect failed: {err}"));
                    }
                    self.toast("Could not connect");
                }
                WorkerMsg::IconReady { package } => {
                    if let Some(img) = crate::app_icons::load_cached(&package) {
                        self.icon_textures.insert(
                            package.clone(),
                            ctx.load_texture(
                                format!("app-icon-{package}"),
                                img,
                                egui::TextureOptions::LINEAR,
                            ),
                        );
                    }
                }
                WorkerMsg::IconFailed { .. } => {}
                WorkerMsg::NowPlaying(info) => self.now_playing = info,
                WorkerMsg::Discovered(hosts) => {
                    self.discovering = false;
                    self.discovered_hosts = hosts;
                }
                WorkerMsg::ScreenshotSaved(path) => self.toast(format!("Saved {path}")),
                WorkerMsg::CommandOk(name) => {
                    self.last_action = name;
                }
                WorkerMsg::CommandFailed(err) => {
                    self.push_log(err.clone());
                    self.toast(err);
                }
            }
        }
    }

    fn tick_hold(&mut self, ctx: &egui::Context) {
        let Some(hold) = &self.hold else { return };
        let down = ctx.input(|i| i.pointer.primary_down());
        if !down {
            self.hold = None;
            return;
        }
        ctx.request_repaint();
        if hold.started.elapsed() < Duration::from_millis(380) {
            return;
        }
        if hold.last.elapsed() >= Duration::from_millis(110) {
            let code = hold.code;
            let name = hold.name.clone();
            if let Some(h) = &mut self.hold {
                h.last = Instant::now();
            }
            self.send_key(code, &name);
        }
    }

    fn tick_sleep(&mut self) {
        if let Some(deadline) = self.sleep_deadline {
            if Instant::now() >= deadline {
                self.sleep_deadline = None;
                if self.demo {
                    self.toast("Sleep");
                } else {
                    self.send(Job::Sleep {
                        serial: self.serial(),
                    });
                }
            }
        }
    }

    fn tick_now_playing(&mut self) {
        if self.demo || !self.connected() {
            return;
        }
        if self.last_now_playing.elapsed() >= Duration::from_secs(8) {
            self.last_now_playing = Instant::now();
            self.send(Job::NowPlaying {
                serial: self.serial(),
            });
        }
    }

    /// Mid-session drop recovery: if the stick vanishes (sleep, Wi-Fi
    /// hiccup), keep retrying the saved host with backoff instead of
    /// sitting apparently-connected forever. While connected, refresh
    /// the device list periodically so a drop is noticed at all.
    fn tick_reconnect(&mut self) {
        if self.demo || !self.cfg.auto_reconnect || self.cfg.host_port.trim().is_empty() {
            return;
        }
        if self.connected() {
            if self.last_device_check.elapsed() >= Duration::from_secs(20) {
                self.last_device_check = Instant::now();
                self.send(Job::ListDevices);
            }
            return;
        }
        if self.connecting && self.last_reconnect_try.elapsed() < Duration::from_secs(20) {
            return;
        }
        if self.last_reconnect_try.elapsed() >= self.reconnect_backoff {
            self.last_reconnect_try = Instant::now();
            self.reconnect_backoff =
                (self.reconnect_backoff * 2).min(Duration::from_secs(60));
            self.connecting = true;
            self.send(Job::Connect(self.cfg.host_port.clone()));
        }
    }

    fn maybe_reconnect(&mut self) {
        if self.reconnect_attempted || self.demo {
            return;
        }
        self.reconnect_attempted = true;
        if self.cfg.auto_reconnect && !self.cfg.host_port.trim().is_empty() {
            self.connecting = true;
            self.send(Job::Connect(self.cfg.host_port.clone()));
            self.send(Job::ListDevices);
        } else {
            self.send(Job::ListDevices);
        }
    }

    pub fn handle_keyboard(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::F1)) {
            self.show_help = !self.show_help;
        }
        let toggle_mini = ctx.input(|i| {
            i.key_pressed(egui::Key::M) && i.modifiers.ctrl && i.modifiers.shift
        });
        if toggle_mini {
            self.set_mini(ctx, !self.mini);
        }
        if self.text_focused {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::V) && i.modifiers.ctrl && i.modifiers.shift) {
            self.paste_clipboard();
        }

        let mut pressed: Vec<(i32, &'static str)> = Vec::new();
        let modifiers_launch = ctx.input(|i| i.modifiers.ctrl || i.modifiers.alt);
        ctx.input(|i| {
            let keys: [(egui::Key, i32, &str); 16] = [
                (egui::Key::ArrowUp, keys::DPAD_UP, "Up"),
                (egui::Key::ArrowDown, keys::DPAD_DOWN, "Down"),
                (egui::Key::ArrowLeft, keys::DPAD_LEFT, "Left"),
                (egui::Key::ArrowRight, keys::DPAD_RIGHT, "Right"),
                (egui::Key::Enter, keys::DPAD_CENTER, "OK"),
                (egui::Key::Escape, keys::BACK, "Back"),
                (egui::Key::Backspace, keys::BACK, "Back"),
                (egui::Key::Home, keys::HOME, "Home"),
                (egui::Key::PageUp, keys::CHANNEL_UP, "Channel up"),
                (egui::Key::PageDown, keys::CHANNEL_DOWN, "Channel down"),
                (egui::Key::Space, keys::MEDIA_PLAY_PAUSE, "Play / pause"),
                (egui::Key::Comma, keys::MEDIA_REWIND, "Rewind"),
                (egui::Key::Period, keys::MEDIA_FAST_FORWARD, "Fast forward"),
                (egui::Key::M, keys::MUTE, "Mute"),
                (egui::Key::Equals, keys::VOLUME_UP, "Volume up"),
                (egui::Key::Minus, keys::VOLUME_DOWN, "Volume down"),
            ];
            for (key, code, name) in keys {
                if i.key_pressed(key) {
                    pressed.push((code, name));
                }
            }
            let nums = [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
            ];
            for (idx, key) in nums.iter().enumerate() {
                if i.key_pressed(*key) {
                    pressed.push((-(idx as i32) - 1, ""));
                }
            }
        });
        for (code, name) in pressed {
            if code < 0 {
                if modifiers_launch {
                    let idx = (-code - 1) as usize;
                    if let Some(sc) = self.cfg.shortcuts.get(idx).cloned() {
                        self.launch(&sc);
                    }
                }
            } else if !(code == keys::MUTE
                && ctx.input(|i| i.modifiers.ctrl && i.modifiers.shift))
            {
                self.send_key(code, name);
            }
        }
    }

    pub fn set_mini(&mut self, ctx: &egui::Context, mini: bool) {
        if self.mini == mini || !matches!(self.mode_switch, ModeSwitch::Idle) {
            return;
        }
        if mini {
            let current_size = ctx.input(|i| {
                i.viewport()
                    .inner_rect
                    .map(|r| r.size())
                    .unwrap_or(Vec2::new(412.0, 680.0))
            });
            let current_pos = ctx.input(|i| {
                i.viewport()
                    .outer_rect
                    .map(|r| r.min)
                    .unwrap_or(Pos2::new(self.cfg.mini.x, self.cfg.mini.y))
            });
            self.full_geom = Some((current_pos, current_size));
        }
        // Switch immediately and resize in view. A short opacity dip keeps the
        // change readable without blanking the window.
        self.mode_switch = ModeSwitch::ApplyChrome { to_mini: mini };
        self.transition_alpha = 1.0;
        ctx.request_repaint();
    }

    fn apply_mini_chrome(&mut self, ctx: &egui::Context, mini: bool) {
        if self.chrome_mini == mini && self.pending_view_applied {
            // still send, chrome can drift
        }
        self.chrome_mini = mini;
        ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(!mini));
        ctx.send_viewport_cmd(egui::ViewportCommand::Transparent(mini));
        ctx.send_viewport_cmd(egui::ViewportCommand::Resizable(!mini));
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if mini {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        }));
        // Keep the minimum small until a full-size resize finishes. Raising it
        // early makes Windows clamp the window and skip the animation.
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(20.0, 20.0)));
        if !mini {
            set_window_opacity(ctx, 255);
            self.last_opacity = 255;
        }
    }

    /// All monitors' work areas.
    pub fn monitors(&self, ctx: &egui::Context) -> Vec<Monitor> {
        #[cfg(windows)]
        {
            let list = windows_monitors(ctx);
            if !list.is_empty() {
                return list;
            }
        }
        let size = ctx
            .input(|i| i.viewport().monitor_size)
            .unwrap_or(Vec2::new(1024.0, 768.0));
        vec![Monitor {
            x: 0.0,
            y: 0.0,
            w: size.x,
            h: size.y,
        }]
    }

    /// The monitor the mini window currently sits on, so docking and
    /// snapping follow it across displays.
    fn monitor(&self, ctx: &egui::Context) -> Monitor {
        let monitors = self.monitors(ctx);
        let center = ctx
            .input(|i| i.viewport().outer_rect.map(|r| r.center()))
            .unwrap_or(Pos2::new(self.cfg.mini.x + 130.0, self.cfg.mini.y + 180.0));
        monitors
            .iter()
            .copied()
            .find(|m| {
                center.x >= m.x && center.x < m.x + m.w && center.y >= m.y && center.y < m.y + m.h
            })
            .unwrap_or(monitors[0])
    }

    fn mini_target(&self, ctx: &egui::Context) -> (Size, Point) {
        let dock = if matches!(self.shot_view, ShotView::MiniBar) {
            DockEdge::Bottom
        } else {
            self.cfg.mini.dock
        };
        let size = dock::mini_size(dock, self.mini_collapsed);
        let monitor = self.monitor(ctx);
        let pos = dock::snap_position(
            Point {
                x: self.cfg.mini.x,
                y: self.cfg.mini.y,
            },
            size,
            monitor,
            if self.cfg.mini.snap { dock } else { DockEdge::Free },
        );
        (size, pos)
    }

    pub fn collapse_mini(&mut self, ctx: &egui::Context, collapsed: bool) {
        if !self.mini {
            return;
        }
        self.mini_collapsed = collapsed;
        self.cfg.mini.collapsed = collapsed;
        let (size, pos) = self.mini_target(ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(size.w, size.h)));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(pos.x, pos.y)));
        self.persist();
    }

    fn tick_mode_switch(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        match self.mode_switch {
            ModeSwitch::Idle => {
                if let Some(anim) = &self.window_anim {
                    let t = dock::ease_out_cubic(anim.started.elapsed().as_secs_f32() / anim.duration);
                    self.apply_anim_frame(ctx, frame, anim, t);
                    if t >= 1.0 {
                        self.window_anim = None;
                        if !self.mini {
                            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(320.0, 480.0)));
                        }
                    } else {
                        ctx.request_repaint();
                    }
                }
            }
            ModeSwitch::ApplyChrome { to_mini } => {
                self.mini = to_mini;
                self.mini_collapsed = false;
                self.cfg.mini.collapsed = false;
                self.apply_mini_chrome(ctx, to_mini);
                set_window_borderless(frame, to_mini);
                set_window_topmost(frame, to_mini);
                if !to_mini {
                    set_window_opacity_from_frame(frame, 255);
                    self.last_opacity = 255;
                }
                let current_size = ctx.input(|i| {
                    i.viewport()
                        .inner_rect
                        .map(|r| r.size())
                        .unwrap_or(if to_mini {
                            Vec2::new(412.0, 680.0)
                        } else {
                            Vec2::new(260.0, 360.0)
                        })
                });
                let current_pos = ctx.input(|i| {
                    i.viewport()
                        .outer_rect
                        .map(|r| r.min)
                        .unwrap_or(Pos2::new(80.0, 40.0))
                });
                let (to_pos, to_size) = if to_mini {
                    let target = self.mini_target(ctx);
                    (
                        Pos2::new(target.1.x, target.1.y),
                        Vec2::new(target.0.w, target.0.h),
                    )
                } else {
                    self.full_geom
                        .unwrap_or((Pos2::new(80.0, 40.0), Vec2::new(412.0, 680.0)))
                };
                self.window_anim = Some(WindowAnim {
                    started: Instant::now(),
                    duration: 1.25,
                    from_size: current_size,
                    to_size,
                    from_pos: current_pos,
                    to_pos,
                });
                self.mode_switch = ModeSwitch::FadeIn {
                    started: Instant::now(),
                };
                self.persist();
                ctx.request_repaint();
            }
            ModeSwitch::FadeIn { started } => {
                if let Some(anim) = &self.window_anim {
                    let t = dock::ease_out_cubic(anim.started.elapsed().as_secs_f32() / anim.duration);
                    self.apply_anim_frame(ctx, frame, anim, t);
                    if t >= 1.0 {
                        self.window_anim = None;
                        if !self.mini {
                            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(320.0, 480.0)));
                        }
                    }
                }
                let t = (started.elapsed().as_secs_f32() / 1.25).clamp(0.0, 1.0);
                // Dip, then recover, while the window is still resizing.
                self.transition_alpha = if t < 0.35 {
                    1.0 - 0.55 * (t / 0.35)
                } else {
                    0.45 + 0.55 * ((t - 0.35) / 0.65)
                };
                ctx.request_repaint();
                if t >= 1.0 && self.window_anim.is_none() {
                    self.transition_alpha = 1.0;
                    self.mode_switch = ModeSwitch::Idle;
                }
            }
        }
    }

    fn apply_anim_frame(
        &self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        anim: &WindowAnim,
        t: f32,
    ) {
        let size = Vec2::new(
            dock::lerp(anim.from_size.x, anim.to_size.x, t),
            dock::lerp(anim.from_size.y, anim.to_size.y, t),
        );
        let pos = Point {
            x: dock::lerp(anim.from_pos.x, anim.to_pos.x, t),
            y: dock::lerp(anim.from_pos.y, anim.to_pos.y, t),
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(pos.x, pos.y)));
        if self.mini {
            place_window(
                frame,
                ctx,
                pos,
                Size {
                    w: size.x,
                    h: size.y,
                },
                true,
            );
            set_window_borderless(frame, true);
        }
    }

    fn track_full_window(&mut self, ctx: &egui::Context) {
        if self.mini || self.window_anim.is_some() || !matches!(self.mode_switch, ModeSwitch::Idle) {
            return;
        }
        let Some(inner) = ctx.input(|i| i.viewport().inner_rect) else {
            return;
        };
        let size = inner.size();
        if size.x < 32.0 || size.y < 32.0 {
            return;
        }
        let pos = ctx
            .input(|i| i.viewport().outer_rect.map(|r| r.min))
            .unwrap_or(inner.min);
        let changed = self
            .full_geom
            .map(|(_, prev)| (prev.x - size.x).abs() > 0.5 || (prev.y - size.y).abs() > 0.5)
            .unwrap_or(true);
        // Remember the size the user chose. Never push that size back onto the
        // window while they are dragging an edge.
        self.full_geom = Some((pos, size));
        if changed {
            ctx.request_repaint();
        }
    }

    fn tick_window(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        install_resize_redraw(frame);
        if !self.pending_view_applied && self.frames >= 2 {
            self.pending_view_applied = true;
            if self.mini {
                self.apply_mini_chrome(ctx, true);
                let (size, pos) = self.mini_target(ctx);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(size.w, size.h)));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(pos.x, pos.y)));
                place_window(frame, ctx, pos, size, true);
                set_window_borderless(frame, true);
            }
        }

        self.tick_mode_switch(ctx, frame);

        if self.mini && matches!(self.mode_switch, ModeSwitch::Idle) && self.window_anim.is_none() {
            set_window_borderless(frame, true);
            let hovered = ctx.input(|i| i.pointer.hover_pos().is_some());
            if hovered {
                self.last_hover = Instant::now();
                if self.mini_collapsed && !self.demo {
                    // expand on hover unless screenshot wants the tab
                    if self.screenshot_path.is_none() {
                        self.collapse_mini(ctx, false);
                    }
                }
            }
            let idle = self.last_hover.elapsed() > Duration::from_millis(1400);
            let want_fade = self.cfg.mini.fade_idle && idle && !hovered && self.screenshot_path.is_none();
            let target = if want_fade { 108 } else { 255 };
            if self.last_opacity != target {
                let step = if target > self.last_opacity { 18 } else { 10 };
                self.last_opacity = if target > self.last_opacity {
                    self.last_opacity.saturating_add(step).min(target)
                } else {
                    self.last_opacity.saturating_sub(step).max(target)
                };
                set_window_opacity_from_frame(frame, self.last_opacity);
                ctx.request_repaint();
            }
            if self.cfg.mini.fade_idle && self.screenshot_path.is_none() {
                ctx.request_repaint_after(Duration::from_millis(200));
            }

            // Persist position after the user moves the window.
            if self.window_anim.is_none() && matches!(self.mode_switch, ModeSwitch::Idle) {
                if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                    let moved = (rect.min.x - self.cfg.mini.x).abs() > 1.0
                        || (rect.min.y - self.cfg.mini.y).abs() > 1.0;
                    if moved && ctx.input(|i| i.pointer.any_released()) {
                        let size = dock::mini_size(self.cfg.mini.dock, self.mini_collapsed);
                        let monitors = self.monitors(ctx);
                        let (dock_edge, snapped) = if self.cfg.mini.snap {
                            let (_, edge, snapped) = dock::snap_decision(
                                Point {
                                    x: rect.min.x,
                                    y: rect.min.y,
                                },
                                size,
                                &monitors,
                            );
                            (edge, snapped)
                        } else {
                            let monitor = self.monitor(ctx);
                            (
                                DockEdge::Free,
                                dock::clamp_to_monitor(
                                    Point {
                                        x: rect.min.x,
                                        y: rect.min.y,
                                    },
                                    size,
                                    monitor,
                                ),
                            )
                        };
                        let new_size = dock::mini_size(dock_edge, self.mini_collapsed);
                        // Re-snap with the (possibly resized) docked size so
                        // e.g. a top/bottom bar lands flush after resizing.
                        let snapped = if dock_edge == DockEdge::Free {
                            snapped
                        } else {
                            let (_, _, s) = dock::snap_decision(snapped, new_size, &monitors);
                            s
                        };
                        self.cfg.mini.dock = dock_edge;
                        self.cfg.mini.x = snapped.x;
                        self.cfg.mini.y = snapped.y;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                            new_size.w, new_size.h,
                        )));
                        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
                            snapped.x, snapped.y,
                        )));
                        self.persist();
                    } else if moved {
                        self.cfg.mini.x = rect.min.x;
                        self.cfg.mini.y = rect.min.y;
                    }
                }
            }
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot_path.clone() else {
            return;
        };
        ctx.request_repaint();
        if self.frames >= 20 && self.screenshot_sent_at == 0 {
            self.screenshot_sent_at = self.frames;
        }
        if self.screenshot_sent_at > 0 && self.frames % 8 == 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        let mut captured: Option<egui::ColorImage> = None;
        ctx.input(|i| {
            for event in &i.events {
                if let egui::Event::Screenshot { image, .. } = event {
                    captured = Some((**image).clone());
                }
            }
        });
        if let Some(img) = captured {
            save_screenshot(&path, &img);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if self.frames > 400 && self.screenshot_sent_at > 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub fn send_list_devices(&mut self) {
        self.send(Job::ListDevices);
    }

    pub fn send_disconnect(&mut self) {
        self.send(Job::Disconnect(self.cfg.host_port.clone()));
        self.cfg.selected_serial.clear();
        self.persist();
    }

    pub fn send_pair(&mut self) {
        self.send(Job::Pair {
            addr: self.cfg.host_port.clone(),
            code: self.pair_code.clone(),
        });
    }

    pub fn send_list_packages(&mut self) {
        self.send(Job::ListPackages {
            serial: self.serial(),
        });
    }
}

impl eframe::App for RemoteApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.frames += 1;
        if !self.titlebar_themed {
            self.titlebar_themed = true;
            theme_titlebar(frame);
        }
        self.drain_worker(ctx);
        self.maybe_reconnect();
        self.tick_reconnect();
        ctx.request_repaint_after(Duration::from_secs(4));
        self.tick_hold(ctx);
        self.tick_sleep();
        self.tick_now_playing();
        self.tick_window(ctx, frame);

        if self.sleep_deadline.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if self.connecting {
            ctx.request_repaint();
        }
        if let Some((_, at)) = &self.toast {
            if at.elapsed() > Duration::from_millis(1400) {
                self.toast = None;
            } else {
                ctx.request_repaint();
            }
        }

        let mut text_focused_now = false;
        if self.transition_alpha < 0.999 {
            // Drawn below; opacity is applied inside the panels.
        }
        self.track_full_window(ctx);
        if self.mini {
            crate::ui::draw_mini(self, ctx, &mut text_focused_now);
        } else {
            crate::ui::draw_full(self, ctx, &mut text_focused_now);
        }
        crate::ui::draw_overlays(self, ctx, &mut text_focused_now);

        self.text_focused = text_focused_now;
        self.handle_keyboard(ctx);
        self.handle_screenshot(ctx);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.mini || self.chrome_mini {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            crate::theme::BG.to_normalized_gamma_f32()
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.mini {
            self.cfg.start_in_mini = true;
        } else {
            self.cfg.start_in_mini = false;
        }
        self.persist();
    }
}

fn save_screenshot(path: &std::path::Path, img: &egui::ColorImage) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let (w, h) = (img.size[0] as u32, img.size[1] as u32);
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for p in img.pixels.iter() {
        bytes.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    if let Some(rgba) = image::RgbaImage::from_raw(w, h, bytes) {
        if let Err(e) = rgba.save(path) {
            eprintln!("screenshot save failed: {e}");
        } else {
            eprintln!("screenshot saved: {} {}x{}", path.display(), w, h);
        }
    }
}

fn set_window_opacity(_ctx: &egui::Context, _alpha: u8) {}

/// Paint the Windows caption true-black (matching the app body) with
/// white text, so the title bar melts into the UI instead of sitting
/// on top as a dark-gray slab. DWM has no literal caption transparency;
/// matching the background is the right way to get the look.
fn theme_titlebar(frame: &eframe::Frame) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                let hwnd = h.hwnd.get() as isize as HWND;
                unsafe {
                    // DWMWA_USE_IMMERSIVE_DARK_MODE (Win10 20H1+ fallback)
                    let dark: i32 = 1;
                    DwmSetWindowAttribute(
                        hwnd,
                        20,
                        &dark as *const i32 as *const core::ffi::c_void,
                        4,
                    );
                    // Win11: DWMWA_BORDER_COLOR=34, CAPTION_COLOR=35, TEXT_COLOR=36
                    // COLORREF is 0x00BBGGRR.
                    for (attr, color) in [(34u32, 0x0000_0000u32), (35, 0x0000_0000), (36, 0x00FF_FFFF)] {
                        DwmSetWindowAttribute(
                            hwnd,
                            attr,
                            &color as *const u32 as *const core::ffi::c_void,
                            4,
                        );
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = frame;
    }
}

fn set_window_topmost(frame: &eframe::Frame, topmost: bool) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                unsafe {
                    let insert = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
                    SetWindowPos(
                        h.hwnd.get() as isize as HWND,
                        insert,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (frame, topmost);
    }
}

fn set_window_borderless(frame: &eframe::Frame, borderless: bool) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                set_hwnd_borderless(h.hwnd.get() as isize, borderless);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (frame, borderless);
    }
}

#[cfg(windows)]
fn set_hwnd_borderless(hwnd: isize, borderless: bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP,
        WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };
    unsafe {
        let hwnd = hwnd as HWND;
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let next = if borderless {
            (style & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX))
                | WS_POPUP
                | WS_VISIBLE
        } else {
            (style & !WS_POPUP) | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_VISIBLE
        };
        if next != style {
            SetWindowLongW(hwnd, GWL_STYLE, next as i32);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

fn place_window(
    frame: &eframe::Frame,
    ctx: &egui::Context,
    pos: crate::dock::Point,
    size: crate::dock::Size,
    topmost: bool,
) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                let ppp = ctx.pixels_per_point();
                set_hwnd_rect(
                    h.hwnd.get() as isize,
                    (pos.x * ppp).round() as i32,
                    (pos.y * ppp).round() as i32,
                    (size.w * ppp).round() as i32,
                    (size.h * ppp).round() as i32,
                    topmost,
                );
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (frame, ctx, pos, size, topmost);
    }
}

#[cfg(windows)]
fn windows_monitors(ctx: &egui::Context) -> Vec<crate::dock::Monitor> {
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    unsafe extern "system" fn collect(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> i32 {
        let list = &mut *(data as *mut Vec<RECT>);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmonitor, &mut info) != 0 {
            list.push(info.rcWork);
        }
        1
    }
    let mut rects: Vec<RECT> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut rects as *mut _ as LPARAM,
        );
    }
    let ppp = ctx.pixels_per_point().max(0.1);
    rects
        .iter()
        .map(|r| crate::dock::Monitor {
            x: r.left as f32 / ppp,
            y: r.top as f32 / ppp,
            w: (r.right - r.left) as f32 / ppp,
            h: (r.bottom - r.top) as f32 / ppp,
        })
        .collect()
}

#[cfg(windows)]
fn set_hwnd_rect(hwnd: isize, x: i32, y: i32, w: i32, h: i32, topmost: bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE,
    };
    unsafe {
        let insert = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        SetWindowPos(
            hwnd as HWND,
            insert,
            x,
            y,
            w.max(20),
            h.max(20),
            SWP_NOACTIVATE,
        );
    }
}

fn set_window_opacity_from_frame(frame: &eframe::Frame, alpha: u8) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                set_hwnd_opacity(h.hwnd.get() as isize, alpha);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (frame, alpha);
    }
}

#[cfg(windows)]
fn set_hwnd_opacity(hwnd: isize, alpha: u8) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetLayeredWindowAttributes, SetWindowLongW, GWL_EXSTYLE, LWA_ALPHA,
        WS_EX_LAYERED,
    };
    unsafe {
        let hwnd = hwnd as HWND;
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as i32);
        SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
    }
}

fn install_resize_redraw(frame: &eframe::Frame) {
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows_sys::Win32::Graphics::Gdi::{RedrawWindow, RDW_INTERNALPAINT, RDW_INVALIDATE, RDW_UPDATENOW};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CallWindowProcW, SetWindowLongPtrW, GWLP_WNDPROC, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
            WM_SIZE, WM_SIZING, WNDPROC,
        };

        static INSTALLED: AtomicBool = AtomicBool::new(false);
        static OLD_PROC: AtomicIsize = AtomicIsize::new(0);

        unsafe extern "system" fn resize_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            let old = OLD_PROC.load(Ordering::SeqCst);
            let prev: WNDPROC = std::mem::transmute(old);
            let result = CallWindowProcW(prev, hwnd, msg, wparam, lparam);
            if msg == WM_SIZING || msg == WM_SIZE || msg == WM_EXITSIZEMOVE {
                // Windows runs a modal loop while an edge is dragged. Ask for an
                // immediate paint so the remote reflows with the frame instead of
                // staying clipped at the previous width.
                RedrawWindow(
                    hwnd,
                    std::ptr::null(),
                    0 as _,
                    RDW_INVALIDATE | RDW_UPDATENOW | RDW_INTERNALPAINT,
                );
            }
            if msg == WM_ENTERSIZEMOVE {
                RedrawWindow(hwnd, std::ptr::null(), 0 as _, RDW_INVALIDATE | RDW_INTERNALPAINT);
            }
            result
        }

        if INSTALLED.load(Ordering::SeqCst) {
            return;
        }
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return;
        };
        let hwnd = h.hwnd.get() as isize as HWND;
        unsafe {
            let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, resize_proc as *const () as isize);
            if prev != 0 {
                OLD_PROC.store(prev, Ordering::SeqCst);
                INSTALLED.store(true, Ordering::SeqCst);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = frame;
    }
}

// silence unused import warning on non-windows by keeping the helper
#[allow(dead_code)]
fn _keep() {
    let _ = Duration::from_millis(1);
}
