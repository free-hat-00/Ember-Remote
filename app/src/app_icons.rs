//! Real app icons pulled from the Fire TV over ADB.
//!
//! For each shortcut package we ask the device for its APK path(s)
//! (`pm path`), list the APK contents on-device (`unzip -l`), and stream
//! just the best launcher-icon entry back (`unzip -p`) — no need to pull a
//! 100 MB APK for a 20 KB icon. If on-device unzip is unavailable we fall
//! back to pulling the APK and extracting locally. Icons are normalized to
//! PNG and cached next to the config file, so each app is fetched once.

use std::io::{Cursor, Read};
use std::path::PathBuf;

use eframe::egui;

/// Folder holding cached `<package>.png` icons, next to the config file.
pub fn cache_dir() -> PathBuf {
    let cfg = crate::config::config_path();
    let base = cfg
        .parent()
        .map(|p| p.to_path_buf())
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("firestick-remote-icons")
}

pub fn cached_path(package: &str) -> PathBuf {
    let safe: String = package
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    cache_dir().join(format!("{safe}.png"))
}

pub fn is_cached(package: &str) -> bool {
    cached_path(package).is_file()
}

/// Strict Android package-name check before anything reaches a shell.
pub fn valid_package(package: &str) -> bool {
    !package.is_empty()
        && package.len() <= 255
        && package.contains('.')
        && package
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
        && !package.starts_with('.')
        && !package.ends_with('.')
        && !package.contains("..")
}

/// Parse `pm path <package>` output into APK paths, base.apk first.
pub fn parse_pm_path(text: &str) -> Vec<String> {
    let mut paths: Vec<String> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:").map(|s| s.trim().to_string()))
        .filter(|p| p.ends_with(".apk"))
        .collect();
    paths.sort_by_key(|p| !p.ends_with("/base.apk"));
    paths
}

/// Parse `unzip -l` output into (entry name, uncompressed size) pairs.
pub fn parse_unzip_list(text: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(size) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        // Columns: Length Date Time Name — name is the last token.
        if let Some(name) = line.split_whitespace().last() {
            if name.contains('/') && (name.ends_with(".png") || name.ends_with(".webp")) {
                out.push((name.to_string(), size));
            }
        }
    }
    out
}

/// Score an APK entry as a launcher icon. `None` = not an icon candidate.
pub fn score_icon_entry(path: &str, size: u64) -> Option<i32> {
    let lower = path.to_lowercase();
    if !(lower.ends_with(".png") || lower.ends_with(".webp")) {
        return None;
    }
    // Things that are never the launcher icon.
    for bad in [
        "notification",
        "ic_stat",
        "splash",
        "banner",
        "background",
        "placeholder",
        "default_icon",
        "/drawable/abc_",
        "ic_arrow",
        "ic_close",
        "ic_search",
        "ic_menu",
        "ic_more",
        "ic_check",
        "ic_add",
        "ic_delete",
        "ic_edit",
        "ic_share",
        "ic_star",
        "ic_play",
        "ic_pause",
    ] {
        if lower.contains(bad) {
            return None;
        }
    }
    let file = lower.rsplit('/').next().unwrap_or("");
    let mut score: i32 = 0;
    if file.contains("ic_launcher") {
        score += 120;
    } else if file.contains("app_icon") || file.contains("launcher_icon") {
        score += 110;
    } else if file.contains("icon") {
        score += 70;
    } else if file.contains("logo") {
        score += 40;
    } else {
        return None;
    }
    if file.contains("round") {
        score -= 5; // prefer the standard (often square/rounded) variant
    }
    if file.contains("foreground") {
        score -= 15; // adaptive-icon layer: transparent, second choice
    }
    if lower.contains("mipmap") {
        score += 30;
    }
    for (density, bonus) in [
        ("xxxhdpi", 30),
        ("xxhdpi", 25),
        ("xhdpi", 18),
        ("hdpi", 10),
        ("mdpi", 4),
        ("ldpi", 0),
        ("nodpi", 12),
        ("anydpi", 6),
    ] {
        if lower.contains(density) {
            score += bonus;
            break;
        }
    }
    // Bigger is usually sharper, but don't let a huge splash-adjacent
    // image outrank a real launcher icon.
    score += ((size / 1024) as i32).min(20);
    Some(score)
}

/// Pick the best icon entry from (path, size) candidates.
pub fn best_icon_entry<'a>(entries: &'a [(String, u64)]) -> Option<&'a str> {
    entries
        .iter()
        .filter_map(|(path, size)| score_icon_entry(path, *size).map(|s| (s, path.as_str())))
        .max_by_key(|(s, _)| *s)
        .map(|(_, path)| path)
}

/// Extract the best icon from APK bytes and normalize it to PNG.
pub fn extract_icon_png(apk_bytes: &[u8]) -> Option<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(apk_bytes)).ok()?;
    let entries: Vec<(String, u64)> = (0..archive.len())
        .filter_map(|i| {
            let f = archive.by_index(i).ok()?;
            Some((f.name().to_string(), f.size()))
        })
        .collect();
    let best = best_icon_entry(&entries)?.to_string();
    let mut file = archive.by_name(&best).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    normalize_icon_png(&bytes)
}

/// Decode any supported icon image, shrink to at most 192px, re-encode PNG.
pub fn normalize_icon_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > 192 || img.height() > 192 {
        img.thumbnail(192, 192)
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Load a cached icon as an egui image, if present and decodable.
pub fn load_cached(package: &str) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(cached_path(package)).ok()?;
    decode_color_image(&bytes)
}

pub fn decode_color_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        img.as_flat_samples().as_slice(),
    ))
}

/// Write a normalized icon PNG into the cache. Returns the cache path.
pub fn store_cached(package: &str, png: &[u8]) -> Option<PathBuf> {
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let path = cached_path(package);
    std::fs::write(&path, png).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn package_validation() {
        assert!(valid_package("com.netflix.ninja"));
        assert!(valid_package("org.xbmc.kodi"));
        assert!(!valid_package("netflix"));
        assert!(!valid_package("com.netflix;rm -rf /"));
        assert!(!valid_package("com..netflix"));
        assert!(!valid_package(""));
        assert!(!valid_package("com.netflix."));
    }

    #[test]
    fn pm_path_base_first() {
        let text = "package:/data/app/com.x-1/split_config.en.apk\npackage:/data/app/com.x-1/base.apk\n";
        let paths = parse_pm_path(text);
        assert_eq!(paths[0], "/data/app/com.x-1/base.apk");
        assert_eq!(paths.len(), 2);
    }

    #[test]
    fn unzip_list_parsing() {
        let text = "Archive:  /data/app/com.x/base.apk\n  Length      Date    Time    Name\n---------  ---------- -----   ----\n    12345  2024-01-01 00:00   res/mipmap-xxxhdpi/ic_launcher.png\n     9999  2024-01-01 00:00   classes.dex\n";
        let entries = parse_unzip_list(text);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "res/mipmap-xxxhdpi/ic_launcher.png");
        assert_eq!(entries[0].1, 12345);
    }

    #[test]
    fn scoring_prefers_real_launcher_icon() {
        let entries = vec![
            ("res/mipmap-mdpi/ic_launcher.png".into(), 2_000),
            ("res/mipmap-xxxhdpi/ic_launcher.png".into(), 18_000),
            ("res/drawable/splash_icon.png".into(), 90_000),
            ("res/drawable/ic_stat_notification.png".into(), 3_000),
            ("res/drawable-xhdpi/banner.png".into(), 40_000),
        ];
        assert_eq!(
            best_icon_entry(&entries),
            Some("res/mipmap-xxxhdpi/ic_launcher.png")
        );
    }

    #[test]
    fn extract_from_synthetic_apk() {
        // 2x2 red PNG as the "icon", plus decoys.
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let mut zip_bytes = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut zip_bytes);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("res/mipmap-xxxhdpi/ic_launcher.png", opts)
                .unwrap();
            zw.write_all(&png).unwrap();
            zw.start_file("classes.dex", opts).unwrap();
            zw.write_all(b"dex").unwrap();
            zw.finish().unwrap();
        }
        let icon = extract_icon_png(&zip_bytes.into_inner()).expect("icon extracted");
        assert_eq!(&icon[..8], b"\x89PNG\r\n\x1a\n");
    }
}
