//! Persistent remote settings. Stored next to the executable when writable.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Shortcut {
    pub label: String,
    pub package: String,
    #[serde(default)]
    pub activity: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedDevice {
    pub name: String,
    pub host_port: String,
    #[serde(default)]
    pub serial: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DockEdge {
    #[default]
    Free,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MiniPrefs {
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub dock: DockEdge,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default = "default_true")]
    pub fade_idle: bool,
    #[serde(default = "default_true")]
    pub snap: bool,
    #[serde(default, deserialize_with = "deserialize_favorites")]
    pub favorites: [usize; 3],
}

impl Default for MiniPrefs {
    fn default() -> Self {
        Self {
            x: 24.0,
            y: 80.0,
            dock: DockEdge::Right,
            collapsed: false,
            fade_idle: true,
            snap: true,
            favorites: [0, 1, 2],
        }
    }
}

/// Accept the old 2-favorite array as well as the current 3.
fn deserialize_favorites<'de, D>(deserializer: D) -> Result<[usize; 3], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let values = Vec::<usize>::deserialize(deserializer)?;
    Ok([
        values.first().copied().unwrap_or(0),
        values.get(1).copied().unwrap_or(1),
        values.get(2).copied().unwrap_or(2),
    ])
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub host_port: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub selected_serial: String,
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
    #[serde(default)]
    pub saved_devices: Vec<SavedDevice>,
    #[serde(default = "default_true")]
    pub auto_reconnect: bool,
    #[serde(default)]
    pub mini: MiniPrefs,
    #[serde(default)]
    pub start_in_mini: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host_port: String::new(),
            device_name: String::new(),
            selected_serial: String::new(),
            shortcuts: default_shortcuts(),
            saved_devices: Vec::new(),
            auto_reconnect: true,
            mini: MiniPrefs::default(),
            start_in_mini: false,
        }
    }
}

fn default_true() -> bool {
    true
}

pub fn default_shortcuts() -> Vec<Shortcut> {
    let mk = |label: &str, package: &str| Shortcut {
        label: label.into(),
        package: package.into(),
        activity: String::new(),
    };
    vec![
        mk("Netflix", "com.netflix.ninja"),
        // Prime Video has no standalone package on Fire TV (baked into
        // the launcher, permission-gated), so it cannot be a default.
        // Settings is baked in too but launches via the launcher activity.
        Shortcut {
            label: "Settings".into(),
            package: "com.amazon.tv.settings.v2".into(),
            activity: "com.amazon.tv.launcher/.ui.SettingsActivity".into(),
        },
        mk("Disney+", "com.disney.disneyplus"),
        mk("YouTube", "com.amazon.firetv.youtube"),
        mk("Hulu", "com.hulu.plus"),
        mk("Apple TV", "com.apple.atve.amazon.appletv"),
        mk("Plex", "com.plexapp.android"),
        mk("Kodi", "org.xbmc.kodi"),
    ]
}

pub fn pretty_package(pkg: &str) -> String {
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
    if out.is_empty() {
        pkg.to_string()
    } else {
        out
    }
}

/// If a pre-rename config exists in `dir`, rename it to ember.json
/// (with its .bak) so existing setups carry over. Returns the path
/// to use when a config was found there.
fn migrate_legacy_config(dir: &Path) -> Option<PathBuf> {
    let current = dir.join("ember.json");
    if current.is_file() {
        return Some(current);
    }
    let legacy = dir.join("firestick-remote.json");
    if legacy.is_file() {
        if std::fs::rename(&legacy, &current).is_ok() {
            let legacy_bak = dir.join("firestick-remote.json.bak");
            if legacy_bak.is_file() {
                let _ = std::fs::rename(&legacy_bak, dir.join("ember.json.bak"));
            }
            return Some(current);
        }
        return Some(legacy);
    }
    None
}

pub fn config_path() -> PathBuf {
    for var in ["EMBER_CONFIG", "FIRESTICK_REMOTE_CONFIG"] {
        if let Ok(override_path) = std::env::var(var) {
            if !override_path.trim().is_empty() {
                return PathBuf::from(override_path);
            }
        }
    }
    // Existing portable config next to the exe wins, so current setups
    // carry over untouched.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(p) = migrate_legacy_config(dir) {
                return p;
            }
        }
    }
    // Fresh installs live in %APPDATA%\Ember (survives exe moves/updates).
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            let dir = PathBuf::from(appdata).join("Ember");
            if let Some(p) = migrate_legacy_config(&dir) {
                return p;
            }
            return dir.join("ember.json");
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("ember.json");
            if writable_probe(&p) {
                return p;
            }
        }
    }
    PathBuf::from("ember.json")
}

fn writable_probe(path: &Path) -> bool {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .is_ok()
}

pub fn load_config() -> Config {
    load_config_from(&config_path())
}

fn parse_config(text: &str) -> Option<Config> {
    let mut cfg = serde_json::from_str::<Config>(text).ok()?;
    if cfg.shortcuts.is_empty() {
        cfg.shortcuts = default_shortcuts();
    }
    for (slot, fav) in cfg.mini.favorites.iter_mut().enumerate() {
        if *fav >= cfg.shortcuts.len() {
            *fav = slot.min(cfg.shortcuts.len().saturating_sub(1));
        }
    }
    Some(cfg)
}

pub fn load_config_from(path: &Path) -> Config {
    if let Ok(text) = std::fs::read_to_string(path) {
        if let Some(cfg) = parse_config(&text) {
            return cfg;
        }
        // Corrupt config: recover from the .bak save_config keeps, and
        // preserve the corrupt file instead of silently resetting.
        let bak = path.with_extension("json.bak");
        if let Ok(bak_text) = std::fs::read_to_string(&bak) {
            if let Some(cfg) = parse_config(&bak_text) {
                return cfg;
            }
        }
        let _ = std::fs::copy(path, path.with_extension("json.corrupt"));
    }
    Config::default()
}

pub fn save_config(cfg: &Config) {
    save_config_to(&config_path(), cfg);
}

pub fn save_config_to(path: &Path, cfg: &Config) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        // Atomic: write a temp file, keep the previous config as .bak,
        // then rename over. A crash mid-write can't truncate the config.
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            if path.is_file() {
                let _ = std::fs::copy(path, path.with_extension("json.bak"));
            }
            if std::fs::rename(&tmp, path).is_err() {
                // Rename can fail across volumes / locked files on Windows;
                // fall back to a direct write rather than losing the save.
                let _ = std::fs::copy(&tmp, path);
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

pub fn remember_device(cfg: &mut Config) {
    let host = cfg.host_port.trim().to_string();
    if host.is_empty() {
        return;
    }
    let name = if cfg.device_name.trim().is_empty() {
        host.clone()
    } else {
        cfg.device_name.trim().to_string()
    };
    if let Some(existing) = cfg
        .saved_devices
        .iter_mut()
        .find(|d| d.host_port == host || (!cfg.selected_serial.is_empty() && d.serial == cfg.selected_serial))
    {
        existing.name = name;
        existing.host_port = host;
        if !cfg.selected_serial.is_empty() {
            existing.serial = cfg.selected_serial.clone();
        }
    } else {
        cfg.saved_devices.push(SavedDevice {
            name,
            host_port: host,
            serial: cfg.selected_serial.clone(),
        });
    }
}

pub fn move_shortcut(shortcuts: &mut [Shortcut], from: usize, to: usize) -> bool {
    if from >= shortcuts.len() || to >= shortcuts.len() || from == to {
        return false;
    }
    let item = shortcuts[from].clone();
    if from < to {
        for i in from..to {
            shortcuts[i] = shortcuts[i + 1].clone();
        }
    } else {
        for i in (to + 1..=from).rev() {
            shortcuts[i] = shortcuts[i - 1].clone();
        }
    }
    shortcuts[to] = item;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_package_uses_last_segment() {
        assert_eq!(pretty_package("com.example.my_app"), "My app");
    }

    #[test]
    fn reorder_moves_item() {
        let mut items = default_shortcuts();
        let first = items[0].label.clone();
        assert!(move_shortcut(&mut items, 0, 2));
        assert_eq!(items[2].label, first);
        assert_ne!(items[0].label, first);
    }

    #[test]
    fn corrupt_config_recovers_from_backup() {
        let dir = std::env::temp_dir().join("ember-config-recovery-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("firestick-remote.json");
        let mut cfg = Config::default();
        cfg.host_port = "10.0.0.9:5555".into();
        save_config_to(&path, &cfg);
        cfg.host_port = "10.0.0.10:5555".into();
        save_config_to(&path, &cfg); // .bak now holds the .9 config
        std::fs::write(&path, "{ not json").unwrap();
        let loaded = load_config_from(&path);
        assert_eq!(loaded.host_port, "10.0.0.9:5555");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn roundtrip_config() {
        let dir = std::env::temp_dir().join("firestick-remote-config-test.json");
        let mut cfg = Config::default();
        cfg.host_port = "10.0.0.8:5555".into();
        cfg.device_name = "Den TV".into();
        save_config_to(&dir, &cfg);
        let loaded = load_config_from(&dir);
        assert_eq!(loaded.host_port, "10.0.0.8:5555");
        assert_eq!(loaded.device_name, "Den TV");
        let _ = std::fs::remove_file(&dir);
    }
}
