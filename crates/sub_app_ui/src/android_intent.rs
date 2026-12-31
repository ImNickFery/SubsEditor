//! Pure Rust Android & Desktop external subtitle opener (`ACTION_VIEW` / `ACTION_EDIT` / `ACTION_SEND`).
//!
//! Reads incoming `content://` (via Android `ContentResolver`) and `file://` URIs directly in Rust
//! via JNI `0.22`, supports both cold-start and warm-start handoff into the running Slint editor,
//! and safely resolves writable `/sdcard/` paths only when verified on disk.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Maximum incoming external subtitle payload accepted (50 MiB).
const MAX_EXTERNAL_SUB_BYTES: usize = 50 * 1024 * 1024;

/// A subtitle payload received from Android ("Open With" / "Share") or Desktop CLI arguments.
#[derive(Debug, Clone)]
pub struct IncomingExternalSubtitle {
    /// Human-readable filename (e.g. `Episode.01.srt` or `Movie.ass`).
    pub display_name: String,
    /// Raw file bytes (already read while Android's temporary URI grant was active).
    pub bytes: Vec<u8>,
    /// Verified writable path on local storage when available (enables direct in-place Save).
    pub disk_path: Option<PathBuf>,
}

static PENDING_EXTERNAL_SUB: Mutex<Option<IncomingExternalSubtitle>> = Mutex::new(None);
static EXTERNAL_SUB_SEQ: AtomicU64 = AtomicU64::new(0);

/// Queues an external subtitle payload for the running (or starting) Slint UI and wakes the event loop.
pub fn enqueue_external_subtitle(sub: IncomingExternalSubtitle) {
    if let Ok(mut guard) = PENDING_EXTERNAL_SUB.lock() {
        *guard = Some(sub);
    }
    EXTERNAL_SUB_SEQ.fetch_add(1, Ordering::SeqCst);
    let _ = slint::invoke_from_event_loop(|| {});
}

/// Monotonic sequence number incremented whenever a new external subtitle is queued.
pub fn external_subtitle_seq() -> u64 {
    EXTERNAL_SUB_SEQ.load(Ordering::SeqCst)
}

/// Consumes the latest pending external subtitle payload, if any.
pub fn take_pending_external_subtitle() -> Option<IncomingExternalSubtitle> {
    PENDING_EXTERNAL_SUB.lock().ok().and_then(|mut g| g.take())
}

/// Reads a local subtitle file path (used by Desktop CLI / OS file association) and queues it.
pub fn enqueue_external_file_path(path: PathBuf) -> Result<(), String> {
    let meta = fs::metadata(&path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("Not a file: {}", path.display()));
    }
    if meta.len() as usize > MAX_EXTERNAL_SUB_BYTES {
        return Err("Subtitle file exceeds 50 MB safety limit".to_string());
    }
    let bytes = fs::read(&path).map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    let raw_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("subtitle.srt");
    let display_name = sanitize_display_name(raw_name, "srt");
    enqueue_external_subtitle(IncomingExternalSubtitle {
        display_name,
        bytes,
        disk_path: Some(path),
    });
    Ok(())
}

/// Decodes RFC 3986 percent-encoded UTF-8 sequences (e.g. `%20`, `%3A`, Persian/Korean UTF-8 names).
pub fn percent_decode_uri_component(input: &str) -> String {
    let raw = input.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(raw[i + 1]), hex_nibble(raw[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Produces a clean, safe display filename without directory separators or control characters.
pub fn sanitize_display_name(raw: &str, fallback_ext: &str) -> String {
    let decoded = percent_decode_uri_component(raw);
    let tail = decoded
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&decoded)
        .rsplit(':')
        .next()
        .unwrap_or(&decoded);
    let cleaned: String = tail
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        format!("subtitle.{fallback_ext}")
    } else {
        trimmed.to_string()
    }
}

/// Extracts candidate local filesystem paths from an Android `file://` or `content://` URI string.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn candidate_android_paths_from_uri(uri_str: &str) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let stripped = uri_str.split(['?', '#']).next().unwrap_or(uri_str);

    if let Some(rest) = stripped.strip_prefix("file://") {
        let decoded = percent_decode_uri_component(rest);
        if !decoded.is_empty() {
            candidates.push(PathBuf::from(decoded));
        }
        return candidates;
    }

    if let Some(rest) = stripped.strip_prefix("content://") {
        let decoded = percent_decode_uri_component(rest);
        // 1. Standard Android ExternalStorageProvider (`primary:Download/foo.srt`)
        if let Some(pos) = decoded.rfind("primary:") {
            let rel = decoded[pos + "primary:".len()..].trim_start_matches('/');
            if !rel.is_empty() && !rel.contains("..") {
                candidates.push(PathBuf::from("/sdcard").join(rel));
                candidates.push(PathBuf::from("/storage/emulated/0").join(rel));
            }
        }
        // 2. Providers embedding absolute storage paths (`/storage/emulated/0/...` or `/sdcard/...`)
        for marker in ["/storage/emulated/0/", "/sdcard/"] {
            if let Some(pos) = decoded.find(marker) {
                let abs = &decoded[pos..];
                if !abs.contains("..") {
                    candidates.push(PathBuf::from(abs));
                }
            }
        }
        // 3. FileProvider external_files convention (`.../external_files/Download/foo.srt`)
        if let Some(pos) = decoded.find("/external_files/") {
            let rel = decoded[pos + "/external_files/".len()..].trim_start_matches('/');
            if !rel.is_empty() && !rel.contains("..") {
                candidates.push(PathBuf::from("/sdcard").join(rel));
                candidates.push(PathBuf::from("/storage/emulated/0").join(rel));
            }
        }
    }

    candidates
}

/// Resolves an Android URI to a local disk path ONLY when the file exists and matches `expected_size`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn try_resolve_android_disk_path(uri_str: &str, expected_size: Option<usize>) -> Option<PathBuf> {
    for candidate in candidate_android_paths_from_uri(uri_str) {
        if verify_candidate_file(&candidate, expected_size) {
            return Some(candidate);
        }
    }
    None
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn verify_candidate_file(path: &Path, expected_size: Option<usize>) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if let Some(exp) = expected_size
        && meta.len() as usize != exp
    {
        return false;
    }
    true
}

/// Extracts an incoming Android `ACTION_VIEW` / `ACTION_EDIT` / `ACTION_SEND` subtitle intent
/// directly via Rust JNI while the Activity's temporary URI read permission is active.
#[cfg(target_os = "android")]
pub fn extract_incoming_subtitle_intent(
    app: &slint::android::AndroidApp,
) -> Option<IncomingExternalSubtitle> {
    use jni::objects::{JObject, JValue};
    use jni::{jni_sig, jni_str};

    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if vm_ptr.is_null() || act_ptr.is_null() {
        return None;
    }
    // SAFETY: `android-activity` guarantees these pointers remain valid for this Activity's lifetime.
    let vm = jni::JavaVM::singleton().unwrap_or_else(|_| unsafe { jni::JavaVM::from_raw(vm_ptr) });

    vm.attach_current_thread(|env| -> jni::errors::Result<Option<IncomingExternalSubtitle>> {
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
            return Ok(None);
        };
        if intent.as_raw().is_null() {
            return Ok(None);
        }

        let action_str = call_string_method(env, &intent, jni_str!("getAction")).unwrap_or_default();
        let is_view_or_edit = action_str == "android.intent.action.VIEW"
            || action_str == "android.intent.action.EDIT";
        let is_send = action_str == "android.intent.action.SEND";
        if !is_view_or_edit && !is_send {
            return Ok(None);
        }

        // Locate URI from getData(), EXTRA_STREAM (for ACTION_SEND), or ClipData item 0
        let uri_opt: Option<JObject> = if is_view_or_edit {
            extract_intent_data_uri(env, &intent).or_else(|| extract_clipdata_first_uri(env, &intent))
        } else {
            extract_extra_stream_uri(env, &intent)
                .or_else(|| extract_clipdata_first_uri(env, &intent))
                .or_else(|| extract_intent_data_uri(env, &intent))
        };

        let result = if let Some(uri) = uri_opt {
            read_subtitle_from_android_uri(env, &activity, &uri)
        } else if is_send {
            read_subtitle_from_extra_text(env, &intent)
        } else {
            None
        };

        // Mark intent consumed so rotation / lifecycle resume never re-imports over user edits
        if result.is_some() {
            if let Ok(main_action) = env.new_string("android.intent.action.MAIN") {
                let _ = env.call_method(
                    &intent,
                    jni_str!("setAction"),
                    jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                    &[JValue::Object(main_action.as_ref())],
                );
            }
            let null_uri = JObject::null();
            let _ = env.call_method(
                &intent,
                jni_str!("setData"),
                jni_sig!("(Landroid/net/Uri;)Landroid/content/Intent;"),
                &[JValue::Object(&null_uri)],
            );
        }

        if env.exception_check() {
            env.exception_clear();
        }
        Ok(result)
    })
    .ok()
    .flatten()
}

/// Returns the Android `Activity.getTaskId()` for this `NativeActivity` (or `-1` on error).
#[cfg(target_os = "android")]
pub fn get_activity_task_id(app: &slint::android::AndroidApp) -> i32 {
    use jni::objects::JObject;
    use jni::{jni_sig, jni_str};

    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if vm_ptr.is_null() || act_ptr.is_null() {
        return -1;
    }
    let vm = jni::JavaVM::singleton().unwrap_or_else(|_| unsafe { jni::JavaVM::from_raw(vm_ptr) });
    vm.attach_current_thread(|env| -> jni::errors::Result<i32> {
        let activity = unsafe { JObject::from_raw(env, act_ptr) };
        let tid = env
            .call_method(&activity, jni_str!("getTaskId"), jni_sig!("()I"), &[])
            .and_then(|v| v.i())
            .unwrap_or(-1);
        if env.exception_check() {
            env.exception_clear();
        }
        Ok(tid)
    })
    .unwrap_or(-1)
}

/// Brings the already-running main Subs Editor task to the foreground and finishes this transient
/// `NativeActivity` cleanly without animation flicker or duplicate Slint instances.
#[cfg(target_os = "android")]
pub fn focus_main_activity_and_finish(app: &slint::android::AndroidApp, main_task_id: i32) {
    use jni::objects::{JObject, JValue};
    use jni::{jni_sig, jni_str};

    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if vm_ptr.is_null() || act_ptr.is_null() {
        return;
    }
    let vm = jni::JavaVM::singleton().unwrap_or_else(|_| unsafe { jni::JavaVM::from_raw(vm_ptr) });
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let activity = unsafe { JObject::from_raw(env, act_ptr) };
        let my_task_id = env
            .call_method(&activity, jni_str!("getTaskId"), jni_sig!("()I"), &[])
            .and_then(|v| v.i())
            .unwrap_or(-1);

        // If this transient Activity started in another app's task (e.g. Files / Telegram),
        // move our existing live Subs Editor task to front using ActivityManager.AppTask (no permission needed).
        if main_task_id >= 0 && my_task_id != main_task_id {
            if let Ok(svc_name) = env.new_string("activity")
                && let Ok(am) = env
                    .call_method(
                        &activity,
                        jni_str!("getSystemService"),
                        jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                        &[JValue::Object(svc_name.as_ref())],
                    )
                    .and_then(|v| v.l())
                && !am.as_raw().is_null()
                && let Ok(tasks_list) = env
                    .call_method(
                        &am,
                        jni_str!("getAppTasks"),
                        jni_sig!("()Ljava/util/List;"),
                        &[],
                    )
                    .and_then(|v| v.l())
                && !tasks_list.as_raw().is_null()
            {
                let count = env
                    .call_method(&tasks_list, jni_str!("size"), jni_sig!("()I"), &[])
                    .and_then(|v| v.i())
                    .unwrap_or(0);
                let mut moved = false;
                let mut fallback_idx: Option<i32> = None;
                for idx in 0..count {
                    let Ok(app_task) = env
                        .call_method(
                            &tasks_list,
                            jni_str!("get"),
                            jni_sig!("(I)Ljava/lang/Object;"),
                            &[JValue::Int(idx)],
                        )
                        .and_then(|v| v.l())
                    else {
                        env.exception_clear();
                        continue;
                    };
                    if app_task.as_raw().is_null() {
                        continue;
                    }
                    let tid = env
                        .call_method(
                            &app_task,
                            jni_str!("getTaskInfo"),
                            jni_sig!("()Landroid/app/ActivityManager$RecentTaskInfo;"),
                            &[],
                        )
                        .and_then(|v| v.l())
                        .ok()
                        .filter(|info| !info.as_raw().is_null())
                        .and_then(|info| {
                            env.get_field(&info, jni_str!("taskId"), jni_sig!("I"))
                                .and_then(|v| v.i())
                                .or_else(|_| {
                                    env.exception_clear();
                                    env.get_field(&info, jni_str!("id"), jni_sig!("I"))
                                        .and_then(|v| v.i())
                                })
                                .ok()
                        })
                        .unwrap_or(-1);
                    if env.exception_check() {
                        env.exception_clear();
                    }
                    if tid == main_task_id {
                        let _ = env.call_method(
                            &app_task,
                            jni_str!("moveToFront"),
                            jni_sig!("()V"),
                            &[],
                        );
                        moved = true;
                        break;
                    } else if tid >= 0 && tid != my_task_id && fallback_idx.is_none() {
                        fallback_idx = Some(idx);
                    }
                }
                if !moved
                    && let Some(idx) = fallback_idx
                    && let Ok(app_task) = env
                        .call_method(
                            &tasks_list,
                            jni_str!("get"),
                            jni_sig!("(I)Ljava/lang/Object;"),
                            &[JValue::Int(idx)],
                        )
                        .and_then(|v| v.l())
                    && !app_task.as_raw().is_null()
                {
                    let _ = env.call_method(
                        &app_task,
                        jni_str!("moveToFront"),
                        jni_sig!("()V"),
                        &[],
                    );
                }
            }
            if env.exception_check() {
                env.exception_clear();
            }
        }

        // Finish this transient activity cleanly without transition flash
        let _ = env.call_method(&activity, jni_str!("finish"), jni_sig!("()V"), &[]);
        let _ = env.call_method(
            &activity,
            jni_str!("overridePendingTransition"),
            jni_sig!("(II)V"),
            &[JValue::Int(0), JValue::Int(0)],
        );
        if env.exception_check() {
            env.exception_clear();
        }
        Ok(())
    });
}

#[cfg(target_os = "android")]
fn call_string_method(
    env: &mut jni::Env<'_>,
    obj: &jni::objects::JObject<'_>,
    method: &jni::strings::JNIStr,
) -> Option<String> {
    use jni::objects::JString;
    use jni::jni_sig;

    let res = env
        .call_method(obj, method, jni_sig!("()Ljava/lang/String;"), &[])
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null())
        .and_then(|o| env.cast_local::<JString>(o).ok())
        .and_then(|js| js.try_to_string(env).ok());
    if env.exception_check() {
        env.exception_clear();
    }
    res
}

#[cfg(target_os = "android")]
fn extract_intent_data_uri<'local>(
    env: &mut jni::Env<'local>,
    intent: &jni::objects::JObject<'_>,
) -> Option<jni::objects::JObject<'local>> {
    use jni::{jni_sig, jni_str};

    let uri = env
        .call_method(intent, jni_str!("getData"), jni_sig!("()Landroid/net/Uri;"), &[])
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null());
    if env.exception_check() {
        env.exception_clear();
    }
    uri
}

#[cfg(target_os = "android")]
fn extract_extra_stream_uri<'local>(
    env: &mut jni::Env<'local>,
    intent: &jni::objects::JObject<'_>,
) -> Option<jni::objects::JObject<'local>> {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    let key = env.new_string("android.intent.extra.STREAM").ok()?;
    let uri = env
        .call_method(
            intent,
            jni_str!("getParcelableExtra"),
            jni_sig!("(Ljava/lang/String;)Landroid/os/Parcelable;"),
            &[JValue::Object(key.as_ref())],
        )
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null());
    if env.exception_check() {
        env.exception_clear();
    }
    uri
}

#[cfg(target_os = "android")]
fn extract_clipdata_first_uri<'local>(
    env: &mut jni::Env<'local>,
    intent: &jni::objects::JObject<'_>,
) -> Option<jni::objects::JObject<'local>> {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    let clip = env
        .call_method(
            intent,
            jni_str!("getClipData"),
            jni_sig!("()Landroid/content/ClipData;"),
            &[],
        )
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null())?;
    let count = env
        .call_method(&clip, jni_str!("getItemCount"), jni_sig!("()I"), &[])
        .and_then(|v| v.i())
        .unwrap_or(0);
    if count <= 0 {
        return None;
    }
    let item = env
        .call_method(
            &clip,
            jni_str!("getItemAt"),
            jni_sig!("(I)Landroid/content/ClipData$Item;"),
            &[JValue::Int(0)],
        )
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null())?;
    let uri = env
        .call_method(&item, jni_str!("getUri"), jni_sig!("()Landroid/net/Uri;"), &[])
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null());
    if env.exception_check() {
        env.exception_clear();
    }
    uri
}

#[cfg(target_os = "android")]
fn read_subtitle_from_extra_text(
    env: &mut jni::Env<'_>,
    intent: &jni::objects::JObject<'_>,
) -> Option<IncomingExternalSubtitle> {
    use jni::objects::{JString, JValue};
    use jni::{jni_sig, jni_str};

    let key = env.new_string("android.intent.extra.TEXT").ok()?;
    let text = env
        .call_method(
            intent,
            jni_str!("getStringExtra"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
            &[JValue::Object(key.as_ref())],
        )
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null())
        .and_then(|o| env.cast_local::<JString>(o).ok())
        .and_then(|js| js.try_to_string(env).ok())?;
    if env.exception_check() {
        env.exception_clear();
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_EXTERNAL_SUB_BYTES {
        return None;
    }
    let reg = subcore::formats::FormatRegistry::with_builtins();
    let (fmt, score) = reg.detect(trimmed)?;
    if score < 45 {
        return None;
    }
    let ext = fmt.extensions().first().copied().unwrap_or("srt");
    Some(IncomingExternalSubtitle {
        display_name: format!("shared.{ext}"),
        bytes: trimmed.as_bytes().to_vec(),
        disk_path: None,
    })
}

#[cfg(target_os = "android")]
fn read_subtitle_from_android_uri(
    env: &mut jni::Env<'_>,
    activity: &jni::objects::JObject<'_>,
    uri: &jni::objects::JObject<'_>,
) -> Option<IncomingExternalSubtitle> {
    use jni::objects::{JObject, JString, JValue};
    use jni::{jni_sig, jni_str};

    let uri_str = call_string_method(env, uri, jni_str!("toString")).unwrap_or_default();
    let scheme = call_string_method(env, uri, jni_str!("getScheme"))
        .unwrap_or_default()
        .to_ascii_lowercase();

    // Direct `file://` URI
    if scheme == "file" {
        let raw_path = call_string_method(env, uri, jni_str!("getPath"))?;
        let path = PathBuf::from(&raw_path);
        let meta = fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() as usize > MAX_EXTERNAL_SUB_BYTES {
            return None;
        }
        let bytes = fs::read(&path).ok()?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("subtitle.srt");
        return Some(IncomingExternalSubtitle {
            display_name: sanitize_display_name(name, "srt"),
            bytes,
            disk_path: Some(path),
        });
    }

    // Standard Android `content://` URI — read via ContentResolver while URI grant is live
    let resolver = env
        .call_method(
            activity,
            jni_str!("getContentResolver"),
            jni_sig!("()Landroid/content/ContentResolver;"),
            &[],
        )
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null())?;

    // 1. Query OpenableColumns.DISPLAY_NAME (`_display_name`)
    let mut queried_name: Option<String> = None;
    let null_obj = JObject::null();
    if let Ok(cursor) = env
        .call_method(
            &resolver,
            jni_str!("query"),
            jni_sig!(
                "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;"
            ),
            &[
                JValue::Object(uri),
                JValue::Object(&null_obj),
                JValue::Object(&null_obj),
                JValue::Object(&null_obj),
                JValue::Object(&null_obj),
            ],
        )
        .and_then(|v| v.l())
        && !cursor.as_raw().is_null()
    {
        let moved = env
            .call_method(&cursor, jni_str!("moveToFirst"), jni_sig!("()Z"), &[])
            .and_then(|v| v.z())
            .unwrap_or(false);
        if moved
            && let Ok(col_key) = env.new_string("_display_name")
            && let Ok(col_idx) = env
                .call_method(
                    &cursor,
                    jni_str!("getColumnIndex"),
                    jni_sig!("(Ljava/lang/String;)I"),
                    &[JValue::Object(col_key.as_ref())],
                )
                .and_then(|v| v.i())
            && col_idx >= 0
            && let Ok(name_obj) = env
                .call_method(
                    &cursor,
                    jni_str!("getString"),
                    jni_sig!("(I)Ljava/lang/String;"),
                    &[JValue::Int(col_idx)],
                )
                .and_then(|v| v.l())
            && !name_obj.as_raw().is_null()
            && let Ok(js) = env.cast_local::<JString>(name_obj)
            && let Ok(s) = js.try_to_string(env)
            && !s.trim().is_empty()
        {
            queried_name = Some(s);
        }
        let _ = env.call_method(&cursor, jni_str!("close"), jni_sig!("()V"), &[]);
    }
    if env.exception_check() {
        env.exception_clear();
    }

    // 2. Open ContentResolver InputStream and read up to MAX_EXTERNAL_SUB_BYTES
    let stream = env
        .call_method(
            &resolver,
            jni_str!("openInputStream"),
            jni_sig!("(Landroid/net/Uri;)Ljava/io/InputStream;"),
            &[JValue::Object(uri)],
        )
        .and_then(|v| v.l())
        .ok()
        .filter(|o| !o.as_raw().is_null());
    if env.exception_check() {
        env.exception_clear();
    }
    let stream = stream?;

    const CHUNK_LEN: usize = 64 * 1024;
    let Ok(jbuf) = env.new_byte_array(CHUNK_LEN) else {
        let _ = env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[]);
        return None;
    };
    let mut raw_i8 = vec![0i8; CHUNK_LEN];
    let mut bytes = Vec::with_capacity(64 * 1024);

    loop {
        let read_res = env
            .call_method(
                &stream,
                jni_str!("read"),
                jni_sig!("([B)I"),
                &[JValue::Object(jbuf.as_ref())],
            )
            .and_then(|v| v.i());
        match read_res {
            Ok(n) if n > 0 => {
                let n_usize = (n as usize).min(CHUNK_LEN);
                if bytes.len().saturating_add(n_usize) > MAX_EXTERNAL_SUB_BYTES {
                    let _ = env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[]);
                    return None;
                }
                if env
                    .get_byte_array_region(&jbuf, 0, &mut raw_i8[..n_usize])
                    .is_err()
                {
                    env.exception_clear();
                    let _ = env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[]);
                    return None;
                }
                bytes.extend(raw_i8[..n_usize].iter().map(|&b| b as u8));
            }
            Ok(_) => break,
            Err(_) => {
                env.exception_clear();
                let _ = env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[]);
                return None;
            }
        }
    }
    let _ = env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[]);
    if env.exception_check() {
        env.exception_clear();
    }

    let fallback_seg = call_string_method(env, uri, jni_str!("getLastPathSegment"))
        .unwrap_or_else(|| "subtitle.srt".to_string());
    let raw_name = queried_name.unwrap_or(fallback_seg);
    let display_name = sanitize_display_name(&raw_name, "srt");
    let disk_path = try_resolve_android_disk_path(&uri_str, Some(bytes.len()));

    Some(IncomingExternalSubtitle {
        display_name,
        bytes,
        disk_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_percent_encoded_utf8_and_spaces() {
        let decoded = percent_decode_uri_component("primary%3ADownload%2FMy%20Movie%20%D9%81%DB%8C%D9%84%D9%85.srt");
        assert_eq!(decoded, "primary:Download/My Movie فیلم.srt");
    }

    #[test]
    fn extracts_external_storage_and_file_candidates() {
        let c1 = candidate_android_paths_from_uri(
            "content://com.android.externalstorage.documents/document/primary%3ADownload%2FWhat.a.Boss.S01E03.srt",
        );
        assert!(c1.contains(&PathBuf::from("/sdcard/Download/What.a.Boss.S01E03.srt")));
        assert!(c1.contains(&PathBuf::from("/storage/emulated/0/Download/What.a.Boss.S01E03.srt")));

        let c2 = candidate_android_paths_from_uri("file:///sdcard/Download/Silo%20E01.ass");
        assert_eq!(c2, vec![PathBuf::from("/sdcard/Download/Silo E01.ass")]);

        let c3 = candidate_android_paths_from_uri(
            "content://com.sec.android.app.myfiles.FileProvider/external_files/Download/Sub.vtt",
        );
        assert!(c3.contains(&PathBuf::from("/sdcard/Download/Sub.vtt")));
    }

    #[test]
    fn rejects_path_traversal_in_content_uri() {
        let c = candidate_android_paths_from_uri(
            "content://com.android.externalstorage.documents/document/primary%3A..%2F..%2Fetc%2Fpasswd",
        );
        assert!(c.is_empty());
    }

    #[test]
    fn sanitizes_display_names_cleanly() {
        assert_eq!(
            sanitize_display_name("primary%3ADownload%2FEpisode.01.ass", "srt"),
            "Episode.01.ass"
        );
        assert_eq!(sanitize_display_name("  /.. ", "srt"), "subtitle.srt");
    }
}
