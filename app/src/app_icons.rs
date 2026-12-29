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
    let current = base.join("ember-icons");
    if !current.is_dir() {
        // Pre-rename cache: move it over so icons don't refetch.
        let legacy = base.join("firestick-remote-icons");
        if legacy.is_dir() {
            let _ = std::fs::rename(&legacy, &current);
        }
    }
    current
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
            Some((f.name().ok()?.to_string(), f.size()))
        })
        .collect();
    if let Some(best) = best_icon_entry(&entries) {
        let best = best.to_string();
        if let Ok(mut file) = archive.by_name(&best) {
            let mut bytes = Vec::new();
            if file.read_to_end(&mut bytes).is_ok() {
                if let Some(png) = normalize_icon_png(&bytes) {
                    return Some(png);
                }
            }
        }
    }
    // Obfuscated resource names: resolve through resources.arsc.
    let arsc = {
        let mut file = archive.by_name("resources.arsc").ok()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        bytes
    };
    for (_, path) in arsc_icon_candidates(&arsc) {
        if let Ok(mut file) = archive.by_name(&path) {
            let mut bytes = Vec::new();
            if file.read_to_end(&mut bytes).is_ok() {
                if let Some(png) = normalize_icon_png(&bytes) {
                    return Some(png);
                }
            }
        }
    }
    None
}

/// Decode any supported icon image, shrink to at most 192px, re-encode PNG.
pub fn normalize_icon_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut img = image::load_from_memory(bytes).ok()?;
    // Pad to square so wide TV banners letterbox instead of stretching
    // when drawn into a square tile.
    let (w, h) = (img.width(), img.height());
    if w != h {
        let side = w.max(h);
        let mut canvas = image::RgbaImage::new(side, side);
        image::imageops::overlay(
            &mut canvas,
            &img.to_rgba8(),
            ((side - w) / 2) as i64,
            ((side - h) / 2) as i64,
        );
        img = image::DynamicImage::ImageRgba8(canvas);
    }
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

/// One icon candidate resolved through resources.arsc: (score, zip entry).
/// Modern APKs obfuscate resource file names (res/D2.png), so filename
/// scoring finds nothing; the resource *key* names (ic_launcher, app_icon)
/// survive in resources.arsc and map to the real entry paths.
pub fn arsc_icon_candidates(arsc: &[u8]) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let Some(global) = parse_string_pool(arsc, header_size(arsc)) else {
        return out;
    };
    let total = read_u32(arsc, 4).unwrap_or(0) as usize;
    let mut off = header_size(arsc);
    // Skip global string pool chunk.
    off += read_u32(arsc, off + 4).unwrap_or(0) as usize;
    while off + 8 <= total.min(arsc.len()) {
        let chunk_type = read_u16(arsc, off).unwrap_or(0);
        let chunk_header = read_u16(arsc, off + 2).unwrap_or(0) as usize;
        let chunk_size = read_u32(arsc, off + 4).unwrap_or(0) as usize;
        if chunk_size == 0 {
            break;
        }
        if chunk_type == 0x0200 {
            parse_package(arsc, off, chunk_header, chunk_size, &global, &mut out);
        }
        off += chunk_size;
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.dedup_by(|a, b| a.1 == b.1);
    out
}

fn parse_package(
    data: &[u8],
    off: usize,
    header: usize,
    size: usize,
    global: &[String],
    out: &mut Vec<(i32, String)>,
) {
    // ResTable_package: header(8) id(4) name(256) typeStrings(4)
    // lastPublicType(4) keyStrings(4) ...
    let Some(type_off) = read_u32(data, off + 268).map(|v| off + v as usize) else {
        return;
    };
    let Some(key_off) = read_u32(data, off + 276).map(|v| off + v as usize) else {
        return;
    };
    let (Some(types), Some(keys)) = (
        parse_string_pool(data, type_off),
        parse_string_pool(data, key_off),
    ) else {
        return;
    };
    let mut poff = off + header;
    let pend = (off + size).min(data.len());
    while poff + 8 <= pend {
        let ptype = read_u16(data, poff).unwrap_or(0);
        let pheader = read_u16(data, poff + 2).unwrap_or(0) as usize;
        let psize = read_u32(data, poff + 4).unwrap_or(0) as usize;
        if psize == 0 {
            break;
        }
        if ptype == 0x0201 {
            parse_type_chunk(data, poff, pheader, &types, &keys, global, out);
        }
        poff += psize;
    }
}

fn parse_type_chunk(
    data: &[u8],
    off: usize,
    header: usize,
    types: &[String],
    keys: &[String],
    global: &[String],
    out: &mut Vec<(i32, String)>,
) {
    // ResTable_type: header(8) id(1) flags(1) reserved(2) entryCount(4)
    // entriesStart(4) config...
    let Some(&type_id) = data.get(off + 8) else { return };
    let Some(type_name) = types.get(type_id.saturating_sub(1) as usize) else {
        return;
    };
    if type_name != "mipmap" && type_name != "drawable" {
        return;
    }
    let entry_count = read_u32(data, off + 12).unwrap_or(0) as usize;
    let entries_start = read_u32(data, off + 16).unwrap_or(0) as usize;
    let density = read_u16(data, off + 20 + 14).unwrap_or(0);
    for i in 0..entry_count {
        let Some(entry_off) = read_u32(data, off + header + i * 4) else {
            continue;
        };
        if entry_off == 0xffff_ffff {
            continue;
        }
        let eo = off + entries_start + entry_off as usize;
        let Some(entry_size) = read_u16(data, eo).map(|v| v as usize) else {
            continue;
        };
        let flags = read_u16(data, eo + 2).unwrap_or(0);
        if flags & 0x0001 != 0 {
            continue; // complex entry (bag), not a file
        }
        let key_idx = read_u32(data, eo + 4).unwrap_or(0) as usize;
        let Some(key) = keys.get(key_idx) else { continue };
        let vo = eo + entry_size;
        let data_type = data.get(vo + 3).copied().unwrap_or(0);
        if data_type != 0x03 {
            continue; // not a string (file path)
        }
        let value_idx = read_u32(data, vo + 4).unwrap_or(0) as usize;
        let Some(path) = global.get(value_idx) else {
            continue;
        };
        let lower_path = path.to_lowercase();
        if !(lower_path.ends_with(".png") || lower_path.ends_with(".webp")) {
            continue;
        }
        if let Some(score) = score_resource_key(type_name, key, density) {
            out.push((score, path.clone()));
        }
    }
}

/// Score a resource key name as the app's launcher icon.
fn score_resource_key(type_name: &str, key: &str, density: u16) -> Option<i32> {
    let k = key.to_lowercase();
    for bad in [
        "notification",
        "splash",
        "background",
        "foreground",
        "round",
        "_bak",
        "alt",
        "exo_",
        "abc_",
        "mtrl_",
        "design_",
    ] {
        if k.contains(bad) {
            return None;
        }
    }
    let mut score = match k.as_str() {
        // TV apps often leave ic_launcher as the default Android robot
        // and put the real logo in app_icon / app_banner; those win.
        "app_icon" => 220,
        "ic_launcher" => 200,
        "launcher_icon" => 185,
        "app_banner" => 170,
        "banner" => 160,
        _ if k.contains("launcher") && k.contains("icon") => 170,
        _ if k == "icon" => 150,
        _ => return None,
    };
    if type_name == "mipmap" {
        score += 30;
    }
    // Prefer the densest raster variant; 0xffff = nodpi.
    score += match density {
        640 => 24,
        480 => 20,
        320 => 15,
        240 => 10,
        160 => 5,
        0xffff => 12,
        _ => 0,
    };
    Some(score)
}

fn header_size(data: &[u8]) -> usize {
    read_u16(data, 2).unwrap_or(0) as usize
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Parse a ResStringPool chunk at `off`.
fn parse_string_pool(data: &[u8], off: usize) -> Option<Vec<String>> {
    let header = read_u16(data, off + 2)? as usize;
    let count = read_u32(data, off + 8)? as usize;
    let flags = read_u32(data, off + 16)?;
    let strings_start = read_u32(data, off + 20)? as usize;
    let utf8 = flags & 0x100 != 0;
    let mut out = Vec::with_capacity(count.min(1_000_000));
    for i in 0..count {
        let rel = read_u32(data, off + header + i * 4)? as usize;
        let so = off + strings_start + rel;
        out.push(if utf8 {
            parse_utf8_string(data, so)
        } else {
            parse_utf16_string(data, so)
        });
    }
    Some(out)
}

fn parse_utf8_string(data: &[u8], mut p: usize) -> String {
    // Two var-lengths: UTF-16 length, then UTF-8 byte length.
    let skip_len = |data: &[u8], p: &mut usize| -> usize {
        let Some(&b) = data.get(*p) else { return 0 };
        *p += 1;
        if b & 0x80 != 0 {
            let Some(&b2) = data.get(*p) else { return 0 };
            *p += 1;
            (((b & 0x7f) as usize) << 8) | b2 as usize
        } else {
            b as usize
        }
    };
    let _ = skip_len(data, &mut p);
    let len = skip_len(data, &mut p);
    let end = (p + len).min(data.len());
    String::from_utf8_lossy(&data[p.min(end)..end]).into_owned()
}

fn parse_utf16_string(data: &[u8], mut p: usize) -> String {
    let Some(first) = read_u16(data, p) else {
        return String::new();
    };
    p += 2;
    let len = if first & 0x8000 != 0 {
        let second = read_u16(data, p).unwrap_or(0);
        p += 2;
        (((first & 0x7fff) as usize) << 16) | second as usize
    } else {
        first as usize
    };
    let mut units = Vec::with_capacity(len.min(100_000));
    for i in 0..len {
        match read_u16(data, p + i * 2) {
            Some(u) => units.push(u),
            None => break,
        }
    }
    String::from_utf16_lossy(&units)
}
