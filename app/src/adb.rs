//! ADB discovery, command generation, parsers, and the background worker.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub serial: String,
    pub state: String,
    pub model: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub app: String,
    pub state: String,
}

#[derive(Debug, Clone)]
pub enum Job {
    DetectAdb,
    Connect(String),
    Disconnect(String),
    Pair { addr: String, code: String },
    ListDevices,
    Key { serial: String, code: i32, name: String },
    SendText { serial: String, text: String },
    Launch {
        serial: String,
        label: String,
        package: String,
        activity: String,
    },
    ListPackages { serial: String },
    Screenshot { serial: String },
    NowPlaying { serial: String },
    Sleep { serial: String },
}

#[derive(Debug, Clone)]
pub enum WorkerMsg {
    Log(String),
    Devices(Vec<DeviceInfo>),
    Packages(Vec<String>),
    AdbFound(bool),
    Connected { serial: String, host: String },
    ConnectFailed(String),
    NowPlaying(NowPlaying),
    ScreenshotSaved(String),
    CommandOk(String),
    CommandFailed(String),
}

pub fn normalize_host_port(addr: &str) -> String {
    let addr = addr.trim();
    if addr.is_empty() {
        return String::new();
    }
    if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:5555")
    }
}

pub fn keyevent_shell(code: i32) -> String {
    format!("input keyevent {code}")
}

/// Escape text for `adb shell input text`. Spaces become `%s`.
pub fn escape_input_text(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            ' ' => out.push_str("%s"),
            '\'' => out.push_str("'\\''"),
            '"' | '\\' | '&' | '<' | '>' | '|' | ';' | '(' | ')' | '*' | '?' | '#' | '`' | '$' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub fn input_text_shell(text: &str) -> String {
    format!("input text '{}'", escape_input_text(text))
}

pub fn resolve_activity_shell(package: &str) -> String {
    format!(
        "cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.LAUNCHER {package}"
    )
}

pub fn am_start_shell(activity: &str) -> String {
    format!("am start -n {activity}")
}

pub fn monkey_shell(package: &str) -> String {
    format!("monkey -p {package} -c android.intent.category.LAUNCHER 1")
}

pub fn list_packages_shell() -> &'static str {
    "pm list packages -3"
}

pub fn dumpsys_media_shell() -> &'static str {
    "dumpsys media_session"
}

pub fn parse_devices(text: &str) -> Vec<DeviceInfo> {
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

pub fn parse_packages(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("package:").map(|s| s.to_string()))
        .collect()
}

pub fn parse_resolved_activity(text: &str) -> String {
    text.lines()
        .map(|l| l.trim())
        .filter(|l| l.contains('/') && !l.contains(' '))
        .last()
        .unwrap_or("")
        .to_string()
}

pub fn parse_now_playing(text: &str) -> NowPlaying {
    let mut info = NowPlaying::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if info.app.is_empty() {
            if let Some(pkg) = trimmed.strip_prefix("package=") {
                info.app = pkg.trim().to_string();
            } else if let Some(rest) = trimmed.strip_prefix("Package:") {
                info.app = rest.trim().to_string();
            }
        }
        if info.title.is_empty() {
            if let Some(desc) = trimmed.strip_prefix("metadata: ") {
                info.title = desc.trim().to_string();
            } else if let Some(idx) = trimmed.find("description=") {
                let desc = trimmed[idx + "description=".len()..].trim();
                if !desc.is_empty() && desc != "null" {
                    info.title = desc.trim_matches(',').to_string();
                }
            }
        }
        if info.state.is_empty() {
            let lower = trimmed.to_lowercase();
            if lower.contains("state=playbackstate") || lower.contains("state=") {
                if lower.contains("playing") || lower.contains("state=3") {
                    info.state = "Playing".into();
                } else if lower.contains("paused") || lower.contains("state=2") {
                    info.state = "Paused".into();
                } else if lower.contains("stopped") || lower.contains("state=1") {
                    info.state = "Stopped".into();
                }
            }
        }
    }
    if info.title.is_empty() && !info.app.is_empty() {
        info.title = crate::config::pretty_package(&info.app);
    }
    info
}

pub fn find_adb() -> Option<PathBuf> {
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
        candidates.push(PathBuf::from(format!("{home}/Android/Sdk/platform-tools/adb")));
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
        Some(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .to_string(),
        )
    } else {
        None
    }
}

pub fn run_adb(adb: &Path, args: &[String]) -> (bool, String) {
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

pub fn run_adb_bytes(adb: &Path, args: &[String]) -> (bool, Vec<u8>, String) {
    match Command::new(adb).args(args).output() {
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            (out.status.success(), out.stdout, err)
        }
        Err(e) => (false, Vec::new(), format!("could not run {}: {e}", adb.display())),
    }
}

fn adb_shell(adb: &Path, serial: &str, shell_cmd: &str) -> (bool, String) {
    run_adb(
        adb,
        &[
            "-s".into(),
            serial.to_string(),
            "shell".into(),
            shell_cmd.to_string(),
        ],
    )
}

fn screenshot_dir() -> PathBuf {
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let pictures = PathBuf::from(&home).join("Pictures").join("Firestick Remote");
        if std::fs::create_dir_all(&pictures).is_ok() {
            return pictures;
        }
        return PathBuf::from(home);
    }
    PathBuf::from(".")
}

fn timestamp_name() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("firestick-{secs}.png")
}

pub fn worker_loop(rx: Receiver<Job>, tx: Sender<WorkerMsg>) {
    let mut adb = find_adb();
    report_adb(&adb, &tx);

    while let Ok(job) = rx.recv() {
        if matches!(job, Job::DetectAdb) {
            adb = find_adb();
            report_adb(&adb, &tx);
            continue;
        }
        let Some(adb_path) = adb.clone() else {
            let _ = tx.send(WorkerMsg::Log(
                "No ADB available — install platform-tools or set the ADB environment variable.".into(),
            ));
            continue;
        };
        handle_job(&adb_path, job, &tx);
    }
}

fn report_adb(adb: &Option<PathBuf>, tx: &Sender<WorkerMsg>) {
    match adb {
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
}

fn handle_job(adb: &Path, job: Job, tx: &Sender<WorkerMsg>) {
    match job {
        Job::DetectAdb => {}
        Job::Connect(addr) => {
            let target = normalize_host_port(&addr);
            if target.is_empty() {
                let _ = tx.send(WorkerMsg::Log(
                    "Enter the Firestick IP address first (e.g. 192.168.1.50:5555).".into(),
                ));
                let _ = tx.send(WorkerMsg::ConnectFailed("missing address".into()));
                return;
            }
            let (ok, out) = run_adb(adb, &["connect".into(), target.clone()]);
            let _ = tx.send(WorkerMsg::Log(format!(
                "adb connect {target}: {}",
                if out.is_empty() {
                    if ok { "ok" } else { "failed" }.to_string()
                } else {
                    out.clone()
                }
            )));
            let (_, devs) = run_adb(adb, &["devices".into(), "-l".into()]);
            let parsed = parse_devices(&devs);
            let connected = parsed.iter().any(|d| {
                d.state == "device" && (d.serial == target || d.serial.starts_with(&target) || target.starts_with(&d.serial))
            }) || out.to_lowercase().contains("connected");
            let _ = tx.send(WorkerMsg::Devices(parsed.clone()));
            if connected {
                let serial = parsed
                    .iter()
                    .find(|d| d.state == "device" && (d.serial.contains(&target) || target.contains(&d.serial)))
                    .map(|d| d.serial.clone())
                    .unwrap_or(target.clone());
                let _ = tx.send(WorkerMsg::Connected {
                    serial,
                    host: target,
                });
            } else {
                let _ = tx.send(WorkerMsg::ConnectFailed(out));
            }
        }
        Job::Disconnect(addr) => {
            let target = normalize_host_port(&addr);
            if target.is_empty() {
                let _ = tx.send(WorkerMsg::Log(
                    "Nothing to disconnect — enter the address or pick a device and use Refresh.".into(),
                ));
            } else {
                let (_, out) = run_adb(adb, &["disconnect".into(), target]);
                let _ = tx.send(WorkerMsg::Log(format!("disconnect: {out}")));
            }
            let (_, devs) = run_adb(adb, &["devices".into(), "-l".into()]);
            let _ = tx.send(WorkerMsg::Devices(parse_devices(&devs)));
        }
        Job::Pair { addr, code } => {
            let addr = addr.trim().to_string();
            let code = code.trim().to_string();
            if addr.is_empty() || code.is_empty() {
                let _ = tx.send(WorkerMsg::Log(
                    "Pairing needs the pairing address (host:port) and the 6-digit code from the TV.".into(),
                ));
                return;
            }
            let (ok, out) = run_adb(adb, &["pair".into(), addr, code]);
            let _ = tx.send(WorkerMsg::Log(format!(
                "adb pair: {}",
                if out.is_empty() {
                    if ok { "paired".into() } else { "failed".into() }
                } else {
                    out
                }
            )));
            let (_, devs) = run_adb(adb, &["devices".into(), "-l".into()]);
            let _ = tx.send(WorkerMsg::Devices(parse_devices(&devs)));
        }
        Job::ListDevices => {
            let (ok, out) = run_adb(adb, &["devices".into(), "-l".into()]);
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
                let _ = tx.send(WorkerMsg::CommandFailed(
                    "No device selected — connect to your Firestick first.".into(),
                ));
                return;
            }
            let (ok, out) = adb_shell(adb, &serial, &keyevent_shell(code));
            if ok {
                let _ = tx.send(WorkerMsg::CommandOk(name));
            } else {
                let _ = tx.send(WorkerMsg::CommandFailed(format!("{name} failed: {out}")));
            }
        }
        Job::SendText { serial, text } => {
            if serial.is_empty() {
                let _ = tx.send(WorkerMsg::CommandFailed("No device selected — connect first.".into()));
                return;
            }
            if text.is_empty() {
                return;
            }
            let (ok, out) = adb_shell(adb, &serial, &input_text_shell(&text));
            if ok {
                let _ = tx.send(WorkerMsg::Log(format!("Sent text: {text}")));
                let _ = tx.send(WorkerMsg::CommandOk("Typed on TV".into()));
            } else {
                let _ = tx.send(WorkerMsg::CommandFailed(format!("Send text failed: {out}")));
            }
        }
        Job::Launch {
            serial,
            label,
            package,
            activity,
        } => {
            if serial.is_empty() {
                let _ = tx.send(WorkerMsg::CommandFailed("No device selected — connect first.".into()));
                return;
            }
            launch_app(adb, &serial, &label, &package, &activity, tx);
        }
        Job::ListPackages { serial } => {
            if serial.is_empty() {
                let _ = tx.send(WorkerMsg::Log("No device selected — connect first.".into()));
                return;
            }
            let (ok, out) = adb_shell(adb, &serial, list_packages_shell());
            if ok {
                let pkgs = parse_packages(&out);
                let _ = tx.send(WorkerMsg::Log(format!(
                    "{} sideloaded/third-party apps on the device.",
                    pkgs.len()
                )));
                let _ = tx.send(WorkerMsg::Packages(pkgs));
            } else {
                let _ = tx.send(WorkerMsg::Log(format!("Listing apps failed: {out}")));
            }
        }
        Job::Screenshot { serial } => {
            if serial.is_empty() {
                let _ = tx.send(WorkerMsg::CommandFailed("No device selected — connect first.".into()));
                return;
            }
            let (ok, bytes, err) = run_adb_bytes(
                adb,
                &[
                    "-s".into(),
                    serial,
                    "exec-out".into(),
                    "screencap".into(),
                    "-p".into(),
                ],
            );
            if !ok || bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
                let _ = tx.send(WorkerMsg::CommandFailed(format!(
                    "TV screenshot failed: {}",
                    if err.is_empty() { "no PNG returned" } else { &err }
                )));
                return;
            }
            let path = screenshot_dir().join(timestamp_name());
            match std::fs::write(&path, bytes) {
                Ok(()) => {
                    let shown = path.display().to_string();
                    let _ = tx.send(WorkerMsg::Log(format!("Saved TV screenshot: {shown}")));
                    let _ = tx.send(WorkerMsg::ScreenshotSaved(shown));
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::CommandFailed(format!("Could not save screenshot: {e}")));
                }
            }
        }
        Job::NowPlaying { serial } => {
            if serial.is_empty() {
                return;
            }
            let (ok, out) = adb_shell(adb, &serial, dumpsys_media_shell());
            if ok {
                let _ = tx.send(WorkerMsg::NowPlaying(parse_now_playing(&out)));
            }
        }
        Job::Sleep { serial } => {
            if serial.is_empty() {
                let _ = tx.send(WorkerMsg::CommandFailed("No device selected — connect first.".into()));
                return;
            }
            let (ok, out) = adb_shell(adb, &serial, &keyevent_shell(crate::keys::SLEEP));
            if ok {
                let _ = tx.send(WorkerMsg::CommandOk("Sleep".into()));
                let _ = tx.send(WorkerMsg::Log("Sleep timer: sent sleep to the Firestick.".into()));
            } else {
                let _ = tx.send(WorkerMsg::CommandFailed(format!("Sleep failed: {out}")));
            }
        }
    }
}

fn launch_app(
    adb: &Path,
    serial: &str,
    label: &str,
    package: &str,
    activity: &str,
    tx: &Sender<WorkerMsg>,
) {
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
        let (_, out) = adb_shell(adb, serial, &resolve_activity_shell(package));
        parse_resolved_activity(&out)
    };
    if !target_activity.is_empty() {
        let (ok, out) = adb_shell(adb, serial, &am_start_shell(&target_activity));
        if ok && !out.to_lowercase().contains("error") {
            notify(format!("Opening {label}…"));
            let _ = tx.send(WorkerMsg::CommandOk(format!("Open {label}")));
            return;
        }
        notify(format!("{label}: am start said: {out} — trying monkey…"));
    }
    let (ok, out) = adb_shell(adb, serial, &monkey_shell(package));
    if ok && !out.to_lowercase().contains("no activities") && !out.to_lowercase().contains("error") {
        notify(format!("Opening {label}…"));
        let _ = tx.send(WorkerMsg::CommandOk(format!("Open {label}")));
    } else {
        let msg = format!(
            "{label}: could not launch {package}. Is it installed? ({})",
            out.lines().last().unwrap_or("")
        );
        notify(msg.clone());
        let _ = tx.send(WorkerMsg::CommandFailed(msg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_adds_default_port() {
        assert_eq!(normalize_host_port("192.168.1.50"), "192.168.1.50:5555");
        assert_eq!(normalize_host_port("192.168.1.50:5555"), "192.168.1.50:5555");
        assert_eq!(normalize_host_port("  "), "");
    }

    #[test]
    fn keyevent_command_is_stable() {
        assert_eq!(keyevent_shell(23), "input keyevent 23");
        assert_eq!(keyevent_shell(3), "input keyevent 3");
    }

    #[test]
    fn input_text_escapes_spaces_and_quotes() {
        assert_eq!(escape_input_text("hello world"), "hello%sworld");
        assert_eq!(input_text_shell("it's"), "input text 'it'\\''s'");
    }

    #[test]
    fn parse_devices_reads_model() {
        let text = "List of devices attached\n192.168.1.50:5555 device product:mantis model:AFTKA device:mantis\n";
        let devs = parse_devices(text);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].serial, "192.168.1.50:5555");
        assert_eq!(devs[0].state, "device");
        assert_eq!(devs[0].model, "AFTKA");
    }

    #[test]
    fn parse_packages_and_activity() {
        let pkgs = parse_packages("package:com.example.one\npackage:com.example.two\n");
        assert_eq!(pkgs, vec!["com.example.one", "com.example.two"]);
        let act = parse_resolved_activity("priority=0\ncom.example.one/.MainActivity\n");
        assert_eq!(act, "com.example.one/.MainActivity");
    }

    #[test]
    fn parse_now_playing_from_dumpsys() {
        let dump = "Media session\n  package=com.netflix.ninja\n  state=PlaybackState {state=3, position=12}\n  metadata: description=The Night Agent\n";
        let info = parse_now_playing(dump);
        assert_eq!(info.app, "com.netflix.ninja");
        assert_eq!(info.state, "Playing");
        assert!(info.title.contains("Night Agent"));
    }

    #[test]
    fn launch_commands() {
        assert!(resolve_activity_shell("com.plexapp.android").contains("com.plexapp.android"));
        assert_eq!(am_start_shell("com.plexapp.android/.Main"), "am start -n com.plexapp.android/.Main");
        assert!(monkey_shell("org.xbmc.kodi").contains("org.xbmc.kodi"));
    }
}
