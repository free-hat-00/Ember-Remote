//! ADB discovery, command generation, parsers, and the background worker.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
    FetchIcons { serial: String, packages: Vec<String> },
    Screenshot { serial: String },
    NowPlaying { serial: String },
    Sleep { serial: String },
    Discover,
}

#[derive(Debug, Clone)]
pub enum WorkerMsg {
    Log(String),
    Devices(Vec<DeviceInfo>),
    Packages(Vec<String>),
    IconReady { package: String },
    IconFailed { package: String },
    AdbFound(bool),
    Connected { serial: String, host: String },
    ConnectFailed(String),
    NowPlaying(NowPlaying),
    ScreenshotSaved(String),
    CommandOk(String),
    CommandFailed(String),
    Discovered(Vec<String>),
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

/// Activity components look like `com.example.app/.MainActivity`.
/// Anything else never reaches a shell command.
pub fn valid_activity(activity: &str) -> bool {
    let Some((pkg, cls)) = activity.split_once('/') else {
        return false;
    };
    crate::app_icons::valid_package(pkg)
        && !cls.is_empty()
        && cls
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$'))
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
    let mut sessions = Vec::new();
    let mut current = MediaSession::default();
    let mut saw_session = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(pkg) = session_package(trimmed) {
            if saw_session && (!current.package.is_empty() || !current.title.is_empty()) {
                sessions.push(current);
                current = MediaSession::default();
            }
            current.package = pkg;
            saw_session = true;
            continue;
        }
        if trimmed.starts_with("metadata:") || trimmed.contains("description=") {
            let (title, subtitle) = clean_description(trimmed);
            if current.title.is_empty() {
                current.title = title;
            }
            if current.subtitle.is_empty() {
                current.subtitle = subtitle;
            }
            saw_session = true;
            continue;
        }
        if let Some((state, rank)) = session_state(trimmed) {
            current.state = state.to_string();
            current.rank = rank;
            saw_session = true;
        }
    }
    if saw_session {
        sessions.push(current);
    }

    let mut best: Option<MediaSession> = None;
    for session in sessions {
        // Idle/stopped sessions linger with stale titles (e.g. Fire TV's
        // com.amazon.firebat sits at state=0 titled "PrimeVideo" forever);
        // only Playing/Paused sessions count as now playing.
        if ignored_media_package(&session.package) || session.title.is_empty() || session.rank < 2 {
            continue;
        }
        let take = match &best {
            None => true,
            Some(prev) => session.rank > prev.rank,
        };
        if take {
            best = Some(session);
        }
    }

    let Some(session) = best else {
        return NowPlaying::default();
    };
    NowPlaying {
        title: session.title,
        app: friendly_app_name(&session.package),
        state: session.state,
    }
}

#[derive(Default)]
struct MediaSession {
    package: String,
    title: String,
    subtitle: String,
    state: String,
    rank: u8,
}

fn session_package(line: &str) -> Option<String> {
    let pkg = line
        .strip_prefix("package=")
        .or_else(|| line.strip_prefix("Package:"))?;
    let pkg = pkg.trim();
    if pkg.is_empty() {
        None
    } else {
        Some(pkg.to_string())
    }
}

fn ignored_media_package(pkg: &str) -> bool {
    matches!(
        pkg,
        "com.amazon.vizzini"
            | "com.amazon.alexamediaplayer"
            | "com.amazon.tv.tts"
            | "com.amazon.whisperlink.core.android"
    )
}

fn session_state(line: &str) -> Option<(&'static str, u8)> {
    let lower = line.to_ascii_lowercase();
    if !(lower.contains("playbackstate") || lower.starts_with("state=")) {
        return None;
    }
    if lower.contains("state=null") {
        return None;
    }
    if lower.contains("state=3") || lower.contains("state=playing") {
        Some(("Playing", 3))
    } else if lower.contains("state=2") || lower.contains("state=paused") {
        Some(("Paused", 2))
    } else if lower.contains("state=1") || lower.contains("state=stopped") {
        Some(("Stopped", 1))
    } else {
        None
    }
}

fn clean_description(line: &str) -> (String, String) {
    let raw = if let Some(idx) = line.find("description=") {
        line[idx + "description=".len()..].trim()
    } else if let Some(rest) = line.strip_prefix("metadata:") {
        let rest = rest.trim();
        if rest.starts_with("size=") {
            return (String::new(), String::new());
        }
        rest
    } else {
        return (String::new(), String::new());
    };
    let raw = raw.trim().trim_matches(',').trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("null") {
        return (String::new(), String::new());
    }

    // MediaDescription prints "title, subtitle, description". Titles can contain
    // commas, so peel the two trailing fields off the right when they are present.
    let mut title = raw.to_string();
    let mut subtitle = String::new();
    if let Some((head, tail)) = raw.rsplit_once(", ") {
        if is_blank_meta(tail) || !tail.contains('=') {
            if let Some((title_part, mid)) = head.rsplit_once(", ") {
                if is_blank_meta(tail) || is_blank_meta(mid) || mid.contains('•') || mid.len() < 80 {
                    title = title_part.trim().to_string();
                    if !is_blank_meta(mid) {
                        subtitle = mid.trim().to_string();
                    }
                } else if !is_blank_meta(tail) {
                    title = head.trim().to_string();
                    subtitle = tail.trim().to_string();
                }
            } else if !is_blank_meta(tail) {
                title = head.trim().to_string();
                subtitle = tail.trim().to_string();
            } else {
                title = head.trim().to_string();
            }
        }
    }
    if is_blank_meta(&title) {
        title.clear();
    }
    if is_blank_meta(&subtitle) || subtitle == title {
        subtitle.clear();
    }
    (title, subtitle)
}

fn is_blank_meta(value: &str) -> bool {
    let value = value.trim();
    value.is_empty() || value.eq_ignore_ascii_case("null")
}

fn friendly_app_name(pkg: &str) -> String {
    let known = match pkg {
        "com.netflix.ninja" => "Netflix",
        "com.amazon.amazonvideo.livingroom" | "com.amazon.avod" | "com.amazon.firebat" => {
            "Prime Video"
        }
        "com.google.android.youtube.tv" | "com.amazon.firetv.youtube" => "YouTube",
        "com.disney.disneyplus" | "com.disney.disneyplus-firetv" => "Disney+",
        "com.hulu.plus" | "com.hulu.livingroomplus" => "Hulu",
        "com.apple.atve.amazon.appletv" | "com.apple.atve.androidtv.appletv" => "Apple TV",
        "com.plexapp.android" => "Plex",
        "org.xbmc.kodi" => "Kodi",
        _ => "",
    };
    if known.is_empty() {
        if pkg.is_empty() {
            String::new()
        } else {
            crate::config::pretty_package(pkg)
        }
    } else {
        known.to_string()
    }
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

/// Ember is a GUI-subsystem app (no console of its own), so every adb
/// child would flash its own terminal window without CREATE_NO_WINDOW.
fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn adb_version_output(adb: &Path) -> Option<String> {
    let out = no_window(&mut Command::new(adb)).arg("version").output().ok()?;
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

/// Run adb with a hard timeout. A sleeping/unreachable stick must never
/// wedge the single worker thread (and every queued key behind it).
fn run_with_timeout(
    adb: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<(bool, Vec<u8>, Vec<u8>), String> {
    let mut child = no_window(&mut Command::new(adb))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run {}: {e}", adb.display()))?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "adb timed out after {}s ({})",
                        timeout.as_secs(),
                        args.join(" ")
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("adb wait failed: {e}")),
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    Ok((status.success(), stdout, stderr))
}

pub fn run_adb(adb: &Path, args: &[String]) -> (bool, String) {
    run_adb_timeout(adb, args, Duration::from_secs(10))
}

pub fn run_adb_timeout(adb: &Path, args: &[String], timeout: Duration) -> (bool, String) {
    match run_with_timeout(adb, args, timeout) {
        Ok((ok, stdout, stderr)) => {
            let mut text = String::from_utf8_lossy(&stdout).to_string();
            let err = String::from_utf8_lossy(&stderr).to_string();
            if !err.trim().is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(err.trim());
            }
            (ok, text.trim().to_string())
        }
        Err(e) => (false, e),
    }
}

pub fn run_adb_bytes(adb: &Path, args: &[String]) -> (bool, Vec<u8>, String) {
    match run_with_timeout(adb, args, Duration::from_secs(30)) {
        Ok((ok, stdout, stderr)) => {
            (ok, stdout, String::from_utf8_lossy(&stderr).trim().to_string())
        }
        Err(e) => (false, Vec::new(), e),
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

    while let Ok(first) = rx.recv() {
        // Drain whatever queued up behind it so stale work can be dropped:
        // hold-to-repeat fires every 110ms, faster than adb calls complete,
        // and queued repeats must not keep firing after the button is up.
        let mut queue = vec![first];
        while let Ok(job) = rx.try_recv() {
            queue.push(job);
        }
        let mut jobs: Vec<Job> = Vec::with_capacity(queue.len());
        for (i, job) in queue.iter().enumerate() {
            let superseded = match job {
                // Keep only the last of a run of identical key jobs.
                Job::Key { serial, code, .. } => matches!(
                    queue.get(i + 1),
                    Some(Job::Key { serial: s2, code: c2, .. }) if s2 == serial && c2 == code
                ),
                // A newer now-playing poll makes this one pointless.
                Job::NowPlaying { .. } => queue[i + 1..]
                    .iter()
                    .any(|j| matches!(j, Job::NowPlaying { .. })),
                _ => false,
            };
            if !superseded {
                jobs.push(job.clone());
            }
        }
        for job in jobs {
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
            let (ok, out) = run_adb_timeout(
                adb,
                &["-s".into(), serial.clone(), "shell".into(), keyevent_shell(code)],
                Duration::from_secs(4),
            );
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
                // Never log the text itself: passwords get typed through here.
                let _ = tx.send(WorkerMsg::Log(format!(
                    "Sent text ({} chars).",
                    text.chars().count()
                )));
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
        Job::FetchIcons { serial, packages } => {
            if serial.is_empty() {
                return;
            }
            for package in packages {
                if crate::app_icons::is_cached(&package) {
                    let _ = tx.send(WorkerMsg::IconReady { package });
                    continue;
                }
                match fetch_one_icon(adb, &serial, &package) {
                    Ok(()) => {
                        let _ = tx.send(WorkerMsg::Log(format!("Fetched icon for {package}.")));
                        let _ = tx.send(WorkerMsg::IconReady { package });
                    }
                    Err(e) => {
                        let _ = tx.send(WorkerMsg::Log(format!(
                            "No icon for {package}: {e}"
                        )));
                        let _ = tx.send(WorkerMsg::IconFailed { package });
                    }
                }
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
        Job::Discover => {
            let hosts = discover_hosts();
            let _ = tx.send(WorkerMsg::Log(format!(
                "Network scan: {} host(s) with ADB port 5555 open.",
                hosts.len()
            )));
            let _ = tx.send(WorkerMsg::Discovered(hosts));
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

/// Pull one app's launcher icon from the device into the local cache.
/// Streams just the icon entry out of the APK when on-device `unzip`
/// works; falls back to pulling the whole APK and extracting locally.
fn fetch_one_icon(adb: &Path, serial: &str, package: &str) -> Result<(), String> {
    use crate::app_icons;
    if !app_icons::valid_package(package) {
        return Err("invalid package name".into());
    }
    let (ok, out) = adb_shell(adb, serial, &format!("pm path {package}"));
    if !ok {
        return Err(format!("pm path failed: {out}"));
    }
    let apks = app_icons::parse_pm_path(&out);
    if apks.is_empty() {
        return Err("app not installed on the device".into());
    }
    let mut last_err = String::new();
    for apk in &apks {
        // APK paths come from the device; only accept plain path chars
        // before interpolating into a shell command.
        if !apk
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '=' | '~' | '+'))
        {
            continue;
        }
        // Fast path 1: stream resources.arsc, resolve the icon entry
        // (modern APKs obfuscate resource file names), stream just it.
        let (ok, arsc, _) = run_adb_bytes(
            adb,
            &[
                "-s".into(),
                serial.to_string(),
                "exec-out".into(),
                "unzip".into(),
                "-p".into(),
                apk.clone(),
                "resources.arsc".into(),
            ],
        );
        if ok && arsc.len() > 16 {
            for (_, entry) in crate::app_icons::arsc_icon_candidates(&arsc) {
                let (ok, bytes, _) = run_adb_bytes(
                    adb,
                    &[
                        "-s".into(),
                        serial.to_string(),
                        "exec-out".into(),
                        "unzip".into(),
                        "-p".into(),
                        apk.clone(),
                        entry,
                    ],
                );
                if ok {
                    if let Some(png) = crate::app_icons::normalize_icon_png(&bytes) {
                        if crate::app_icons::store_cached(package, &png).is_some() {
                            return Ok(());
                        }
                    }
                }
            }
        }
        // Fast path 2: list + stream the icon entry by filename.
        let (ok, listing) = adb_shell(adb, serial, &format!("unzip -l '{apk}'"));
        if ok {
            let entries = app_icons::parse_unzip_list(&listing);
            if let Some(entry) = app_icons::best_icon_entry(&entries) {
                let (ok, bytes, err) = run_adb_bytes(
                    adb,
                    &[
                        "-s".into(),
                        serial.to_string(),
                        "exec-out".into(),
                        "unzip".into(),
                        "-p".into(),
                        apk.clone(),
                        entry.to_string(),
                    ],
                );
                if ok {
                    if let Some(png) = app_icons::normalize_icon_png(&bytes) {
                        if app_icons::store_cached(package, &png).is_some() {
                            return Ok(());
                        }
                    }
                }
                last_err = format!("unzip -p failed: {err}");
            } else {
                last_err = "no icon entry in APK".into();
            }
        }
        // Fallback: pull the APK and extract locally.
        let tmp = app_icons::cache_dir().join(format!(".{package}.apk.tmp"));
        if std::fs::create_dir_all(app_icons::cache_dir()).is_ok() {
            let (ok, out) = run_adb_timeout(
                adb,
                &[
                    "-s".into(),
                    serial.to_string(),
                    "pull".into(),
                    apk.clone(),
                    tmp.to_string_lossy().to_string(),
                ],
                Duration::from_secs(120),
            );
            if ok {
                let pulled = std::fs::read(&tmp).unwrap_or_default();
                let _ = std::fs::remove_file(&tmp);
                if pulled.len() > 300 * 1024 * 1024 {
                    last_err = "APK too large to pull for an icon".into();
                    continue;
                }
                if let Some(png) = app_icons::extract_icon_png(&pulled) {
                    if app_icons::store_cached(package, &png).is_some() {
                        return Ok(());
                    }
                }
                last_err = "no extractable icon in pulled APK".into();
            } else {
                let _ = std::fs::remove_file(&tmp);
                last_err = format!("adb pull failed: {out}");
            }
        }
    }
    Err(if last_err.is_empty() {
        "icon fetch failed".into()
    } else {
        last_err
    })
}

/// Scan the local /24 for hosts listening on ADB port 5555.
/// Fire TVs don't reliably advertise mDNS, so a quick parallel TCP
/// probe is the dependable discovery path. ~1s on a typical LAN.
pub fn discover_hosts() -> Vec<String> {
    use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
    let local: Option<Ipv4Addr> = (|| {
        let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
        sock.connect("8.8.8.8:80").ok()?;
        match sock.local_addr().ok()?.ip() {
            std::net::IpAddr::V4(v4) => Some(v4),
            _ => None,
        }
    })();
    let Some(local) = local else {
        return Vec::new();
    };
    let octets = local.octets();
    let candidates: Vec<Ipv4Addr> = (1..=254u8)
        .map(|last| Ipv4Addr::new(octets[0], octets[1], octets[2], last))
        .filter(|ip| *ip != local)
        .collect();
    let found = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut handles = Vec::new();
    for chunk in candidates.chunks(16) {
        let chunk: Vec<Ipv4Addr> = chunk.to_vec();
        let found = found.clone();
        handles.push(std::thread::spawn(move || {
            for ip in chunk {
                let addr = SocketAddr::from((ip, 5555));
                if TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok() {
                    found.lock().unwrap().push(format!("{ip}:5555"));
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let mut hosts = found.lock().unwrap().clone();
    hosts.sort();
    hosts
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
    if !crate::app_icons::valid_package(package.trim()) {
        notify(format!("{label}: invalid package name, not launching."));
        return;
    }
    if !activity.trim().is_empty() && !valid_activity(activity.trim()) {
        notify(format!("{label}: invalid activity, not launching."));
        return;
    }
    let target_activity = if !activity.trim().is_empty() {
        activity.trim().to_string()
    } else {
        let (_, out) = adb_shell(adb, serial, &resolve_activity_shell(package));
        let resolved = parse_resolved_activity(&out);
        if resolved.is_empty() {
            // TV-only apps declare LEANBACK_LAUNCHER, not LAUNCHER.
            let (_, out) = adb_shell(
                adb,
                serial,
                &format!(
                    "cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER {package}"
                ),
            );
            parse_resolved_activity(&out)
        } else {
            resolved
        }
    };
    if !target_activity.is_empty() && valid_activity(&target_activity) {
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
        assert_eq!(info.app, "Netflix");
        assert_eq!(info.state, "Playing");
        assert!(info.title.contains("Night Agent"));
    }

    #[test]
    fn parse_now_playing_cleans_live_metadata() {
        let dump = "\
Sessions Stack - have 2 sessions:
  package=com.amazon.vizzini
  state=null
  metadata: size=1, description=null, null, null
  package=com.google.android.youtube.tv
  state=PlaybackState {state=3, position=12}
  metadata: size=8, description=#LIVE | NEW Tarkov Season 2 WATCH #2 | CRAZY | 3 HOUR BONUS RANGER SUNDAY STREAM | #BUNGULATE, TheBurntPeanut • 808K views • Streamed live 10 hours ago, null
";
        let info = parse_now_playing(dump);
        assert_eq!(info.app, "YouTube");
        assert_eq!(info.state, "Playing");
        assert_eq!(
            info.title,
            "#LIVE | NEW Tarkov Season 2 WATCH #2 | CRAZY | 3 HOUR BONUS RANGER SUNDAY STREAM | #BUNGULATE"
        );
        assert!(!info.title.contains("size="));
        assert!(!info.title.contains("description="));
    }

    #[test]
    fn activity_validation() {
        assert!(valid_activity("com.amazon.tv.launcher/.ui.SettingsActivity"));
        assert!(valid_activity("com.example.app/com.example.app.Main"));
        assert!(!valid_activity("com.example.app/.Main; rm -rf /"));
        assert!(!valid_activity("not-an-activity"));
        assert!(!valid_activity("com.example.app/"));
        assert!(!valid_activity("/.Main"));
    }

    #[test]
    fn parse_now_playing_ignores_idle_firebat_session() {
        // Real Fire TV dump shape: firebat lingers idle titled PrimeVideo.
        let dump = "package=com.amazon.firebat\nstate=PlaybackState {state=0, position=0}\nmetadata: size=7, description=PrimeVideo, null, null\n";
        let info = parse_now_playing(dump);
        assert!(info.title.is_empty());
        assert!(info.app.is_empty());
    }

    #[test]
    fn parse_now_playing_hides_alexa_placeholder() {
        let dump = "package=com.amazon.vizzini\nmetadata: size=1, description=null, null, null\nstate=null\n";
        let info = parse_now_playing(dump);
        assert!(info.title.is_empty());
        assert!(info.app.is_empty());
        assert!(info.state.is_empty());
    }

    #[test]
    fn launch_commands() {
        assert!(resolve_activity_shell("com.plexapp.android").contains("com.plexapp.android"));
        assert_eq!(am_start_shell("com.plexapp.android/.Main"), "am start -n com.plexapp.android/.Main");
        assert!(monkey_shell("org.xbmc.kodi").contains("org.xbmc.kodi"));
    }
}
