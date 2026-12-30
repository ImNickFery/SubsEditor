//! Dependency-free release version comparison and GitHub/manifest JSON parser
//! for in-app auto-updates (supports pre-release test tags like `V0.1.0-t1` and all 4 Android ABIs + universal).

use std::cmp::Ordering;

/// Parsed metadata for an available application release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// Release tag name (e.g. `V0.1.0-t1` or `v0.1.0`).
    pub tag: String,
    /// Human-readable release title.
    pub name: String,
    /// Short changelog summary / release notes.
    pub notes: String,
    /// Direct download URL matching the current device ABI/target, if found.
    pub download_url: Option<String>,
    /// File name of the selected asset (e.g. `SubsEditor-V0.1.0-t1-android-arm64-v8a.apk`).
    pub asset_name: Option<String>,
}

/// Parses a semantic version string such as `"V0.1.0-t1"` or `"1.2.3"` into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// Maps optional pre-release suffix (`-t1`, `-alpha.2`, `-beta1`, `-rc1`) into a strictly monotonic rank `1..=999`.
/// Stable releases (no `-...` suffix) always rank highest (`999`).
fn parse_prerelease_rank(raw: &str) -> u32 {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let Some((_, pre_raw)) = without_build.split_once('-') else {
        return 999;
    };
    let pre = pre_raw.trim().to_ascii_lowercase();
    let num: u32 = pre
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0)
        .min(99);
    let tier = if pre.starts_with("rc") {
        400
    } else if pre.starts_with('b') {
        300
    } else if pre.starts_with('a') {
        200
    } else {
        // Test/dev builds (`-t1`, `-test1`, `-dev1`, etc.)
        100
    };
    (tier + num).min(998)
}

/// Parses `(major, minor, patch, prerelease_rank)` so `V0.1.0-t1 < V0.1.0-t2 < V0.1.0-beta1 < V0.1.0`.
pub fn parse_semver_full(raw: &str) -> Option<(u32, u32, u32, u32)> {
    let (maj, min, pat) = parse_semver(raw)?;
    Some((maj, min, pat, parse_prerelease_rank(raw)))
}

/// Returns `true` when `remote_tag` represents a strictly newer version than `current_version`.
pub fn is_newer_version(current_version: &str, remote_tag: &str) -> bool {
    match (parse_semver_full(current_version), parse_semver_full(remote_tag)) {
        (Some(cur), Some(rem)) => rem.cmp(&cur) == Ordering::Greater,
        _ => false,
    }
}

/// Computes a strictly monotonic Android `versionCode` from a semver tag including pre-release suffixes:
/// `major * 100_000_000 + minor * 1_000_000 + patch * 1_000 + prerelease_rank`.
pub fn semver_to_version_code(raw: &str) -> Option<u32> {
    let (maj, min, pat, pre) = parse_semver_full(raw)?;
    Some(maj * 100_000_000 + min * 1_000_000 + pat * 1_000 + pre)
}

/// Extracts the string value of a top-level JSON key (`"key": "value"`) without pulling in serde.
/// Skips nested objects/arrays (so `"name": null` never falls through to `assets[0].name`) and
/// handles standard JSON escapes including `\uXXXX`.
fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let trimmed = json.trim();
    let bytes = trimmed.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if escape {
            escape = false;
            i += 1;
            continue;
        }
        if in_str {
            if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'"' if depth == 1 => {
                // Parse candidate key at top-level object depth
                let key_start = i + 1;
                let mut k_end = key_start;
                let mut k_esc = false;
                while k_end < bytes.len() {
                    if k_esc {
                        k_esc = false;
                    } else if bytes[k_end] == b'\\' {
                        k_esc = true;
                    } else if bytes[k_end] == b'"' {
                        break;
                    }
                    k_end += 1;
                }
                let found_key = &trimmed[key_start..k_end.min(trimmed.len())];
                let after_quote = (k_end + 1).min(trimmed.len());
                let rest = trimmed[after_quote..].trim_start();
                if found_key == key
                    && let Some(after_colon) = rest.strip_prefix(':')
                {
                    let val = after_colon.trim_start();
                    if let Some(s) = val.strip_prefix('"') {
                        return Some(unescape_json_str(s));
                    }
                    // Explicit null/bool/number at top-level -> do NOT fall through into nested keys
                    return None;
                }
                i = after_quote;
            }
            b'"' => {
                in_str = true;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

/// Checks whether a top-level boolean key (`"draft": true`) is set to `true`.
fn extract_json_bool(json: &str, key: &str) -> Option<bool> {
    let trimmed = json.trim();
    let bytes = trimmed.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if escape {
            escape = false;
            i += 1;
            continue;
        }
        if in_str {
            if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'"' if depth == 1 => {
                let key_start = i + 1;
                let mut k_end = key_start;
                let mut k_esc = false;
                while k_end < bytes.len() {
                    if k_esc {
                        k_esc = false;
                    } else if bytes[k_end] == b'\\' {
                        k_esc = true;
                    } else if bytes[k_end] == b'"' {
                        break;
                    }
                    k_end += 1;
                }
                let found_key = &trimmed[key_start..k_end.min(trimmed.len())];
                let after_quote = (k_end + 1).min(trimmed.len());
                let rest = trimmed[after_quote..].trim_start();
                if found_key == key
                    && let Some(after_colon) = rest.strip_prefix(':')
                {
                    let val = after_colon.trim_start();
                    if val.starts_with("true") {
                        return Some(true);
                    }
                    if val.starts_with("false") {
                        return Some(false);
                    }
                    return None;
                }
                i = after_quote;
            }
            b'"' => {
                in_str = true;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

fn unescape_json_str(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => {}
                Some('t') => out.push(' '),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if hex.len() == 4
                        && let Ok(code) = u32::from_str_radix(&hex, 16)
                        && let Some(decoded) = char::from_u32(code)
                    {
                        out.push(decoded);
                    }
                }
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    out
}

/// Extracts all `(name, browser_download_url)` asset pairs from a GitHub Release JSON payload.
fn extract_assets(json: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cursor = 0;
    let needle = "\"browser_download_url\"";
    while let Some(pos) = json[cursor..].find(needle) {
        let abs = cursor + pos;
        let rest = json[abs + needle.len()..].trim_start();
        if let Some(after_colon) = rest.strip_prefix(':') {
            let val = after_colon.trim_start();
            if let Some(s) = val.strip_prefix('"') {
                let url = unescape_json_str(s);
                let file_name = url.rsplit('/').next().unwrap_or("").to_string();
                out.push((file_name, url));
            }
        }
        cursor = abs + needle.len();
    }
    out
}

/// Splits a top-level JSON array (`[{...}, {...}]`) into individual object slices without serde.
fn split_json_array_objects(json: &str) -> Vec<&str> {
    let trimmed = json.trim();
    let Some(inner) = trimmed.strip_prefix('[') else {
        return Vec::new();
    };
    let mut objects = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    let mut obj_start: Option<usize> = None;

    for (idx, ch) in inner.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if in_str {
            if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => {
                if depth == 0 {
                    obj_start = Some(idx);
                }
                depth += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(start) = obj_start.take()
                {
                    objects.push(&inner[start..=idx]);
                }
            }
            ']' if depth == 0 => break,
            _ => {}
        }
    }
    objects
}

/// Parses either a single release JSON object (`/releases/latest` / `update.json`) OR a GitHub
/// Releases array (`/releases?per_page=20`), returning the release with the **numerically highest**
/// semantic version (immune to GitHub's string ordering such as `V0.1.0-p9` sorting before `V0.1.0-p10`).
pub fn parse_best_release_json(json: &str, target_hint: &str) -> Option<ReleaseInfo> {
    let trimmed = json.trim_start();
    if trimmed.starts_with('[') {
        let mut best: Option<((u32, u32, u32, u32), ReleaseInfo)> = None;
        for obj in split_json_array_objects(trimmed) {
            if extract_json_bool(obj, "draft") == Some(true) {
                continue;
            }
            if let Some(info) = parse_release_json(obj, target_hint) {
                let ver = parse_semver_full(&info.tag).unwrap_or((0, 0, 0, 0));
                if best.as_ref().is_none_or(|(bv, _)| ver > *bv) {
                    best = Some((ver, info));
                }
            }
        }
        return best.map(|(_, info)| info);
    }
    if extract_json_bool(trimmed, "draft") == Some(true) {
        return None;
    }
    parse_release_json(json, target_hint)
}

/// Parses either a GitHub Releases API JSON response (`/releases/latest`) or a compact
/// `update.json` manifest generated by CI, selecting the best matching binary for `target_hint`
/// (e.g. `"android-arm64-v8a.apk"`, `"android-armeabi-v7a.apk"`, `"android-x86_64.apk"`, `"android-x86.apk"`),
/// with automatic fallback to `"android-universal.apk"` on Android.
pub fn parse_release_json(json: &str, target_hint: &str) -> Option<ReleaseInfo> {
    // Support legacy single-element JSON array passed directly to parse_release_json
    let trimmed = json.trim_start();
    let obj = if trimmed.starts_with('[') {
        split_json_array_objects(trimmed).into_iter().next()?
    } else {
        trimmed
    };
    let tag = extract_json_string(obj, "tag_name")
        .or_else(|| extract_json_string(obj, "tag"))?;
    let name = extract_json_string(obj, "name").unwrap_or_else(|| tag.clone());
    let notes_raw = extract_json_string(obj, "body")
        .or_else(|| extract_json_string(obj, "notes"))
        .unwrap_or_default();
    let notes = notes_raw
        .lines()
        .take(4)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();

    let hint_lc = target_hint.to_ascii_lowercase();
    let is_android_hint = hint_lc.ends_with(".apk");

    // 1. Search GitHub Releases API assets[] with exact ABI match -> universal APK fallback
    let assets = extract_assets(obj);
    let mut picked = assets
        .iter()
        .find(|(n, _)| n.to_ascii_lowercase().contains(&hint_lc))
        .cloned();

    if picked.is_none() && is_android_hint {
        picked = assets
            .iter()
            .find(|(n, _)| n.to_ascii_lowercase().contains("android-universal.apk"))
            .cloned();
    }

    // 2. Fallback to compact `update.json` manifest keys
    if picked.is_none() {
        let mut keys: Vec<&str> = Vec::new();
        if hint_lc.contains("arm64-v8a") || hint_lc.contains("aarch64") {
            keys.push("apk_arm64_url");
        } else if hint_lc.contains("armeabi-v7a") || hint_lc.contains("armv7") {
            keys.push("apk_armv7_url");
        } else if hint_lc.contains("x86_64") {
            keys.push("apk_x86_64_url");
        } else if hint_lc.contains("android-x86.apk") || hint_lc.contains("i686") {
            keys.push("apk_x86_url");
        }
        if is_android_hint {
            keys.push("apk_universal_url");
        }
        for k in keys {
            if let Some(u) = extract_json_string(obj, k) {
                let fname = u.rsplit('/').next().unwrap_or("SubsEditor-android.apk").to_string();
                picked = Some((fname, u));
                break;
            }
        }
    }

    let (asset_name, download_url) = match picked {
        Some((n, u)) => (Some(n), Some(u)),
        None => (None, None),
    };

    Some(ReleaseInfo {
        tag,
        name,
        notes,
        download_url,
        asset_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_compare_including_prerelease_and_code() {
        assert!(is_newer_version("V0.1.0-t1", "V0.1.0-t2"));
        assert!(is_newer_version("0.1.0-t1", "V0.1.0-t2"));
        assert!(is_newer_version("V0.1.0-t2", "V0.1.0-beta1"));
        assert!(is_newer_version("V0.1.0-t1", "v0.1.0"));
        assert!(is_newer_version("0.1.0", "V0.1.1-t1"));
        assert!(!is_newer_version("V0.1.0-t1", "V0.1.0-t1"));
        assert!(!is_newer_version("V0.1.0", "V0.1.0-t9"));
        assert_eq!(semver_to_version_code("V0.1.0-t1"), Some(1_000_101));
        assert_eq!(semver_to_version_code("V0.1.0-t2"), Some(1_000_102));
        assert!(is_newer_version("V0.1.0-p1", "V0.1.0-p2"));
        assert!(is_newer_version("V0.1.0-p1", "V0.1.0"));
        assert!(!is_newer_version("V0.1.0-p1", "V0.1.0-p1"));
        assert_eq!(semver_to_version_code("V0.1.0-p1"), Some(1_000_101));
        assert_eq!(semver_to_version_code("V0.1.0-p2"), Some(1_000_102));
        assert_eq!(semver_to_version_code("v0.1.0"), Some(1_000_999));
        assert_eq!(semver_to_version_code("v1.2.3"), Some(102_003_999));
    }

    #[test]
    fn parses_prerelease_list_endpoint_array() {
        let arr = r#"[{
            "tag_name": "V0.1.0-p1",
            "name": "Subs Editor V0.1.0-p1",
            "prerelease": true,
            "body": "First pre-release",
            "assets": [
                {"name": "SubsEditor-V0.1.0-p1-android-universal.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-p1-android-universal.apk"},
                {"name": "SubsEditor-V0.1.0-p1-android-arm64-v8a.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-p1-android-arm64-v8a.apk"}
            ]
        }]"#;
        let info = parse_release_json(arr, "android-arm64-v8a.apk").expect("prerelease array");
        assert_eq!(info.tag, "V0.1.0-p1");
        assert_eq!(
            info.asset_name.as_deref(),
            Some("SubsEditor-V0.1.0-p1-android-arm64-v8a.apk")
        );
    }

    #[test]
    fn parses_standard_android_release_assets_and_universal_fallback() {
        let sample = r#"{
            "tag_name": "V0.1.0-t1",
            "name": "Subs Editor V0.1.0-t1",
            "body": "Initial public test release\nAll Android CPUs + Universal APK",
            "assets": [
                {"name": "SubsEditor-V0.1.0-t1-android-universal.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-t1-android-universal.apk"},
                {"name": "SubsEditor-V0.1.0-t1-android-arm64-v8a.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-t1-android-arm64-v8a.apk"},
                {"name": "SubsEditor-V0.1.0-t1-android-armeabi-v7a.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-t1-android-armeabi-v7a.apk"},
                {"name": "SubsEditor-V0.1.0-t1-android-x86_64.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-t1-android-x86_64.apk"},
                {"name": "SubsEditor-V0.1.0-t1-android-x86.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-t1-android-x86.apk"}
            ]
        }"#;
        let arm64 = parse_release_json(sample, "android-arm64-v8a.apk").expect("arm64");
        assert_eq!(arm64.tag, "V0.1.0-t1");
        assert_eq!(arm64.asset_name.as_deref(), Some("SubsEditor-V0.1.0-t1-android-arm64-v8a.apk"));

        let armv7 = parse_release_json(sample, "android-armeabi-v7a.apk").expect("armv7");
        assert_eq!(armv7.asset_name.as_deref(), Some("SubsEditor-V0.1.0-t1-android-armeabi-v7a.apk"));

        let x86 = parse_release_json(sample, "android-x86.apk").expect("x86");
        assert_eq!(x86.asset_name.as_deref(), Some("SubsEditor-V0.1.0-t1-android-x86.apk"));

        let fallback_only = r#"{
            "tag_name": "V0.1.0-t2",
            "assets": [
                {"name": "SubsEditor-V0.1.0-t2-android-universal.apk", "browser_download_url": "https://example.com/SubsEditor-V0.1.0-t2-android-universal.apk"}
            ]
        }"#;
        let fb = parse_release_json(fallback_only, "android-arm64-v8a.apk").expect("universal fallback");
        assert_eq!(fb.asset_name.as_deref(), Some("SubsEditor-V0.1.0-t2-android-universal.apk"));
    }

    #[test]
    fn selects_numerically_highest_release_ignoring_github_lex_order() {
        let arr = r#"[
            {"tag_name": "V0.1.0-p9", "name": "p9", "assets": [{"name": "SubsEditor-V0.1.0-p9-android-arm64-v8a.apk", "browser_download_url": "https://example.com/p9.apk"}]},
            {"tag_name": "V0.1.0-p10", "name": "p10", "assets": [{"name": "SubsEditor-V0.1.0-p10-android-arm64-v8a.apk", "browser_download_url": "https://example.com/p10.apk"}]},
            {"tag_name": "V0.1.0-p3", "name": "p3", "assets": [{"name": "SubsEditor-V0.1.0-p3-android-arm64-v8a.apk", "browser_download_url": "https://example.com/p3.apk"}]}
        ]"#;
        let best_pre = parse_best_release_json(arr, "android-arm64-v8a.apk").expect("best pre");
        assert_eq!(best_pre.tag, "V0.1.0-p10");

        let with_stable = r#"[
            {"tag_name": "V0.1.0-p10", "name": "p10", "assets": []},
            {"tag_name": "V0.1.0", "name": "Stable 0.1.0", "assets": [{"name": "SubsEditor-V0.1.0-android-universal.apk", "browser_download_url": "https://example.com/v010.apk"}]},
            {"tag_name": "V0.1.0-p9", "name": "p9", "assets": []}
        ]"#;
        let best_stable = parse_best_release_json(with_stable, "android-arm64-v8a.apk").expect("best stable");
        assert_eq!(best_stable.tag, "V0.1.0");
        assert!(is_newer_version("V0.1.0-p9", "V0.1.0-p10"));
        assert!(is_newer_version("V0.1.0-p10", "V0.1.0"));
    }

    #[test]
    fn parses_compact_update_manifest() {
        let manifest = r#"{
            "tag": "V0.1.0-t2",
            "name": "Subs Editor V0.1.0-t2",
            "notes": "Hotfix",
            "apk_universal_url": "https://example.com/SubsEditor-V0.1.0-t2-android-universal.apk",
            "apk_arm64_url": "https://example.com/SubsEditor-V0.1.0-t2-android-arm64-v8a.apk",
            "apk_armv7_url": "https://example.com/SubsEditor-V0.1.0-t2-android-armeabi-v7a.apk",
            "apk_x86_64_url": "https://example.com/SubsEditor-V0.1.0-t2-android-x86_64.apk",
            "apk_x86_url": "https://example.com/SubsEditor-V0.1.0-t2-android-x86.apk"
        }"#;
        let info = parse_release_json(manifest, "android-armeabi-v7a.apk").expect("valid manifest");
        assert_eq!(info.tag, "V0.1.0-t2");
        assert_eq!(
            info.download_url.as_deref(),
            Some("https://example.com/SubsEditor-V0.1.0-t2-android-armeabi-v7a.apk")
        );
    }
}
