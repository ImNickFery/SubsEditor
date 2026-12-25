//! Pure Rust HTTPS release checker, APK downloader, settings persistence,
//! and native Android `PackageInstaller` launcher via `jni` (zero Kotlin/Java).

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sub_app_core::{
    AppSettings, RecentProject, ReleaseInfo, decode_recent_projects, encode_recent_projects,
    is_newer_version, parse_release_json,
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
static ANDROID_BRIDGE: OnceLock<(jni::JavaVM, jni::objects::GlobalRef)> = OnceLock::new();

/// Returns the cached Android `JavaVM` reference for pure Rust JNI audio playback.
#[cfg(target_os = "android")]
pub(crate) fn android_java_vm() -> Option<&'static jni::JavaVM> {
    ANDROID_BRIDGE.get().map(|(vm, _)| vm)
}

#[cfg(target_os = "android")]
const ACTION_INSTALL_STATUS: &str = "dev.subs.editor.ACTION_INSTALL_STATUS";

/// Intercepts `PackageInstaller` `PendingIntent.getActivity` callbacks on a trampoline
/// `NativeActivity` BEFORE Slint initializes, launching Android's native system install
/// confirmation dialog (`Intent.EXTRA_INTENT`) in 100% Pure Rust (zero Kotlin/Java).
#[cfg(target_os = "android")]
pub fn handle_install_callback_intent(app: &slint::android::AndroidApp) -> bool {
    use jni::objects::{JObject, JString, JValue};

    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if vm_ptr.is_null() || act_ptr.is_null() {
        return false;
    }
    // SAFETY: `android-activity` guarantees these pointers remain valid for this Activity's lifetime.
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(vm_ptr) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return false;
    };
    let activity = unsafe { JObject::from_raw(act_ptr) };

    let Ok(intent) = env
        .call_method(&activity, "getIntent", "()Landroid/content/Intent;", &[])
        .and_then(|v| v.l())
    else {
        let _ = env.exception_clear();
        return false;
    };
    if intent.is_null() {
        return false;
    }

    let action_str: String = env
        .call_method(&intent, "getAction", "()Ljava/lang/String;", &[])
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.is_null())
        .and_then(|o| {
            let js: JString = o.into();
            env.get_string(&js).ok().map(String::from)
        })
        .unwrap_or_default();

    if action_str != ACTION_INSTALL_STATUS {
        return false;
    }

    // Read PackageInstaller.EXTRA_STATUS ("android.content.pm.extra.STATUS")
    if let Ok(key_status) = env.new_string("android.content.pm.extra.STATUS") {
        let status = env
            .call_method(
                &intent,
                "getIntExtra",
                "(Ljava/lang/String;I)I",
                &[JValue::Object(&key_status.into()), JValue::Int(-99)],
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
                    "getParcelableExtra",
                    "(Ljava/lang/String;)Landroid/os/Parcelable;",
                    &[JValue::Object(&key_intent.into())],
                )
                .and_then(|v| v.l())
            && !confirm_obj.is_null()
        {
            let _ = env.call_method(
                &activity,
                "startActivity",
                "(Landroid/content/Intent;)V",
                &[JValue::Object(&confirm_obj)],
            );
        }
    }

    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    true
}

/// Captures Android runtime handles once during `android_main` for pure Rust `PackageInstaller` JNI.
#[cfg(target_os = "android")]
pub fn register_android_app(app: &slint::android::AndroidApp) {
    if let Some(dir) = app.internal_data_path() {
        let _ = APP_DATA_DIR.set(dir);
    }
    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if !vm_ptr.is_null() && !act_ptr.is_null() {
        // SAFETY: `android-activity` guarantees these pointers remain valid for the activity lifetime.
        let vm_res = unsafe { jni::JavaVM::from_raw(vm_ptr) };
        if let Ok(vm) = vm_res {
            let global_opt = vm.attach_current_thread().ok().and_then(|env| {
                let act_obj = unsafe { jni::objects::JObject::from_raw(act_ptr) };
                env.new_global_ref(act_obj).ok()
            });
            if let Some(global) = global_opt {
                let _ = ANDROID_BRIDGE.set((vm, global));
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
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .build()
}

/// Checks the configured release URL synchronously (call on a background thread),
/// automatically retrying once on transient network/TLS timeouts.
pub fn check_for_update_blocking(url: &str, token: &str) -> UpdateCheckOutcome {
    let agent = make_agent();
    let tok = token.trim();
    let mut last_err = String::new();

    let mut resp_opt = None;
    for attempt in 0..2 {
        let mut req = agent
            .get(url.trim())
            .set("Accept", "application/vnd.github+json")
            .set("User-Agent", &format!("SubsEditor/{}", current_version()));
        if !tok.is_empty() {
            req = req.set("Authorization", &format!("Bearer {tok}"));
        }
        match req.call() {
            Ok(r) => {
                resp_opt = Some(r);
                break;
            }
            Err(ureq::Error::Status(404 | 401 | 403, _)) => {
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

    let Some(resp) = resp_opt else {
        return UpdateCheckOutcome::Failed(last_err);
    };

    let body = match resp.into_string() {
        Ok(b) => b,
        Err(e) => return UpdateCheckOutcome::Failed(format!("Read error: {e}")),
    };

    let Some(info) = parse_release_json(&body, platform_asset_hint()) else {
        return UpdateCheckOutcome::Failed("Invalid release metadata JSON".to_string());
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
            .set("Accept", "application/octet-stream")
            .set("User-Agent", &format!("SubsEditor/{}", current_version()));
        if !tok.is_empty() {
            req = req.set("Authorization", &format!("Bearer {tok}"));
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

        let total_len: u64 = resp
            .header("Content-Length")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        let part = updates_dir.join(format!("{final_name}.part"));
        let mut out = File::create(&part).map_err(|e| format!("File create failed: {e}"))?;
        let mut reader = resp.into_reader();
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
/// Zero Kotlin/Java helpers, zero `FileProvider`. Routes `STATUS_PENDING_USER_ACTION`
/// through an explicit `PendingIntent.getActivity` trampoline on `NativeActivity` intercepted
/// in `handle_install_callback_intent` before Slint starts, popping up the real Android 10–15
/// system update confirmation dialog.
#[cfg(target_os = "android")]
pub fn install_downloaded_package(apk_path: &std::path::Path, is_persian: bool) -> Result<String, String> {
    use jni::objects::{JObject, JValue};

    let (vm, activity_ref) = ANDROID_BRIDGE
        .get()
        .ok_or_else(|| "Android runtime handle unavailable".to_string())?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("JNI attach failed: {e}"))?;
    let activity = activity_ref.as_obj();

    // 1. Check PackageManager.canRequestPackageInstalls() (API 26+)
    let pm = env
        .call_method(
            activity,
            "getPackageManager",
            "()Landroid/content/pm/PackageManager;",
            &[],
        )
        .and_then(|v| v.l())
        .map_err(|e| format!("getPackageManager failed: {e}"))?;

    let can_install = env
        .call_method(&pm, "canRequestPackageInstalls", "()Z", &[])
        .and_then(|v| v.z())
        .unwrap_or(false);

    if !can_install {
        let action = env
            .new_string("android.settings.MANAGE_UNKNOWN_APP_SOURCES")
            .map_err(|e| format!("new_string failed: {e}"))?;
        let pkg_uri_str = env
            .new_string("package:dev.subs.editor")
            .map_err(|e| format!("new_string failed: {e}"))?;
        let uri_cls = env
            .find_class("android/net/Uri")
            .map_err(|e| format!("find_class Uri failed: {e}"))?;
        let uri = env
            .call_static_method(
                uri_cls,
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&pkg_uri_str.into())],
            )
            .and_then(|v| v.l())
            .map_err(|e| format!("Uri.parse failed: {e}"))?;
        let intent_cls = env
            .find_class("android/content/Intent")
            .map_err(|e| format!("find_class Intent failed: {e}"))?;
        let intent = env
            .new_object(
                intent_cls,
                "(Ljava/lang/String;Landroid/net/Uri;)V",
                &[JValue::Object(&action.into()), JValue::Object(&uri)],
            )
            .map_err(|e| format!("Intent ctor failed: {e}"))?;
        let _ = env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(0x1000_0000)], // FLAG_ACTIVITY_NEW_TASK
        );
        let _ = env.call_method(
            activity,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        );
        return Ok(if is_persian {
            "مجوز «نصب از منابع ناشناخته» را فعال کنید و دوباره روی دانلود و نصب بزنید (فایل ذخیره شده است)".to_string()
        } else {
            "Allow Install Unknown Apps, then tap Download & Install again (APK cached)".to_string()
        });
    }

    // 2. Stream APK into PackageInstaller.Session
    let file_bytes = fs::read(apk_path).map_err(|e| format!("APK read failed: {e}"))?;
    let file_len = file_bytes.len() as i64;

    let installer = env
        .call_method(
            &pm,
            "getPackageInstaller",
            "()Landroid/content/pm/PackageInstaller;",
            &[],
        )
        .and_then(|v| v.l())
        .map_err(|e| format!("getPackageInstaller failed: {e}"))?;

    let params_cls = env
        .find_class("android/content/pm/PackageInstaller$SessionParams")
        .map_err(|e| format!("find_class SessionParams failed: {e}"))?;
    let params = env
        .new_object(params_cls, "(I)V", &[JValue::Int(1)]) // MODE_FULL_INSTALL = 1
        .map_err(|e| format!("SessionParams ctor failed: {e}"))?;
    let _ = env.call_method(&params, "setSize", "(J)V", &[JValue::Long(file_len)]);

    let session_id = env
        .call_method(
            &installer,
            "createSession",
            "(Landroid/content/pm/PackageInstaller$SessionParams;)I",
            &[JValue::Object(&params)],
        )
        .and_then(|v| v.i())
        .map_err(|e| format!("createSession failed: {e}"))?;

    let session = env
        .call_method(
            &installer,
            "openSession",
            "(I)Landroid/content/pm/PackageInstaller$Session;",
            &[JValue::Int(session_id)],
        )
        .and_then(|v| v.l())
        .map_err(|e| format!("openSession failed: {e}"))?;

    let entry_name = env
        .new_string("base.apk")
        .map_err(|e| format!("new_string base.apk failed: {e}"))?;
    let out_stream = env
        .call_method(
            &session,
            "openWrite",
            "(Ljava/lang/String;JJ)Ljava/io/OutputStream;",
            &[
                JValue::Object(&entry_name.into()),
                JValue::Long(0),
                JValue::Long(file_len),
            ],
        )
        .and_then(|v| v.l())
        .map_err(|e| {
            let _ = env.call_method(&session, "abandon", "()V", &[]);
            format!("openWrite failed: {e}")
        })?;

    for chunk in file_bytes.chunks(64 * 1024) {
        let jbytes = env
            .byte_array_from_slice(chunk)
            .map_err(|e| format!("byte_array_from_slice failed: {e}"))?;
        let obj: JObject = jbytes.into();
        env.call_method(&out_stream, "write", "([B)V", &[JValue::Object(&obj)])
            .map_err(|e| format!("OutputStream.write failed: {e}"))?;
    }

    env.call_method(
        &session,
        "fsync",
        "(Ljava/io/OutputStream;)V",
        &[JValue::Object(&out_stream)],
    )
    .map_err(|e| format!("session.fsync failed: {e}"))?;
    let _ = env.call_method(&out_stream, "close", "()V", &[]);

    // 3. Commit session with explicit mutable Activity PendingIntent so Android 10–15 invokes
    //    `handle_install_callback_intent` which immediately launches the system confirmation sheet
    let activity_cls = env
        .get_object_class(activity)
        .map_err(|e| format!("get_object_class failed: {e}"))?;
    let cls_obj: JObject = activity_cls.into();
    let intent_cls = env
        .find_class("android/content/Intent")
        .map_err(|e| format!("find_class Intent failed: {e}"))?;
    let status_intent = env
        .new_object(
            &intent_cls,
            "(Landroid/content/Context;Ljava/lang/Class;)V",
            &[JValue::Object(activity), JValue::Object(&cls_obj)],
        )
        .map_err(|e| format!("status Intent ctor failed: {e}"))?;
    let action = env
        .new_string(ACTION_INSTALL_STATUS)
        .map_err(|e| format!("new_string action failed: {e}"))?;
    let _ = env.call_method(
        &status_intent,
        "setAction",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &[JValue::Object(&action.into())],
    );

    // Android 14/15 (API 34+): explicitly opt in PendingIntent creator BAL privileges
    // (`ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED = 1`) so PackageInstaller
    // can launch our NativeActivity trampoline while Subs Editor is visible.
    let opts_bundle: Option<JObject> = env
        .find_class("android/app/ActivityOptions")
        .ok()
        .and_then(|ao_cls| {
            let opts = env
                .call_static_method(ao_cls, "makeBasic", "()Landroid/app/ActivityOptions;", &[])
                .ok()?
                .l()
                .ok()?;
            if env
                .call_method(
                    &opts,
                    "setPendingIntentCreatorBackgroundActivityStartMode",
                    "(I)Landroid/app/ActivityOptions;",
                    &[JValue::Int(1)],
                )
                .is_err()
            {
                let _ = env.exception_clear();
            }
            env.call_method(&opts, "toBundle", "()Landroid/os/Bundle;", &[])
                .ok()?
                .l()
                .ok()
        });
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }

    let pi_cls = env
        .find_class("android/app/PendingIntent")
        .map_err(|e| format!("find_class PendingIntent failed: {e}"))?;
    // FLAG_UPDATE_CURRENT (0x0800_0000) | FLAG_MUTABLE (0x0200_0000)
    let pending = if let Some(bundle) = opts_bundle {
        env.call_static_method(
            &pi_cls,
            "getActivity",
            "(Landroid/content/Context;ILandroid/content/Intent;ILandroid/os/Bundle;)Landroid/app/PendingIntent;",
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
            "getActivity",
            "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
            &[
                JValue::Object(activity),
                JValue::Int(session_id),
                JValue::Object(&status_intent),
                JValue::Int(0x0A00_0000),
            ],
        )
    }
    .and_then(|v| v.l())
    .map_err(|e| format!("PendingIntent.getActivity failed: {e}"))?;

    let sender = env
        .call_method(
            &pending,
            "getIntentSender",
            "()Landroid/content/IntentSender;",
            &[],
        )
        .and_then(|v| v.l())
        .map_err(|e| format!("getIntentSender failed: {e}"))?;

    env.call_method(
        &session,
        "commit",
        "(Landroid/content/IntentSender;)V",
        &[JValue::Object(&sender)],
    )
    .map_err(|e| format!("session.commit failed: {e}"))?;
    let _ = env.call_method(&session, "close", "()V", &[]);

    Ok(if is_persian {
        "پنجره نصب سیستم باز شد — برای تکمیل، روی به‌روزرسانی بزنید".to_string()
    } else {
        "System installer opened — confirm update to finish".to_string()
    })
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
    let (vm, activity_ref) = ANDROID_BRIDGE.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = activity_ref.as_obj();
    let app_info = env
        .call_method(
            activity,
            "getApplicationInfo",
            "()Landroid/content/pm/ApplicationInfo;",
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    let dir_obj = env
        .get_field(&app_info, "nativeLibraryDir", "Ljava/lang/String;")
        .ok()?
        .l()
        .ok()?;
    if dir_obj.is_null() {
        return None;
    }
    let jstr: jni::objects::JString = dir_obj.into();
    let s: String = env.get_string(&jstr).ok()?.into();
    Some(PathBuf::from(s))
}

/// Ensures Android 11+ all-files storage access so translators can browse & export anywhere.
/// Returns `Ok(true)` if already granted, or opens system settings and returns `Ok(false)`.
#[cfg(target_os = "android")]
pub fn ensure_android_storage_access() -> Result<bool, String> {
    use jni::objects::JValue;
    let (vm, activity_ref) = ANDROID_BRIDGE
        .get()
        .ok_or_else(|| "Android runtime handle unavailable".to_string())?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("JNI attach failed: {e}"))?;
    let activity = activity_ref.as_obj();

    let env_cls = env
        .find_class("android/os/Environment")
        .map_err(|e| format!("find_class Environment failed: {e}"))?;
    let is_mgr = env
        .call_static_method(&env_cls, "isExternalStorageManager", "()Z", &[])
        .and_then(|v| v.z())
        .unwrap_or(true);
    if is_mgr {
        return Ok(true);
    }

    let action = env
        .new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")
        .map_err(|e| format!("new_string failed: {e}"))?;
    let pkg_uri_str = env
        .new_string("package:dev.subs.editor")
        .map_err(|e| format!("new_string failed: {e}"))?;
    let uri_cls = env
        .find_class("android/net/Uri")
        .map_err(|e| format!("find_class Uri failed: {e}"))?;
    let uri = env
        .call_static_method(
            uri_cls,
            "parse",
            "(Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(&pkg_uri_str.into())],
        )
        .and_then(|v| v.l())
        .map_err(|e| format!("Uri.parse failed: {e}"))?;
    let intent_cls = env
        .find_class("android/content/Intent")
        .map_err(|e| format!("find_class Intent failed: {e}"))?;
    let intent = env
        .new_object(
            intent_cls,
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[JValue::Object(&action.into()), JValue::Object(&uri)],
        )
        .map_err(|e| format!("Intent ctor failed: {e}"))?;
    let _ = env.call_method(
        &intent,
        "addFlags",
        "(I)Landroid/content/Intent;",
        &[JValue::Int(0x1000_0000)],
    );
    let _ = env.call_method(
        activity,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(&intent)],
    );
    Ok(false)
}

#[cfg(not(target_os = "android"))]
pub fn ensure_android_storage_access() -> Result<bool, String> {
    Ok(true)
}
