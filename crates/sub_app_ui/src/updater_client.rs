//! Pure Rust HTTPS release checker, APK downloader, settings persistence,
//! and native Android `PackageInstaller` launcher via `jni`.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sub_app_core::{
    AppSettings, RecentProject, ReleaseInfo, decode_recent_projects, encode_recent_projects,
    is_newer_version, parse_best_release_json,
};

/// Build-time application version injected by CI from the release tag (fallback: `Cargo.toml`).
pub fn current_version() -> &'static str {
    option_env!("SUBS_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Asset filename substring matching the current device ABI / platform.
pub fn platform_asset_hint() -> &'static str {
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    {
        "android-arm64-v8a.apk"
    }
    #[cfg(all(target_os = "android", target_arch = "arm"))]
    {
        "android-armeabi-v7a.apk"
    }
    #[cfg(all(target_os = "android", target_arch = "x86_64"))]
    {
        "android-x86_64.apk"
    }
    #[cfg(all(target_os = "android", target_arch = "x86"))]
    {
        "android-x86.apk"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64.exe"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "macos-x86_64"
    }
    #[cfg(not(any(
        all(target_os = "android", target_arch = "aarch64"),
        all(target_os = "android", target_arch = "arm"),
        all(target_os = "android", target_arch = "x86_64"),
        all(target_os = "android", target_arch = "x86"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
    )))]
    {
        "android-universal.apk"
    }
}

static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

#[cfg(target_os = "android")]
static ANDROID_VM: OnceLock<jni::JavaVM> = OnceLock::new();

#[cfg(target_os = "android")]
static ANDROID_ACTIVITY: OnceLock<
    std::sync::Mutex<Option<jni::refs::Global<jni::objects::JObject<'static>>>>,
> = OnceLock::new();

/// Returns the cached Android `JavaVM` reference for pure Rust JNI audio playback.
#[cfg(target_os = "android")]
pub(crate) fn android_java_vm() -> Option<&'static jni::JavaVM> {
    ANDROID_VM.get()
}

#[cfg(target_os = "android")]
const ACTION_INSTALL_STATUS: &str = "dev.subs.editor.ACTION_INSTALL_STATUS";

/// Intercepts `PackageInstaller` `PendingIntent.getActivity` callbacks on a trampoline
/// `NativeActivity` BEFORE Slint initializes, launching Android's native system install
/// confirmation dialog (`Intent.EXTRA_INTENT`) directly via Rust JNI.
#[cfg(target_os = "android")]
pub fn handle_install_callback_intent(app: &slint::android::AndroidApp) -> bool {
    use jni::objects::{JObject, JString, JValue};
    use jni::{jni_sig, jni_str};

    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if vm_ptr.is_null() || act_ptr.is_null() {
        return false;
    }
    // SAFETY: `android-activity` guarantees these pointers remain valid for this Activity's lifetime.
    let vm = jni::JavaVM::singleton().unwrap_or_else(|_| unsafe { jni::JavaVM::from_raw(vm_ptr) });
    vm.attach_current_thread(|env| -> jni::errors::Result<bool> {
        let activity = unsafe { JObject::from_raw(env, act_ptr) };

        let Ok(intent) = env
            .call_method(
                &activity,
                jni_str!("getIntent"),
                jni_sig!("()Landroid/content/Intent;"),
                &[],
            )
            .and_then(|v| v.l())
        else {
            env.exception_clear();
            return Ok(false);
        };
        if intent.as_raw().is_null() {
            return Ok(false);
        }

        let action_str: String = env
            .call_method(
                &intent,
                jni_str!("getAction"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .and_then(|v| v.l())
            .ok()
            .filter(|o| !o.as_raw().is_null())
            .and_then(|o| env.cast_local::<JString>(o).ok())
            .and_then(|js| js.try_to_string(env).ok())
            .unwrap_or_default();

        if action_str != ACTION_INSTALL_STATUS {
            return Ok(false);
        }

        // Read PackageInstaller.EXTRA_STATUS ("android.content.pm.extra.STATUS")
        if let Ok(key_status) = env.new_string("android.content.pm.extra.STATUS") {
            let status = env
                .call_method(
                    &intent,
                    jni_str!("getIntExtra"),
                    jni_sig!("(Ljava/lang/String;I)I"),
                    &[JValue::Object(key_status.as_ref()), JValue::Int(-99)],
                )
                .and_then(|v| v.i())
                .unwrap_or(-99);

            eprintln!("SubsEditor installer callback: status={status}");

            // PackageInstaller.STATUS_PENDING_USER_ACTION == -1 -> open native system confirm sheet
            if status == -1
                && let Ok(key_intent) = env.new_string("android.intent.extra.INTENT")
                && let Ok(confirm_obj) = env
                    .call_method(
                        &intent,
                        jni_str!("getParcelableExtra"),
                        jni_sig!("(Ljava/lang/String;)Landroid/os/Parcelable;"),
                        &[JValue::Object(key_intent.as_ref())],
                    )
                    .and_then(|v| v.l())
                && !confirm_obj.as_raw().is_null()
            {
                let _ = env.call_method(
                    &activity,
                    jni_str!("startActivity"),
                    jni_sig!("(Landroid/content/Intent;)V"),
                    &[JValue::Object(&confirm_obj)],
                );
            }
        }

        if env.exception_check() {
            env.exception_clear();
        }
        Ok(true)
    })
    .unwrap_or(false)
}

/// Captures/refreshes Android runtime handles during `android_main` so recreated
/// `NativeActivity` instances always publish a live Activity reference for JNI calls.
#[cfg(target_os = "android")]
pub fn register_android_app(app: &slint::android::AndroidApp) {
    if let Some(dir) = app.internal_data_path() {
        let _ = APP_DATA_DIR.set(dir);
    }
    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if !vm_ptr.is_null() && !act_ptr.is_null() {
        // SAFETY: `android-activity` guarantees these pointers remain valid for the activity lifetime.
        let vm =
            jni::JavaVM::singleton().unwrap_or_else(|_| unsafe { jni::JavaVM::from_raw(vm_ptr) });
        let _ = ANDROID_VM.set(vm);
        if let Some(vm_ref) = ANDROID_VM.get() {
            let global_opt = vm_ref
                .attach_current_thread(|env| {
                    let act_obj = unsafe { jni::objects::JObject::from_raw(env, act_ptr) };
                    env.new_global_ref(&act_obj)
                })
                .ok();
            if let Some(global) = global_opt {
                let cell = ANDROID_ACTIVITY.get_or_init(|| std::sync::Mutex::new(None));
                if let Ok(mut guard) = cell.lock() {
                    *guard = Some(global);
                }
            }
        }
    }
}

fn data_dir() -> PathBuf {
    if let Some(dir) = APP_DATA_DIR.get() {
        let _ = fs::create_dir_all(dir);
        return dir.clone();
    }
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("subs-editor");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Returns a writable application-scoped temporary directory (safe on Android 15 & Desktop).
pub fn app_temp_dir() -> PathBuf {
    let dir = data_dir().join("tmp");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Returns the writable autosave directory for persistent recent-project recovery snapshots.
pub fn autosave_dir() -> PathBuf {
    let dir = data_dir().join("autosave");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Returns the writable binary `SWFM` waveform cache directory.
pub fn waveform_cache_dir() -> PathBuf {
    let dir = data_dir().join("waveforms");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Current Unix timestamp in seconds.
pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Loads persisted recent projects from device storage.
pub fn load_recent_projects() -> Vec<RecentProject> {
    let path = data_dir().join("recent_projects.tsv");
    match fs::read_to_string(path) {
        Ok(raw) => decode_recent_projects(&raw),
        Err(_) => Vec::new(),
    }
}

/// Persists recent projects list atomically to device storage.
pub fn save_recent_projects(list: &[RecentProject]) {
    let path = data_dir().join("recent_projects.tsv");
    let tmp = data_dir().join("recent_projects.tsv.tmp");
    let encoded = encode_recent_projects(list);
    if fs::write(&tmp, &encoded).is_ok() {
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::write(&path, &encoded);
            let _ = fs::remove_file(&tmp);
        }
    } else {
        let _ = fs::write(&path, &encoded);
    }
}

/// Loads persisted user settings (fonts, BiDi mode, updater preferences).
pub fn load_settings() -> AppSettings {
    let path = data_dir().join("settings.cfg");
    match fs::read_to_string(path) {
        Ok(raw) => AppSettings::decode(&raw),
        Err(_) => AppSettings::default(),
    }
}

/// Persists user settings to device storage.
pub fn save_settings(settings: &AppSettings) {
    let path = data_dir().join("settings.cfg");
    let _ = fs::write(path, settings.encode());
}

/// Outcome of a background release check.
#[derive(Debug, Clone)]
pub enum UpdateCheckOutcome {
    /// A strictly newer release is available.
    Available(ReleaseInfo),
    /// Current version is up to date.
    UpToDate(String),
    /// Check failed (offline, private repo without token, HTTP error, parse error).
    Failed(String),
}

fn make_agent() -> ureq::Agent {
    #[allow(deprecated)]
    let crypto = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::Rustls)
                .unversioned_rustls_crypto_provider(crypto)
                .build(),
        )
        .build()
        .new_agent()
}

/// Checks the configured release URL synchronously (call on a background thread),
/// automatically supporting GitHub pre-releases (`/releases?per_page=20` with numeric
/// semver selection so `V0.1.0-p10` always outranks `V0.1.0-p9`) and retrying once
/// on transient network/TLS timeouts.
pub fn check_for_update_blocking(url: &str, token: &str) -> UpdateCheckOutcome {
    let agent = make_agent();
    let tok = token.trim();
    let trimmed_url = url.trim();

    // GitHub's `/releases/latest` skips pre-releases and returns 404 when only pre-releases exist.
    // On pre-release builds (e.g. `V0.1.0-p10`), check `/releases?per_page=20` first and pick the
    // numerically highest semver tag; on stable builds, check `/releases/latest` first and fall
    // back to `/releases?per_page=20` only on 404.
    let mut candidate_urls: Vec<String> = Vec::with_capacity(2);
    if let Some(base) = trimmed_url.strip_suffix("/releases/latest") {
        let all_releases_url = format!("{base}/releases?per_page=20");
        if current_version().contains('-') {
            candidate_urls.push(all_releases_url);
            candidate_urls.push(trimmed_url.to_string());
        } else {
            candidate_urls.push(trimmed_url.to_string());
            candidate_urls.push(all_releases_url);
        }
    } else {
        candidate_urls.push(trimmed_url.to_string());
    }

    let mut last_err = String::new();
    let mut resp_opt = None;

    'urls: for (idx, target_url) in candidate_urls.iter().enumerate() {
        let has_fallback = idx + 1 < candidate_urls.len();
        for attempt in 0..2 {
            let mut req = agent
                .get(target_url.as_str())
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", &format!("SubsEditor/{}", current_version()));
            if !tok.is_empty() {
                req = req.header("Authorization", &format!("Bearer {tok}"));
            }
            match req.call() {
                Ok(r) => {
                    resp_opt = Some(r);
                    break 'urls;
                }
                Err(ureq::Error::StatusCode(404)) if has_fallback => {
                    // Try fallback endpoint (e.g. `/releases?per_page=1` when only pre-releases exist).
                    continue 'urls;
                }
                Err(ureq::Error::StatusCode(404 | 401 | 403)) => {
                    return UpdateCheckOutcome::Failed(
                        "Repo is private or requires a GitHub token (401/403/404)".to_string(),
                    );
                }
                Err(e) => {
                    last_err = format!("Network error: {e}");
                    if attempt == 0 {
                        std::thread::sleep(Duration::from_millis(1200));
                    }
                }
            }
        }
    }

    let Some(mut resp) = resp_opt else {
        return UpdateCheckOutcome::Failed(last_err);
    };

    let body = match resp.body_mut().read_to_string() {
        Ok(b) => b,
        Err(e) => return UpdateCheckOutcome::Failed(format!("Read error: {e}")),
    };

    let Some(info) = parse_best_release_json(&body, platform_asset_hint()) else {
        return UpdateCheckOutcome::Failed("No published releases found".to_string());
    };

    if is_newer_version(current_version(), &info.tag) {
        UpdateCheckOutcome::Available(info)
    } else {
        UpdateCheckOutcome::UpToDate(info.tag)
    }
}

/// Downloads the release asset into an app-scoped update cache, reporting integer progress `0..=100`.
/// Reuses an already-verified cached APK for the same release `tag` (returns `(path, from_cache)`).
pub fn download_asset_blocking(
    url: &str,
    token: &str,
    tag: &str,
    asset_name: &str,
    mut on_progress: impl FnMut(i32),
) -> Result<(PathBuf, bool), String> {
    let updates_dir = data_dir().join("updates");
    let _ = fs::create_dir_all(&updates_dir);

    let safe_tag: String = tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let safe_name = asset_name
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("subs-editor-update.apk");
    let final_name = if safe_tag.is_empty() {
        safe_name.to_string()
    } else {
        format!("{safe_tag}-{safe_name}")
    };
    let dest = updates_dir.join(&final_name);

    // Instant reuse if this exact version APK was already downloaded & verified (e.g. after granting Unknown Sources)
    if let Ok(meta) = fs::metadata(&dest)
        && meta.len() > 1_000_000
    {
        on_progress(100);
        return Ok((dest, true));
    }

    let agent = make_agent();
    let tok = token.trim();
    let mut last_err = String::new();

    for attempt in 0..2 {
        let mut req = agent
            .get(url.trim())
            .header("Accept", "application/octet-stream")
            .header("User-Agent", &format!("SubsEditor/{}", current_version()));
        if !tok.is_empty() {
            req = req.header("Authorization", &format!("Bearer {tok}"));
        }

        let resp = match req.call() {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Download failed: {e}");
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(1500));
                    continue;
                }
                return Err(last_err);
            }
        };

        let total_len: u64 = resp.body().content_length().unwrap_or(0);

        let part = updates_dir.join(format!("{final_name}.part"));
        let mut out = File::create(&part).map_err(|e| format!("File create failed: {e}"))?;
        let mut reader = resp.into_body().into_reader();
        let mut buf = [0u8; 32 * 1024];
        let mut received: u64 = 0;
        let mut last_pct: i32 = -1;
        let mut read_err: Option<String> = None;

        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    out.write_all(&buf[..n])
                        .map_err(|e| format!("File write failed: {e}"))?;
                    received += n as u64;
                    if let Some(raw_pct) = (received * 100).checked_div(total_len) {
                        let pct = raw_pct.min(100) as i32;
                        if pct != last_pct {
                            last_pct = pct;
                            on_progress(pct);
                        }
                    }
                }
                Err(e) => {
                    read_err = Some(format!("Stream read failed: {e}"));
                    break;
                }
            }
        }

        if let Some(err) = read_err {
            let _ = fs::remove_file(&part);
            last_err = err;
            if attempt == 0 {
                std::thread::sleep(Duration::from_millis(1500));
                continue;
            }
            return Err(last_err);
        }

        out.flush().map_err(|e| format!("Flush failed: {e}"))?;
        drop(out);

        if received < 100_000 || (total_len > 0 && received < total_len) {
            let _ = fs::remove_file(&part);
            last_err = format!("Incomplete download ({received}/{total_len} bytes)");
            if attempt == 0 {
                std::thread::sleep(Duration::from_millis(1500));
                continue;
            }
            return Err(last_err);
        }

        // Clean up older cached APKs before moving the verified new APK into place
        if let Ok(entries) = fs::read_dir(&updates_dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p != part && p != dest {
                    let _ = fs::remove_file(p);
                }
            }
        }
        if fs::rename(&part, &dest).is_err() {
            fs::copy(&part, &dest).map_err(|e| format!("Finalize APK failed: {e}"))?;
            let _ = fs::remove_file(&part);
        }
        on_progress(100);
        return Ok((dest, false));
    }

    Err(last_err)
}

/// Launches the native Android `PackageInstaller` session directly from Rust via JNI.
///
/// Routes `STATUS_PENDING_USER_ACTION` directly through an explicit `PendingIntent.getActivity` trampoline on `NativeActivity` intercepted
/// in `handle_install_callback_intent` before Slint starts, popping up the real Android 10–15
/// system update confirmation dialog.
#[cfg(target_os = "android")]
pub fn install_downloaded_package(apk_path: &std::path::Path, is_persian: bool) -> Result<String, String> {
    use jni::objects::{JObject, JValue};
    use jni::{jni_sig, jni_str};

    let vm = ANDROID_VM
        .get()
        .ok_or_else(|| "Android runtime handle unavailable".to_string())?;

    let attached: Result<Result<String, String>, jni::errors::Error> =
        vm.attach_current_thread(|env| {
            let activity_global = match ANDROID_ACTIVITY
                .get()
                .and_then(|m| m.lock().ok())
                .and_then(|g| g.as_ref().and_then(|r| env.new_global_ref(r.as_obj()).ok()))
            {
                Some(g) => g,
                None => return Ok(Err("Android runtime handle unavailable".to_string())),
            };
            let activity = activity_global.as_obj();
            // 1. Check PackageManager.canRequestPackageInstalls() (API 26+)
            let pm = match env
                .call_method(
                    activity,
                    jni_str!("getPackageManager"),
                    jni_sig!("()Landroid/content/pm/PackageManager;"),
                    &[],
                )
                .and_then(|v| v.l())
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("getPackageManager failed: {e}"))),
            };

            let can_install = env
                .call_method(&pm, jni_str!("canRequestPackageInstalls"), jni_sig!("()Z"), &[])
                .and_then(|v| v.z())
                .unwrap_or(false);

            if !can_install {
                let Ok(action) = env.new_string("android.settings.MANAGE_UNKNOWN_APP_SOURCES") else {
                    return Ok(Err("new_string failed".to_string()));
                };
                let Ok(pkg_uri_str) = env.new_string("package:dev.subs.editor") else {
                    return Ok(Err("new_string failed".to_string()));
                };
                let Ok(uri_cls) = env.find_class(jni_str!("android/net/Uri")) else {
                    return Ok(Err("find_class Uri failed".to_string()));
                };
                let uri = match env
                    .call_static_method(
                        &uri_cls,
                        jni_str!("parse"),
                        jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                        &[JValue::Object(pkg_uri_str.as_ref())],
                    )
                    .and_then(|v| v.l())
                {
                    Ok(v) => v,
                    Err(e) => return Ok(Err(format!("Uri.parse failed: {e}"))),
                };
                let Ok(intent_cls) = env.find_class(jni_str!("android/content/Intent")) else {
                    return Ok(Err("find_class Intent failed".to_string()));
                };
                let intent = match env.new_object(
                    &intent_cls,
                    jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
                    &[JValue::Object(action.as_ref()), JValue::Object(&uri)],
                ) {
                    Ok(v) => v,
                    Err(e) => return Ok(Err(format!("Intent ctor failed: {e}"))),
                };
                let _ = env.call_method(
                    &intent,
                    jni_str!("addFlags"),
                    jni_sig!("(I)Landroid/content/Intent;"),
                    &[JValue::Int(0x1000_0000)], // FLAG_ACTIVITY_NEW_TASK
                );
                let _ = env.call_method(
                    activity,
                    jni_str!("startActivity"),
                    jni_sig!("(Landroid/content/Intent;)V"),
                    &[JValue::Object(&intent)],
                );
                return Ok(Ok(if is_persian {
                    "مجوز «نصب از منابع ناشناخته» را فعال کنید و دوباره روی دانلود و نصب بزنید (فایل ذخیره شده است)".to_string()
                } else {
                    "Allow Install Unknown Apps, then tap Download & Install again (APK cached)".to_string()
                }));
            }

            // 2. Stream APK directly from disk in 64 KB chunks into PackageInstaller.Session
            let mut apk_file = match File::open(apk_path) {
                Ok(f) => f,
                Err(e) => return Ok(Err(format!("APK open failed: {e}"))),
            };
            let file_len = match apk_file.metadata() {
                Ok(m) if m.len() > 0 => m.len() as i64,
                Ok(_) => return Ok(Err("APK file is empty".to_string())),
                Err(e) => return Ok(Err(format!("APK stat failed: {e}"))),
            };

            let installer = match env
                .call_method(
                    &pm,
                    jni_str!("getPackageInstaller"),
                    jni_sig!("()Landroid/content/pm/PackageInstaller;"),
                    &[],
                )
                .and_then(|v| v.l())
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("getPackageInstaller failed: {e}"))),
            };

            let Ok(params_cls) =
                env.find_class(jni_str!("android/content/pm/PackageInstaller$SessionParams"))
            else {
                return Ok(Err("find_class SessionParams failed".to_string()));
            };
            let params = match env.new_object(
                &params_cls,
                jni_sig!("(I)V"),
                &[JValue::Int(1)], // MODE_FULL_INSTALL = 1
            ) {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("SessionParams ctor failed: {e}"))),
            };
            let _ = env.call_method(
                &params,
                jni_str!("setSize"),
                jni_sig!("(J)V"),
                &[JValue::Long(file_len)],
            );

            let session_id = match env
                .call_method(
                    &installer,
                    jni_str!("createSession"),
                    jni_sig!("(Landroid/content/pm/PackageInstaller$SessionParams;)I"),
                    &[JValue::Object(&params)],
                )
                .and_then(|v| v.i())
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("createSession failed: {e}"))),
            };

            let session = match env
                .call_method(
                    &installer,
                    jni_str!("openSession"),
                    jni_sig!("(I)Landroid/content/pm/PackageInstaller$Session;"),
                    &[JValue::Int(session_id)],
                )
                .and_then(|v| v.l())
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("openSession failed: {e}"))),
            };

            let Ok(entry_name) = env.new_string("base.apk") else {
                let _ = env.call_method(&session, jni_str!("abandon"), jni_sig!("()V"), &[]);
                let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);
                return Ok(Err("new_string base.apk failed".to_string()));
            };
            let out_stream = match env
                .call_method(
                    &session,
                    jni_str!("openWrite"),
                    jni_sig!("(Ljava/lang/String;JJ)Ljava/io/OutputStream;"),
                    &[
                        JValue::Object(entry_name.as_ref()),
                        JValue::Long(0),
                        JValue::Long(file_len),
                    ],
                )
                .and_then(|v| v.l())
            {
                Ok(v) => v,
                Err(e) => {
                    env.exception_clear();
                    let _ = env.call_method(&session, jni_str!("abandon"), jni_sig!("()V"), &[]);
                    let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);
                    return Ok(Err(format!("openWrite failed: {e}")));
                }
            };

            let mut io_buf = [0u8; 64 * 1024];
            loop {
                let n = match apk_file.read(&mut io_buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = env.call_method(&out_stream, jni_str!("close"), jni_sig!("()V"), &[]);
                        let _ = env.call_method(&session, jni_str!("abandon"), jni_sig!("()V"), &[]);
                        let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);
                        return Ok(Err(format!("APK read failed: {e}")));
                    }
                };
                let jbytes = match env.byte_array_from_slice(&io_buf[..n]) {
                    Ok(v) => v,
                    Err(e) => {
                        env.exception_clear();
                        let _ = env.call_method(&out_stream, jni_str!("close"), jni_sig!("()V"), &[]);
                        let _ = env.call_method(&session, jni_str!("abandon"), jni_sig!("()V"), &[]);
                        let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);
                        return Ok(Err(format!("byte_array_from_slice failed: {e}")));
                    }
                };
                if let Err(e) = env.call_method(
                    &out_stream,
                    jni_str!("write"),
                    jni_sig!("([B)V"),
                    &[JValue::Object(jbytes.as_ref())],
                ) {
                    env.exception_clear();
                    env.delete_local_ref(jbytes);
                    let _ = env.call_method(&out_stream, jni_str!("close"), jni_sig!("()V"), &[]);
                    let _ = env.call_method(&session, jni_str!("abandon"), jni_sig!("()V"), &[]);
                    let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);
                    return Ok(Err(format!("OutputStream.write failed: {e}")));
                }
                env.delete_local_ref(jbytes);
            }

            if let Err(e) = env.call_method(
                &session,
                jni_str!("fsync"),
                jni_sig!("(Ljava/io/OutputStream;)V"),
                &[JValue::Object(&out_stream)],
            ) {
                env.exception_clear();
                let _ = env.call_method(&out_stream, jni_str!("close"), jni_sig!("()V"), &[]);
                let _ = env.call_method(&session, jni_str!("abandon"), jni_sig!("()V"), &[]);
                let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);
                return Ok(Err(format!("session.fsync failed: {e}")));
            }
            let _ = env.call_method(&out_stream, jni_str!("close"), jni_sig!("()V"), &[]);

            // 3. Commit session with explicit mutable Activity PendingIntent so Android 10–15 invokes
            //    `handle_install_callback_intent` which immediately launches the system confirmation sheet
            let activity_cls = match env.get_object_class(activity) {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("get_object_class failed: {e}"))),
            };
            let intent_cls = match env.find_class(jni_str!("android/content/Intent")) {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("find_class Intent failed: {e}"))),
            };
            let status_intent = match env.new_object(
                &intent_cls,
                jni_sig!("(Landroid/content/Context;Ljava/lang/Class;)V"),
                &[JValue::Object(activity), JValue::Object(activity_cls.as_ref())],
            ) {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("status Intent ctor failed: {e}"))),
            };
            let Ok(action) = env.new_string(ACTION_INSTALL_STATUS) else {
                return Ok(Err("new_string action failed".to_string()));
            };
            let _ = env.call_method(
                &status_intent,
                jni_str!("setAction"),
                jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(action.as_ref())],
            );

            // Android 14/15 (API 34+): explicitly opt in PendingIntent creator BAL privileges
            // (`ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED = 1`) so PackageInstaller
            // can launch our NativeActivity trampoline while Subs Editor is visible.
            let opts_bundle: Option<JObject> = env
                .find_class(jni_str!("android/app/ActivityOptions"))
                .ok()
                .and_then(|ao_cls| {
                    let opts = env
                        .call_static_method(
                            &ao_cls,
                            jni_str!("makeBasic"),
                            jni_sig!("()Landroid/app/ActivityOptions;"),
                            &[],
                        )
                        .ok()?
                        .l()
                        .ok()?;
                    if env
                        .call_method(
                            &opts,
                            jni_str!("setPendingIntentCreatorBackgroundActivityStartMode"),
                            jni_sig!("(I)Landroid/app/ActivityOptions;"),
                            &[JValue::Int(1)],
                        )
                        .is_err()
                    {
                        env.exception_clear();
                    }
                    env.call_method(&opts, jni_str!("toBundle"), jni_sig!("()Landroid/os/Bundle;"), &[])
                        .ok()?
                        .l()
                        .ok()
                });
            if env.exception_check() {
                env.exception_clear();
            }

            let pi_cls = match env.find_class(jni_str!("android/app/PendingIntent")) {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("find_class PendingIntent failed: {e}"))),
            };
            // FLAG_UPDATE_CURRENT (0x0800_0000) | FLAG_MUTABLE (0x0200_0000)
            let pending = match if let Some(bundle) = opts_bundle {
                env.call_static_method(
                    &pi_cls,
                    jni_str!("getActivity"),
                    jni_sig!("(Landroid/content/Context;ILandroid/content/Intent;ILandroid/os/Bundle;)Landroid/app/PendingIntent;"),
                    &[
                        JValue::Object(activity),
                        JValue::Int(session_id),
                        JValue::Object(&status_intent),
                        JValue::Int(0x0A00_0000),
                        JValue::Object(&bundle),
                    ],
                )
            } else {
                env.call_static_method(
                    &pi_cls,
                    jni_str!("getActivity"),
                    jni_sig!("(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;"),
                    &[
                        JValue::Object(activity),
                        JValue::Int(session_id),
                        JValue::Object(&status_intent),
                        JValue::Int(0x0A00_0000),
                    ],
                )
            }
            .and_then(|v| v.l())
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("PendingIntent.getActivity failed: {e}"))),
            };

            let sender = match env
                .call_method(
                    &pending,
                    jni_str!("getIntentSender"),
                    jni_sig!("()Landroid/content/IntentSender;"),
                    &[],
                )
                .and_then(|v| v.l())
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("getIntentSender failed: {e}"))),
            };

            if let Err(e) = env.call_method(
                &session,
                jni_str!("commit"),
                jni_sig!("(Landroid/content/IntentSender;)V"),
                &[JValue::Object(&sender)],
            ) {
                env.exception_clear();
                let _ = env.call_method(&session, jni_str!("abandon"), jni_sig!("()V"), &[]);
                let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);
                return Ok(Err(format!("session.commit failed: {e}")));
            }
            let _ = env.call_method(&session, jni_str!("close"), jni_sig!("()V"), &[]);

            Ok(Ok(if is_persian {
                "پنجره نصب سیستم باز شد — برای تکمیل، روی به‌روزرسانی بزنید".to_string()
            } else {
                "System installer opened — confirm update to finish".to_string()
            }))
        });

    match attached {
        Ok(res) => res,
        Err(e) => Err(format!("JNI attach failed: {e}")),
    }
}

/// On desktop targets, reports where the downloaded binary was saved.
#[cfg(not(target_os = "android"))]
pub fn install_downloaded_package(path: &std::path::Path, is_persian: bool) -> Result<String, String> {
    if is_persian {
        Ok(format!("فایل ذخیره شد در: {}", path.display()))
    } else {
        Ok(format!("Downloaded to {}", path.display()))
    }
}

/// Returns Android `ApplicationInfo.nativeLibraryDir` where bundled `libffmpeg_bin.so` lives.
#[cfg(target_os = "android")]
pub fn android_native_lib_dir() -> Option<PathBuf> {
    use jni::{jni_sig, jni_str};

    let vm = ANDROID_VM.get()?;
    vm.attach_current_thread(|env| -> jni::errors::Result<Option<PathBuf>> {
        let Some(activity_global) = ANDROID_ACTIVITY
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|g| g.as_ref().and_then(|r| env.new_global_ref(r.as_obj()).ok()))
        else {
            return Ok(None);
        };
        let activity = activity_global.as_obj();
        let app_info = env
            .call_method(
                activity,
                jni_str!("getApplicationInfo"),
                jni_sig!("()Landroid/content/pm/ApplicationInfo;"),
                &[],
            )?
            .l()?;
        let dir_obj = env
            .get_field(
                &app_info,
                jni_str!("nativeLibraryDir"),
                jni_sig!("Ljava/lang/String;"),
            )?
            .l()?;
        if dir_obj.as_raw().is_null() {
            return Ok(None);
        }
        let jstr = env.cast_local::<jni::objects::JString>(dir_obj)?;
        let s = jstr.try_to_string(env)?;
        Ok(Some(PathBuf::from(s)))
    })
    .ok()
    .flatten()
}

/// Ensures Android 11+ all-files storage access so translators can browse & export anywhere.
/// Returns `Ok(true)` if already granted, or opens system settings and returns `Ok(false)`.
#[cfg(target_os = "android")]
pub fn ensure_android_storage_access() -> Result<bool, String> {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    let vm = ANDROID_VM
        .get()
        .ok_or_else(|| "Android runtime handle unavailable".to_string())?;

    let attached: Result<Result<bool, String>, jni::errors::Error> =
        vm.attach_current_thread(|env| {
            let activity_global = match ANDROID_ACTIVITY
                .get()
                .and_then(|m| m.lock().ok())
                .and_then(|g| g.as_ref().and_then(|r| env.new_global_ref(r.as_obj()).ok()))
            {
                Some(g) => g,
                None => return Ok(Err("Android runtime handle unavailable".to_string())),
            };
            let activity = activity_global.as_obj();
            let env_cls = match env.find_class(jni_str!("android/os/Environment")) {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("find_class Environment failed: {e}"))),
            };
            let is_mgr = env
                .call_static_method(
                    &env_cls,
                    jni_str!("isExternalStorageManager"),
                    jni_sig!("()Z"),
                    &[],
                )
                .and_then(|v| v.z())
                .unwrap_or(true);
            if is_mgr {
                return Ok(Ok(true));
            }

            let Ok(action) = env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")
            else {
                return Ok(Err("new_string failed".to_string()));
            };
            let Ok(pkg_uri_str) = env.new_string("package:dev.subs.editor") else {
                return Ok(Err("new_string failed".to_string()));
            };
            let Ok(uri_cls) = env.find_class(jni_str!("android/net/Uri")) else {
                return Ok(Err("find_class Uri failed".to_string()));
            };
            let uri = match env
                .call_static_method(
                    &uri_cls,
                    jni_str!("parse"),
                    jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                    &[JValue::Object(pkg_uri_str.as_ref())],
                )
                .and_then(|v| v.l())
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("Uri.parse failed: {e}"))),
            };
            let Ok(intent_cls) = env.find_class(jni_str!("android/content/Intent")) else {
                return Ok(Err("find_class Intent failed".to_string()));
            };
            let intent = match env.new_object(
                &intent_cls,
                jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
                &[JValue::Object(action.as_ref()), JValue::Object(&uri)],
            ) {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("Intent ctor failed: {e}"))),
            };
            let _ = env.call_method(
                &intent,
                jni_str!("addFlags"),
                jni_sig!("(I)Landroid/content/Intent;"),
                &[JValue::Int(0x1000_0000)],
            );
            let _ = env.call_method(
                activity,
                jni_str!("startActivity"),
                jni_sig!("(Landroid/content/Intent;)V"),
                &[JValue::Object(&intent)],
            );
            Ok(Ok(false))
        });

    match attached {
        Ok(res) => res,
        Err(e) => Err(format!("JNI attach failed: {e}")),
    }
}

#[cfg(not(target_os = "android"))]
pub fn ensure_android_storage_access() -> Result<bool, String> {
    Ok(true)
}

/// Copies UTF-8 plain text into the OS clipboard (pure Rust Android `ClipboardManager` JNI or Desktop `arboard`).
#[cfg(target_os = "android")]
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    if ANDROID_VM.get().is_none() {
        return Err("Android runtime handle unavailable".to_string());
    }
    let owned_text = text.to_string();

    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
    std::thread::spawn(move || {
        let Some(vm) = ANDROID_VM.get() else {
            let _ = tx.send(Err("Android runtime handle unavailable".to_string()));
            return;
        };
        let attached: Result<Result<(), String>, jni::errors::Error> =
            vm.attach_current_thread(|env| {
                let activity_global = match ANDROID_ACTIVITY
                    .get()
                    .and_then(|m| m.lock().ok())
                    .and_then(|g| g.as_ref().and_then(|r| env.new_global_ref(r.as_obj()).ok()))
                {
                    Some(g) => g,
                    None => return Ok(Err("Android runtime handle unavailable".to_string())),
                };
                let activity = activity_global.as_obj();
                // Ensure this helper thread has an Android Looper before touching ClipboardManager.
                if let Ok(looper_cls) = env.find_class(jni_str!("android/os/Looper")) {
                    let my_looper = env
                        .call_static_method(
                            &looper_cls,
                            jni_str!("myLooper"),
                            jni_sig!("()Landroid/os/Looper;"),
                            &[],
                        )
                        .and_then(|v| v.l())
                        .ok();
                    if my_looper.is_none_or(|o| o.is_null()) {
                        let _ = env.call_static_method(
                            &looper_cls,
                            jni_str!("prepare"),
                            jni_sig!("()V"),
                            &[],
                        );
                    }
                    env.exception_clear();
                }

                let Ok(svc_name) = env.new_string("clipboard") else {
                    return Ok(Err("new_string clipboard failed".to_string()));
                };
                let cm = match env
                    .call_method(
                        activity,
                        jni_str!("getSystemService"),
                        jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                        &[JValue::Object(svc_name.as_ref())],
                    )
                    .and_then(|v| v.l())
                {
                    Ok(v) if !v.is_null() => v,
                    Ok(_) => return Ok(Err("ClipboardManager returned null".to_string())),
                    Err(e) => {
                        env.exception_clear();
                        return Ok(Err(format!("getSystemService failed: {e}")));
                    }
                };
                let Ok(clip_cls) = env.find_class(jni_str!("android/content/ClipData")) else {
                    env.exception_clear();
                    return Ok(Err("find_class ClipData failed".to_string()));
                };
                let Ok(label) = env.new_string("Subs Editor") else {
                    return Ok(Err("new_string label failed".to_string()));
                };
                let Ok(content) = env.new_string(&owned_text) else {
                    return Ok(Err("new_string content failed".to_string()));
                };
                let clip = match env
                    .call_static_method(
                        &clip_cls,
                        jni_str!("newPlainText"),
                        jni_sig!("(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"),
                        &[JValue::Object(label.as_ref()), JValue::Object(content.as_ref())],
                    )
                    .and_then(|v| v.l())
                {
                    Ok(v) if !v.is_null() => v,
                    Ok(_) => return Ok(Err("ClipData.newPlainText returned null".to_string())),
                    Err(e) => {
                        env.exception_clear();
                        return Ok(Err(format!("ClipData.newPlainText failed: {e}")));
                    }
                };
                match env.call_method(
                    &cm,
                    jni_str!("setPrimaryClip"),
                    jni_sig!("(Landroid/content/ClipData;)V"),
                    &[JValue::Object(&clip)],
                ) {
                    Ok(_) => Ok(Ok(())),
                    Err(e) => {
                        env.exception_clear();
                        Ok(Err(format!("setPrimaryClip failed: {e}")))
                    }
                }
            });
        let result = match attached {
            Ok(inner) => inner,
            Err(e) => Err(format!("JNI attach failed: {e}")),
        };
        let _ = tx.send(result);
    });

    rx.recv_timeout(Duration::from_secs(3))
        .map_err(|_| "Clipboard timed out".to_string())?
}

/// Copies UTF-8 plain text into the OS clipboard on Desktop platforms via `arboard`.
#[cfg(not(target_os = "android"))]
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
    cb.set_text(text.to_string())
        .map_err(|e| format!("Copy failed: {e}"))
}
