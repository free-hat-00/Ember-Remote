//! Desktop Firestick remote.
//!
//! Talks to a Fire TV / Firestick on the same network over ADB
//! (`adb connect <ip>:5555`, then `adb shell input keyevent ...`).
//! All ADB work runs on a background thread; the UI never blocks on it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use eframe::egui;
use egui::{Color32, RichText, Vec2};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Shortcut {
    label: String,
    package: String,
    #[serde(default)]
    activity: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, Default)]
struct Config {
    #[serde(default)]
    host_port: String,
    #[serde(default)]
    device_name: String,
    #[serde(default)]
    selected_serial: String,
    #[serde(default)]
    shortcuts: Vec<Shortcut>,
}

fn default_shortcuts() -> Vec<Shortcut> {
    let mk = |label: &str, package: &str| Shortcut {
        label: label.into(),
        package: package.into(),
        activity: String::new(),
    };
    vec![
        mk("Netflix", "com.netflix.ninja"),
        mk("Prime Video", "com.amazon.amazonvideo"),
        mk("Disney+", "com.disney.disneyplus"),
        mk("YouTube", "com.amazon.firetv.youtube"),
        mk("Hulu", "com.hulu.plus"),
        mk("Apple TV", "com.apple.atve.amazon.appletv"),
        mk("Plex", "com.plexapp.android"),
        mk("Kodi", "org.xbmc.kodi"),
    ]
}

fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("firestick-remote.json");
            // Prefer the exe folder; fall back to cwd if it isn't writable.
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
                use std::io::Write;
                let _ = f.flush();
                return p;
            }
        }
    }
    PathBuf::from("firestick-remote.json")
}

fn load_config() -> Config {
    let path = config_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(mut cfg) = serde_json::from_str::<Config>(&text) {
            if cfg.shortcuts.is_empty() {
                cfg.shortcuts = default_shortcuts();
            }
            return cfg;
        }
    }
    Config {
        shortcuts: default_shortcuts(),
        ..Default::default()
    }
}

fn save_config(cfg: &Config) {
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(config_path(), text);
    }
}

// ---------------------------------------------------------------- ADB layer

#[derive(Debug, Clone)]
struct DeviceInfo {
    serial: String,
    state: String,
    model: String,
}

enum Job {
    Connect(String),
    Disconnect(String),
    Pair { addr: String, code: String },
    ListDevices,
    Key { serial: String, code: i32, name: String },
    SendText { serial: String, text: String },
    Launch { serial: String, label: String, package: String, activity: String },
    ListPackages { serial: String },
}

enum WorkerMsg {
    Log(String),
    Devices(Vec<DeviceInfo>),
    Packages(Vec<String>),
    AdbFound(bool),
}

fn find_adb() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("ADB") {
        if !p.trim().is_empty() {
            candidates.push(PathBuf::from(p));
        }
    }
    candidates.push(PathBuf::from("adb"));
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(format!(
            r"{local}\Android\Sdk\platform-tools\adb.exe"
        )));
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        candidates.push(PathBuf::from(format!(
            r"{home}\AppData\Local\Android\Sdk\platform-tools\adb.exe"
        )));
        candidates.push(PathBuf::from(format!(
            "{home}/Android/Sdk/platform-tools/adb"
        )));
        candidates.push(PathBuf::from(format!("{home}/platform-tools/adb.exe")));
        candidates.push(PathBuf::from(format!("{home}/platform-tools/adb")));
    }
    candidates.push(PathBuf::from(r"C:\platform-tools\adb.exe"));
    candidates.push(PathBuf::from("platform-tools/adb.exe"));
    candidates.push(PathBuf::from("platform-tools/adb"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("adb.exe"));
            candidates.push(dir.join("adb"));
            candidates.push(dir.join("platform-tools").join("adb.exe"));
            candidates.push(dir.join("platform-tools").join("adb"));
        }
    }
    for c in candidates {
        if c.components().count() == 1 {
            // Bare name: rely on PATH; verify by asking it to run.
            if adb_version_output(&c).is_some() {
                return Some(c);
            }
        } else if c.is_file() {
            return Some(c);
        }
    }
    None
}

fn adb_version_output(adb: &Path) -> Option<String> {
    let out = Command::new(adb).arg("version").output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").to_string())
    } else {
        None
    }
}

fn run_adb(adb: &Path, args: &[String]) -> (bool, String) {
    match Command::new(adb).args(args).output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).to_string();
            let err = String::from_utf8_lossy(&out.stderr).to_string();
            if !err.trim().is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(err.trim());
            }
            (out.status.success(), text.trim().to_string())
        }
        Err(e) => (false, format!("could not run {}: {e}", adb.display())),
    }
}

fn adb_shell(adb: &Path, serial: &str, shell_cmd: &str) -> (bool, String) {
    let mut args = vec!["-s".to_string(), serial.to_string(), "shell".to_string()];
    args.push(shell_cmd.to_string());
    run_adb(adb, &args)
}

fn parse_devices(text: &str) -> Vec<DeviceInfo> {
    let mut devices = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("* daemon") || line == "List of devices attached" {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(serial), Some(state)) = (parts.next(), parts.next()) else {
            continue;
        };
        let mut model = String::new();
        for tok in parts {
            if let Some(m) = tok.strip_prefix("model:") {
                model = m.replace('_', " ");
            }
        }
        devices.push(DeviceInfo {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
        });
    }
    devices
}

fn pretty_package(pkg: &str) -> String {
    let last = pkg.rsplit('.').next().unwrap_or(pkg);
    let mut out = String::new();
    for (i, ch) in last.chars().enumerate() {
        if ch == '_' || ch == '-' {
            out.push(' ');
        } else if i == 0 {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() { pkg.to_string() } else { out }
}

fn worker_loop(rx: Receiver<Job>, tx: Sender<WorkerMsg>) {
    let adb = find_adb();
    match &adb {
        Some(p) => {
            let v = adb_version_output(p).unwrap_or_else(|| "found".into());
            let _ = tx.send(WorkerMsg::AdbFound(true));
            let _ = tx.send(WorkerMsg::Log(format!("ADB found: {} ({v})", p.display())));
        }
        None => {
            let _ = tx.send(WorkerMsg::AdbFound(false));
            let _ = tx.send(WorkerMsg::Log(
                "ADB not found. Install Android platform-tools, or put adb.exe next to this app / in platform-tools\\ next to it.".into(),
            ));
        }
    }
    let Some(adb) = adb else {
        // Keep draining so the UI does not block; jobs just report the problem.
        while rx.recv().is_ok() {
            let _ = tx.send(WorkerMsg::Log("No ADB available — see the connection help below.".into()));
        }
        return;
    };

    while let Ok(job) = rx.recv() {
        match job {
            Job::Connect(addr) => {
                let addr = addr.trim().to_string();
                if addr.is_empty() {
                    let _ = tx.send(WorkerMsg::Log("Enter the Firestick IP address first (e.g. 192.168.1.50:5555).".into()));
                    continue;
                }
                let target = if addr.contains(':') { addr.clone() } else { format!("{addr}:5555") };
                let (ok, out) = run_adb(&adb, &["connect".into(), target.clone()]);
                let _ = tx.send(WorkerMsg::Log(format!(
                    "adb connect {target}: {}",
                    if out.is_empty() { if ok { "ok" } else { "failed" }.to_string() } else { out }
                )));
                let (_, devs) = run_adb(&adb, &["devices".into(), "-l".into()]);
                let _ = tx.send(WorkerMsg::Devices(parse_devices(&devs)));
            }
            Job::Disconnect(addr) => {
                let addr = addr.trim().to_string();
                let target = if addr.contains(':') || addr.is_empty() { addr.clone() } else { format!("{addr}:5555") };
                if target.is_empty() {
                    let _ = tx.send(WorkerMsg::Log("Nothing to disconnect — enter the address or pick a device and use Refresh.".into()));
                } else {
                    let (_, out) = run_adb(&adb, &["disconnect".into(), target]);
                    let _ = tx.send(WorkerMsg::Log(format!("disconnect: {out}")));
                }
                let (_, devs) = run_adb(&adb, &["devices".into(), "-l".into()]);
                let _ = tx.send(WorkerMsg::Devices(parse_devices(&devs)));
            }
            Job::Pair { addr, code } => {
                let addr = addr.trim().to_string();
                let code = code.trim().to_string();
                if addr.is_empty() || code.is_empty() {
                    let _ = tx.send(WorkerMsg::Log("Pairing needs the pairing address (host:port) and the 6-digit code from the TV.".into()));
                    continue;
                }
                let (ok, out) = run_adb(&adb, &["pair".into(), addr, code]);
                let _ = tx.send(WorkerMsg::Log(format!(
                    "adb pair: {}",
                    if out.is_empty() { if ok { "paired".into() } else { "failed".into() } } else { out }
                )));
                let (_, devs) = run_adb(&adb, &["devices".into(), "-l".into()]);
                let _ = tx.send(WorkerMsg::Devices(parse_devices(&devs)));
            }
            Job::ListDevices => {
                let (ok, out) = run_adb(&adb, &["devices".into(), "-l".into()]);
                if ok {
                    let devs = parse_devices(&out);
                    let _ = tx.send(WorkerMsg::Log(format!("Found {} device(s).", devs.len())));
                    let _ = tx.send(WorkerMsg::Devices(devs));
                } else {
                    let _ = tx.send(WorkerMsg::Log(format!("adb devices failed: {out}")));
                }
            }
            Job::Key { serial, code, name } => {
                if serial.is_empty() {
                    let _ = tx.send(WorkerMsg::Log("No device selected — connect to your Firestick first.".into()));
                    continue;
                }
                let (ok, out) = adb_shell(&adb, &serial, &format!("input keyevent {code}"));
                if !ok {
                    let _ = tx.send(WorkerMsg::Log(format!("{name} failed: {out}")));
                }
            }
            Job::SendText { serial, text } => {
                if serial.is_empty() {
                    let _ = tx.send(WorkerMsg::Log("No device selected — connect first.".into()));
                    continue;
                }
                if text.is_empty() {
                    continue;
                }
                let escaped = text.replace('\'', "'\\''");
                let (ok, out) = adb_shell(&adb, &serial, &format!("input text '{escaped}'"));
                let _ = tx.send(WorkerMsg::Log(if ok {
                    format!("Sent text: {text}")
                } else {
                    format!("Send text failed: {out}")
                }));
            }
            Job::Launch { serial, label, package, activity } => {
                if serial.is_empty() {
                    let _ = tx.send(WorkerMsg::Log("No device selected — connect first.".into()));
                    continue;
                }
                launch_app(&adb, &serial, &label, &package, &activity, &tx);
            }
            Job::ListPackages { serial } => {
                if serial.is_empty() {
                    let _ = tx.send(WorkerMsg::Log("No device selected — connect first.".into()));
                    continue;
                }
                let (ok, out) = adb_shell(&adb, &serial, "pm list packages -3");
                if ok {
                    let pkgs: Vec<String> = out
                        .lines()
                        .filter_map(|l| l.trim().strip_prefix("package:").map(|s| s.to_string()))
                        .collect();
                    let _ = tx.send(WorkerMsg::Log(format!("{} sideloaded/third-party apps on the device.", pkgs.len())));
                    let _ = tx.send(WorkerMsg::Packages(pkgs));
                } else {
                    let _ = tx.send(WorkerMsg::Log(format!("Listing apps failed: {out}")));
                }
            }
        }
    }
}

fn launch_app(adb: &Path, serial: &str, label: &str, package: &str, activity: &str, tx: &Sender<WorkerMsg>) {
    let notify = |s: String| {
        let _ = tx.send(WorkerMsg::Log(s));
    };
    if package.trim().is_empty() {
        notify(format!("{label}: no package set."));
        return;
    }
    let target_activity = if !activity.trim().is_empty() {
        activity.trim().to_string()
    } else {
        // Resolve the launcher activity, then start it directly.
        let resolve_cmd = format!(
            "cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.LAUNCHER {package}"
        );
        let (_, out) = adb_shell(adb, serial, &resolve_cmd);
        out.lines()
            .map(|l| l.trim())
            .filter(|l| l.contains('/') && !l.contains(' '))
            .last()
            .unwrap_or("")
            .to_string()
    };
    if !target_activity.is_empty() {
        let (ok, out) = adb_shell(adb, serial, &format!("am start -n {target_activity}"));
        if ok && !out.to_lowercase().contains("error") {
            notify(format!("Opening {label}…"));
            return;
        }
        notify(format!("{label}: am start said: {out} — trying monkey…"));
    }
    let (ok, out) = adb_shell(
        adb,
        serial,
        &format!("monkey -p {package} -c android.intent.category.LAUNCHER 1"),
    );
    if ok && !out.to_lowercase().contains("no activities") && !out.to_lowercase().contains("error") {
        notify(format!("Opening {label}…"));
    } else {
        notify(format!("{label}: could not launch {package}. Is it installed? ({})", out.lines().last().unwrap_or("")));
    }
}

// ------------------------------------------------------------------- the app

struct RemoteApp {
    cfg: Config,
    job_tx: Option<Sender<Job>>,
    msg_rx: Receiver<WorkerMsg>,
    adb_found: Option<bool>,
    devices: Vec<DeviceInfo>,
    discovered: Vec<String>,
    log: VecDeque<String>,
    pair_code: String,
    send_text: String,
    new_label: String,
    new_package: String,
    new_activity: String,
    pick_package: String,
    edit_mode: bool,
    text_focused: bool,
    last_key_name: String,
    screenshot_path: Option<PathBuf>,
    screenshot_sent_at: u64,
    frames: u64,
}

impl RemoteApp {
    fn new(cc: &eframe::CreationContext<'_>, screenshot_path: Option<PathBuf>) -> Self {
        let mut cfg = load_config();
        if cfg.host_port.is_empty() {
            cfg.host_port = "192.168.1.50:5555".into();
        }
        let (job_tx, job_rx) = channel::<Job>();
        let (msg_tx, msg_rx) = channel::<WorkerMsg>();
        std::thread::spawn(move || worker_loop(job_rx, msg_tx));
        // Short poll for the worker's first messages so the header is right on frame 1.
        std::thread::sleep(Duration::from_millis(10));

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(17, 20, 28);
        visuals.window_fill = Color32::from_rgb(24, 28, 38);
        visuals.override_text_color = Some(Color32::from_rgb(232, 235, 242));
        visuals.selection.bg_fill = Color32::from_rgb(255, 153, 0);
        visuals.selection.stroke = egui::Stroke::new(1.0, Color32::from_rgb(255, 153, 0));
        cc.egui_ctx.set_visuals(visuals);

        RemoteApp {
            cfg,
            job_tx: Some(job_tx),
            msg_rx,
            adb_found: None,
            devices: Vec::new(),
            discovered: Vec::new(),
            log: VecDeque::new(),
            pair_code: String::new(),
            send_text: String::new(),
            new_label: String::new(),
            new_package: String::new(),
            new_activity: String::new(),
            pick_package: String::new(),
            edit_mode: false,
            text_focused: false,
            last_key_name: String::new(),
            screenshot_path,
            screenshot_sent_at: 0,
            frames: 0,
        }
    }

    fn push_log(&mut self, s: String) {
        self.log.push_back(s);
        while self.log.len() > 200 {
            self.log.pop_front();
        }
    }

    fn send(&self, job: Job) {
        if let Some(tx) = &self.job_tx {
            let _ = tx.send(job);
        }
    }

    fn serial(&self) -> String {
        if !self.cfg.selected_serial.is_empty() {
            return self.cfg.selected_serial.clone();
        }
        if let Some(d) = self.devices.iter().find(|d| d.state == "device") {
            return d.serial.clone();
        }
        String::new()
    }

    fn send_key(&mut self, code: i32, name: &str) {
        self.last_key_name = name.to_string();
        self.send(Job::Key {
            serial: self.serial(),
            code,
            name: name.to_string(),
        });
    }

    fn persist(&self) {
        save_config(&self.cfg);
    }

    fn drain_worker(&mut self) {
        while let Ok(msg) = self.msg_rx.try_recv() {
            match msg {
                WorkerMsg::Log(s) => self.push_log(s),
                WorkerMsg::AdbFound(found) => self.adb_found = Some(found),
                WorkerMsg::Devices(devs) => {
                    if !devs.is_empty() && !self.cfg.selected_serial.is_empty()
                        && !devs.iter().any(|d| d.serial == self.cfg.selected_serial)
                    {
                        // Keep the user's pick; they may be mid-reconnect.
                    }
                    self.devices = devs;
                }
                WorkerMsg::Packages(pkgs) => {
                    self.discovered = pkgs;
                }
            }
        }
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        if self.text_focused {
            return;
        }
        // Collect first (immutable borrow of ctx ends), then act.
        let mut pressed: Vec<(i32, &'static str)> = Vec::new();
        let modifiers_ctrl = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let modifiers_alt = ctx.input(|i| i.modifiers.alt);
        ctx.input(|i| {
            let keys: [(egui::Key, i32, &str); 24] = [
                (egui::Key::ArrowUp, 19, "Up"),
                (egui::Key::ArrowDown, 20, "Down"),
                (egui::Key::ArrowLeft, 21, "Left"),
                (egui::Key::ArrowRight, 22, "Right"),
                (egui::Key::Enter, 23, "OK"),
                (egui::Key::Escape, 4, "Back"),
                (egui::Key::Backspace, 4, "Back"),
                (egui::Key::Home, 3, "Home"),
                (egui::Key::PageUp, 166, "Channel up"),
                (egui::Key::PageDown, 167, "Channel down"),
                (egui::Key::Space, 85, "Play / pause"),
                (egui::Key::Comma, 89, "Rewind"),
                (egui::Key::Period, 90, "Fast forward"),
                (egui::Key::M, 164, "Mute"),
                (egui::Key::Equals, 24, "Volume up"),
                (egui::Key::Minus, 25, "Volume down"),
                (egui::Key::Num1, -1, ""),
                (egui::Key::Num2, -2, ""),
                (egui::Key::Num3, -3, ""),
                (egui::Key::Num4, -4, ""),
                (egui::Key::Num5, -5, ""),
                (egui::Key::Num6, -6, ""),
                (egui::Key::Num7, -7, ""),
                (egui::Key::Num8, -8, ""),
            ];
            for (key, code, name) in keys {
                if i.key_pressed(key) {
                    pressed.push((code, name));
                }
            }
        });
        for (code, name) in pressed {
            if code < 0 {
                if modifiers_ctrl || modifiers_alt {
                    let idx = (-code - 1) as usize;
                    if let Some(sc) = self.cfg.shortcuts.get(idx).cloned() {
                        self.launch(&sc);
                    }
                }
            } else {
                self.send_key(code, name);
            }
        }
    }

    fn launch(&mut self, sc: &Shortcut) {
        self.push_log(format!("Launching {} ({})…", sc.label, sc.package));
        self.send(Job::Launch {
            serial: self.serial(),
            label: sc.label.clone(),
            package: sc.package.clone(),
            activity: sc.activity.clone(),
        });
    }
}

fn big_button(ui: &mut egui::Ui, text: &str, fill: Color32, size: Vec2) -> bool {
    ui.add_sized(
        size,
        egui::Button::new(RichText::new(text).size(16.0).strong())
            .fill(fill)
            .rounding(10.0),
    )
    .clicked()
}

fn pad_button(ui: &mut egui::Ui, text: &str, fill: Color32) -> bool {
    big_button(ui, text, fill, Vec2::new(92.0, 54.0))
}

impl eframe::App for RemoteApp {
    // eframe 0.29: update signature.
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        self.drain_worker();
        if self.screenshot_path.is_some() {
            ctx.request_repaint();
        }

        const C_CARD: Color32 = Color32::from_rgb(28, 32, 44);
        const C_BTN: Color32 = Color32::from_rgb(52, 59, 78);
        const C_BTN2: Color32 = Color32::from_rgb(38, 44, 62);
        const C_ACCENT: Color32 = Color32::from_rgb(255, 153, 0);
        const C_RED: Color32 = Color32::from_rgb(178, 44, 44);
        const C_GREEN: Color32 = Color32::from_rgb(43, 122, 64);
        const C_MUTED: Color32 = Color32::from_rgb(160, 168, 188);

        let mut text_focused_now = false;

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::from_rgb(17, 20, 28)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().min(430.0));
                        ui.vertical_centered(|ui| {
                            // ----- header -----
                            ui.add_space(10.0);
                            ui.label(RichText::new("FIRESTICK REMOTE").size(24.0).strong().color(Color32::WHITE));
                            ui.label(RichText::new("Control your Firestick from this computer").size(12.5).color(C_MUTED));
                            ui.add_space(4.0);
                            let (dot, status) = match self.adb_found {
                                Some(false) => (Color32::from_rgb(220, 70, 60), "ADB not found".to_string()),
                                Some(true) => {
                                    if self.serial().is_empty() {
                                        (Color32::from_rgb(230, 170, 30), "Not connected".to_string())
                                    } else {
                                        (Color32::from_rgb(70, 200, 110), format!("Connected: {}", self.serial()))
                                    }
                                }
                                None => (C_MUTED, "Checking for ADB…".to_string()),
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(dot).size(15.0));
                                ui.label(RichText::new(status).size(13.0).strong());
                                if !self.last_key_name.is_empty() {
                                    ui.label(RichText::new(format!("· last: {}", self.last_key_name)).color(C_MUTED).size(12.0));
                                }
                            });

                            // ----- connection card -----
                            ui.add_space(8.0);
                            egui::Frame::none().fill(C_CARD).rounding(14.0).inner_margin(12.0).show(ui, |ui| {
                                ui.set_width(390.0);
                                ui.label(RichText::new("Connection").size(15.0).strong().color(C_ACCENT));
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label("Firestick:");
                                    let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.host_port).desired_width(170.0).hint_text("192.168.1.50:5555"));
                                    text_focused_now |= r.has_focus();
                                    if ui.button("Connect").clicked() {
                                        self.persist();
                                        self.send(Job::Connect(self.cfg.host_port.clone()));
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Name:");
                                    let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.device_name).desired_width(170.0).hint_text("e.g. Living room TV"));
                                    text_focused_now |= r.has_focus();
                                    if ui.button("Refresh devices").clicked() {
                                        self.send(Job::ListDevices);
                                    }
                                    if ui.button("Disconnect").clicked() {
                                        self.send(Job::Disconnect(self.cfg.host_port.clone()));
                                    }
                                });
                                if self.devices.is_empty() {
                                    ui.label(RichText::new("No devices found yet — press Refresh devices, then Connect above.").color(C_MUTED).size(12.0));
                                } else {
                                    for d in self.devices.clone() {
                                        let label = if d.model.is_empty() {
                                            d.serial.clone()
                                        } else {
                                            format!("{} ({})", d.model, d.serial)
                                        };
                                        let mut selected = self.serial() == d.serial;
                                        if ui.selectable_label(selected, format!("{label}  [{state}]", state = d.state)).clicked() {
                                            self.cfg.selected_serial = d.serial.clone();
                                            self.persist();
                                            selected = true;
                                        }
                                        let _ = selected;
                                    }
                                }
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label("Pair code:");
                                    let r = ui.add(egui::TextEdit::singleline(&mut self.pair_code).desired_width(90.0).hint_text("123456"));
                                    text_focused_now |= r.has_focus();
                                    if ui.button("Pair with TV").clicked() {
                                        self.send(Job::Pair {
                                            addr: self.cfg.host_port.clone(),
                                            code: self.pair_code.clone(),
                                        });
                                    }
                                });
                                ui.label(RichText::new("Pairing address is the host:port shown on the TV during wireless pairing (different port from 5555).").color(C_MUTED).size(11.0));
                                if self.adb_found == Some(false) {
                                    ui.add_space(4.0);
                                    ui.colored_label(Color32::from_rgb(240, 120, 110),
                                        "ADB was not found. Install Android platform-tools and either put adb on PATH, set the ADB environment variable, or place adb.exe beside this app (or in a platform-tools folder beside it).");
                                }
                                egui::CollapsingHeader::new("One-time Firestick setup")
                                    .id_salt("setup_help")
                                    .show(ui, |ui| {
                                        ui.label("1. On the Firestick: Settings > My Fire TV > Developer options > turn on ADB debugging (and Apps from Unknown Sources if you sideload).");
                                        ui.label("2. It must be on the same Wi-Fi/network as this computer. Find its IP under Settings > My Fire TV > About > Network.");
                                        ui.label("3. Enter IP:5555 above and press Connect. Accept the 'Allow USB debugging?' prompt on the TV.");
                                        ui.label("4. Newer Fire TV OS: Settings > Remotes & Bluetooth Devices > Remote Settings is not needed — wireless ADB pairing (above) works on Fire OS 8+. Older models use Connect directly.");
                                        ui.label("Tip: give the Firestick a fixed IP (router DHCP reservation) so this address stays valid.");
                                    });
                            });

                            // ----- remote pad -----
                            ui.add_space(10.0);
                            egui::Frame::none().fill(C_CARD).rounding(14.0).inner_margin(12.0).show(ui, |ui| {
                                ui.set_width(390.0);
                                ui.vertical_centered(|ui| {
                                    ui.horizontal(|ui| {
                                        if pad_button(ui, "Power", C_RED) { self.send_key(26, "Power"); }
                                        let mic = ui.add_enabled(false, egui::Button::new(RichText::new("Voice").size(16.0).strong()).fill(C_BTN2).rounding(10.0).min_size(Vec2::new(92.0, 54.0)));
                                        mic.on_hover_text("Voice control needs Fire TV voice pairing, which ADB keyevents cannot do. Use Search instead.");
                                        if pad_button(ui, "Search", C_BTN) { self.send_key(84, "Search"); }
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if pad_button(ui, "Back", C_BTN) { self.send_key(4, "Back"); }
                                        if pad_button(ui, "Home", C_BTN) { self.send_key(3, "Home"); }
                                        if pad_button(ui, "Menu", C_BTN) { self.send_key(82, "Menu"); }
                                    });
                                    ui.add_space(8.0);
                                    // D-pad
                                    ui.horizontal(|ui| {
                                        ui.add_space(96.0);
                                        if big_button(ui, "^", C_BTN, Vec2::new(92.0, 54.0)) { self.send_key(19, "Up"); }
                                    });
                                    ui.horizontal(|ui| {
                                        if big_button(ui, "<", C_BTN, Vec2::new(92.0, 54.0)) { self.send_key(21, "Left"); }
                                        if big_button(ui, "OK", C_ACCENT, Vec2::new(92.0, 54.0)) { self.send_key(23, "OK"); }
                                        if big_button(ui, ">", C_BTN, Vec2::new(92.0, 54.0)) { self.send_key(22, "Right"); }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.add_space(96.0);
                                        if big_button(ui, "v", C_BTN, Vec2::new(92.0, 54.0)) { self.send_key(20, "Down"); }
                                    });
                                    ui.add_space(8.0);
                                    ui.label(RichText::new("Volume").size(12.0).color(C_MUTED).strong());
                                    ui.horizontal(|ui| {
                                        if pad_button(ui, "Vol -", C_BTN2) { self.send_key(25, "Volume down"); }
                                        if pad_button(ui, "Mute", C_BTN2) { self.send_key(164, "Mute"); }
                                        if pad_button(ui, "Vol +", C_BTN2) { self.send_key(24, "Volume up"); }
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if pad_button(ui, "<<", C_BTN2) { self.send_key(89, "Rewind"); }
                                        if pad_button(ui, "Play / Pause", C_GREEN) { self.send_key(85, "Play / pause"); }
                                        if pad_button(ui, ">>", C_BTN2) { self.send_key(90, "Fast forward"); }
                                    });
                                    ui.horizontal(|ui| {
                                        if pad_button(ui, "CH -", C_BTN2) { self.send_key(167, "Channel down"); }
                                        if pad_button(ui, "CH +", C_BTN2) { self.send_key(166, "Channel up"); }
                                        if pad_button(ui, "Stop", C_BTN2) { self.send_key(86, "Stop"); }
                                    });
                                });
                            });

                            // ----- app shortcuts -----
                            ui.add_space(10.0);
                            egui::Frame::none().fill(C_CARD).rounding(14.0).inner_margin(12.0).show(ui, |ui| {
                                ui.set_width(390.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("App shortcuts").size(15.0).strong().color(C_ACCENT));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let label = if self.edit_mode { "Done editing" } else { "Edit apps" };
                                        if ui.button(label).clicked() {
                                            self.edit_mode = !self.edit_mode;
                                        }
                                    });
                                });
                                ui.label(RichText::new("Click to open on the Firestick. Ctrl/Alt + 1-8 also works.").color(C_MUTED).size(12.0));
                                ui.add_space(6.0);
                                if self.cfg.shortcuts.is_empty() {
                                    ui.label("No shortcuts yet — press Edit apps and add one below.");
                                }
                                let shortcuts = self.cfg.shortcuts.clone();
                                egui::Grid::new("app_tiles").num_columns(4).spacing([8.0, 8.0]).show(ui, |ui| {
                                    for (idx, sc) in shortcuts.iter().enumerate() {
                                        let initial: String = sc.label.chars().take(1).collect::<String>().to_uppercase();
                                        let bg = tile_color(idx);
                                        let mut tile_clicked = false;
                                        let mut remove_clicked = false;
                                        ui.vertical(|ui| {
                                            ui.set_width(86.0);
                                            let resp = ui.add_sized(
                                                Vec2::new(86.0, 64.0),
                                                egui::Button::new(
                                                    RichText::new(format!("{initial}\n{}", sc.label))
                                                        .size(13.0).strong().color(Color32::WHITE),
                                                ).fill(bg).rounding(12.0),
                                            );
                                            tile_clicked = resp.clicked();
                                            let sub = format!("{}+open", idx + 1);
                                            let _ = sub;
                                            if self.edit_mode {
                                                if ui.small_button("Remove").clicked() {
                                                    remove_clicked = true;
                                                }
                                            }
                                        });
                                        if tile_clicked && !self.edit_mode {
                                            self.launch(sc);
                                        }
                                        if remove_clicked {
                                            self.cfg.shortcuts.remove(idx);
                                            self.persist();
                                            break;
                                        }
                                    }
                                });
                                if self.edit_mode {
                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.label(RichText::new("Add a shortcut").strong());
                                    ui.horizontal(|ui| {
                                        ui.label("Label:");
                                        let r = ui.add(egui::TextEdit::singleline(&mut self.new_label).desired_width(150.0).hint_text("My app"));
                                        text_focused_now |= r.has_focus();
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Package:");
                                        let r = ui.add(egui::TextEdit::singleline(&mut self.new_package).desired_width(240.0).hint_text("com.example.app"));
                                        text_focused_now |= r.has_focus();
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Activity:");
                                        let r = ui.add(egui::TextEdit::singleline(&mut self.new_activity).desired_width(240.0).hint_text("optional, e.g. com.example.app/.MainActivity"));
                                        text_focused_now |= r.has_focus();
                                    });
                                    ui.horizontal(|ui| {
                                        if ui.button("Add shortcut").clicked() {
                                            let pkg = self.new_package.trim().to_string();
                                            if !pkg.is_empty() {
                                                let label = if self.new_label.trim().is_empty() {
                                                    pretty_package(&pkg)
                                                } else {
                                                    self.new_label.trim().to_string()
                                                };
                                                self.cfg.shortcuts.push(Shortcut {
                                                    label,
                                                    package: pkg,
                                                    activity: self.new_activity.trim().to_string(),
                                                });
                                                self.new_label.clear();
                                                self.new_package.clear();
                                                self.new_activity.clear();
                                                self.persist();
                                            }
                                        }
                                        if ui.button("Defaults").clicked() {
                                            self.cfg.shortcuts = default_shortcuts();
                                            self.persist();
                                        }
                                    });
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if ui.button("Sync apps from Firestick").clicked() {
                                            self.send(Job::ListPackages { serial: self.serial() });
                                        }
                                        if ui.button("Add all synced").clicked() {
                                            let have: Vec<String> = self.cfg.shortcuts.iter().map(|s| s.package.clone()).collect();
                                            for p in self.discovered.clone() {
                                                if !have.contains(&p) {
                                                    self.cfg.shortcuts.push(Shortcut {
                                                        label: pretty_package(&p),
                                                        package: p,
                                                        activity: String::new(),
                                                    });
                                                }
                                            }
                                            self.persist();
                                        }
                                    });
                                    if self.discovered.is_empty() {
                                        ui.label(RichText::new("Sync lists third-party (sideloaded) packages installed on the device.").color(C_MUTED).size(12.0));
                                    } else {
                                        egui::ComboBox::from_id_salt("discovered_pick")
                                            .selected_text(if self.pick_package.is_empty() { "Pick a synced app…".to_string() } else { pretty_package(&self.pick_package) })
                                            .width(260.0)
                                            .show_ui(ui, |ui| {
                                                for p in self.discovered.clone() {
                                                    let _ = ui.selectable_value(&mut self.pick_package, p.clone(), format!("{} ({})", pretty_package(&p), p));
                                                }
                                            });
                                        if ui.button("Add picked app").clicked() && !self.pick_package.is_empty() {
                                            if !self.cfg.shortcuts.iter().any(|s| s.package == self.pick_package) {
                                                self.cfg.shortcuts.push(Shortcut {
                                                    label: pretty_package(&self.pick_package),
                                                    package: self.pick_package.clone(),
                                                    activity: String::new(),
                                                });
                                                self.persist();
                                            }
                                            self.pick_package.clear();
                                        }
                                    }
                                }
                            });

                            // ----- type on TV -----
                            ui.add_space(10.0);
                            egui::Frame::none().fill(C_CARD).rounding(14.0).inner_margin(12.0).show(ui, |ui| {
                                ui.set_width(390.0);
                                ui.label(RichText::new("Type on the TV").size(15.0).strong().color(C_ACCENT));
                                ui.horizontal(|ui| {
                                    let r = ui.add(egui::TextEdit::singleline(&mut self.send_text).desired_width(260.0).hint_text("Text to type on the Firestick…"));
                                    text_focused_now |= r.has_focus();
                                    if ui.button("Send").clicked() {
                                        self.send(Job::SendText { serial: self.serial(), text: self.send_text.clone() });
                                    }
                                });
                                ui.label(RichText::new("Focus follows the on-screen keyboard in many apps; search boxes accept this best.").color(C_MUTED).size(11.5));
                            });

                            // ----- help + log -----
                            ui.add_space(10.0);
                            egui::Frame::none().fill(C_CARD).rounding(14.0).inner_margin(12.0).show(ui, |ui| {
                                ui.set_width(390.0);
                                egui::CollapsingHeader::new("Keyboard shortcuts")
                                    .id_salt("kb_help")
                                    .show(ui, |ui| {
                                        ui.label("Arrow keys = D-pad · Enter = OK · Esc / Backspace = Back · Home = Home");
                                        ui.label("Space = Play/Pause · , = Rewind · . = Fast forward · M = Mute");
                                        ui.label("= = Volume up · - = Volume down · PgUp/PgDn = Channel up/down");
                                        ui.label("Ctrl or Alt + 1-8 = open app shortcut 1-8");
                                        ui.label("While typing in a box, keys go to the box. Click a label area or press Esc in the box to give keys back to the remote.");
                                    });
                                egui::CollapsingHeader::new("Activity log")
                                    .id_salt("log_help")
                                    .show(ui, |ui| {
                                        if self.log.is_empty() {
                                            ui.label(RichText::new("Nothing yet.").color(C_MUTED));
                                        } else {
                                            egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                                                for line in self.log.iter() {
                                                    ui.label(RichText::new(line.as_str()).size(12.0).monospace());
                                                }
                                            });
                                        }
                                    });
                            });
                            ui.add_space(16.0);
                        });
                    });
            });

        self.text_focused = text_focused_now;
        if !self.text_focused {
            self.handle_keyboard(ctx);
        }

        // Screenshot-mode plumbing (used by automated checks).
        if let Some(path) = self.screenshot_path.clone() {
            // egui 0.29 delivers the reply on a later pass; ask repeatedly
            // until it arrives (each request is cheap and idempotent-ish).
            if self.frames >= 25 && self.screenshot_sent_at == 0 {
                self.screenshot_sent_at = self.frames;
            }
            if self.screenshot_sent_at > 0 && self.frames % 10 == 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            }
            // Look for the captured image in this frame's input events.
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
                // Give up waiting so checks don't hang; file absence is the signal.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

fn tile_color(i: usize) -> Color32 {
    const COLORS: [Color32; 8] = [
        Color32::from_rgb(229, 9, 20),    // red
        Color32::from_rgb(0, 113, 235),   // blue
        Color32::from_rgb(31, 43, 106),   // deep blue
        Color32::from_rgb(120, 60, 200),  // purple
        Color32::from_rgb(0, 160, 90),    // green
        Color32::from_rgb(210, 120, 20),  // orange
        Color32::from_rgb(40, 140, 160),  // teal
        Color32::from_rgb(90, 90, 110),   // grey
    ];
    COLORS[i % COLORS.len()]
}

fn save_screenshot(path: &Path, img: &egui::ColorImage) {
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
    } else {
        eprintln!("screenshot: bad image size {}x{}", w, h);
    }
}

fn parse_screenshot_arg() -> Option<PathBuf> {
    let args: Vec<String> = std::env::args().collect();
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] == "--screenshot" {
            return Some(PathBuf::from(&args[i + 1]));
        }
        i += 1;
    }
    None
}

fn main() -> eframe::Result<()> {
    let screenshot_path = parse_screenshot_arg();
    let screenshot_mode = screenshot_path.is_some();

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([450.0, 840.0])
        .with_min_inner_size([390.0, 560.0])
        .with_title("Firestick Remote");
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
        "Firestick Remote",
        options,
        Box::new(move |cc| Ok(Box::new(RemoteApp::new(cc, screenshot_path)))),
    )
}
