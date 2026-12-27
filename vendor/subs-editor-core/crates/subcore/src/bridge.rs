//! Unified **JSON-RPC 2.0 UI Bridge** & multi-document [`SessionHost`].
//!
//! Designed so **any** frontend can integrate `subcore` over the exact same typed contract
//! with **zero external dependencies**:
//! - **Desktop sidecar / subprocess IPC** (Tauri, Electron, VS Code, Neovim, Qt, Avalonia, Python):
//!   via `subtool serve` (newline-delimited JSON-RPC 2.0 on `stdin`/`stdout`).
//! - **Native FFI** (C/C++, C#, Swift, Go, Dart/Flutter, Python `ctypes`):
//!   via `crates/subffi` (`subcore_session_rpc` / `subcore_rpc_stateless`).
//! - **Browser / WebAssembly**:
//!   wrap `SessionHost::handle_json` or [`handle_stateless_json`] in a 5-line WASM export.
//!
//! All timestamps crossing the wire use exact integer microseconds (`start_us`, `end_us`)
//! so UIs never lose precision to floating-point rounding.

use crate::containers::{extract_subtitle_track, list_subtitle_tracks};
use crate::encoding::Encoding;
use crate::fix::{FixOptions, FixRule, apply_fixes};
use crate::formats::{FormatRegistry, ParseOptions, SaveOptions};
use crate::history::HistoryStack;
use crate::model::{Cue, Subtitle};
use crate::ops::{merge_cues, split_cue};
use crate::qc::{QcProfile, QcSeverity, check_qc};
use crate::rtl::BidiMode;
use crate::search::{SearchOptions, find_all, replace_all};
use crate::sync::{LinearSync, change_frame_rate, shift_all};
use crate::time::{FrameRate, Timestamp};
use std::collections::BTreeMap;
use std::path::Path;

/// Engine version reported by `engine.info`.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// JSON-RPC 2.0 error codes.
const ERR_PARSE: i64 = -32700;
const ERR_INVALID_REQUEST: i64 = -32600;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_ENGINE: i64 = -32000;

/// One open subtitle document (e.g. a UI editor tab) with its own undo/redo history.
#[derive(Debug, Clone)]
pub struct OpenDocument {
    /// Stable document identifier assigned by [`SessionHost`].
    pub id: u64,
    /// In-memory subtitle document.
    pub subtitle: Subtitle,
    /// Bounded undo/redo stack for interactive edits.
    pub history: HistoryStack,
    /// Optional disk path associated with this document.
    pub source_path: Option<String>,
    /// Detected or last-saved format ID.
    pub format_id: Option<String>,
    /// Whether unsaved changes exist.
    pub dirty: bool,
}

/// Stateful multi-document session host speaking **JSON-RPC 2.0**.
pub struct SessionHost {
    registry: FormatRegistry,
    documents: BTreeMap<u64, OpenDocument>,
    next_id: u64,
}

impl Default for SessionHost {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionHost {
    /// Creates a new empty session host preloaded with all built-in subtitle codecs.
    pub fn new() -> Self {
        Self {
            registry: FormatRegistry::with_builtins(),
            documents: BTreeMap::new(),
            next_id: 1,
        }
    }

    /// Number of currently open documents.
    pub fn open_count(&self) -> usize {
        self.documents.len()
    }

    /// Handles a single JSON-RPC 2.0 request string and returns a compact single-line
    /// JSON-RPC 2.0 response string (never panics on malformed input).
    pub fn handle_json(&mut self, raw_request: &str) -> String {
        let req = match Json::parse(raw_request) {
            Ok(v) => v,
            Err(e) => return rpc_err(Json::Null, ERR_PARSE, &format!("invalid JSON: {e}")),
        };
        let Some(obj) = req.as_obj() else {
            return rpc_err(Json::Null, ERR_INVALID_REQUEST, "request must be an object");
        };
        let id = obj_get(obj, "id").cloned().unwrap_or(Json::Null);
        let Some(method) = obj_get(obj, "method").and_then(Json::as_str) else {
            return rpc_err(id, ERR_INVALID_REQUEST, "missing string 'method'");
        };
        let params = obj_get(obj, "params").cloned().unwrap_or(Json::Obj(Vec::new()));
        let p = params.as_obj().unwrap_or(&[]);

        match self.dispatch(method, p) {
            Ok(result) => rpc_ok(id, result),
            Err((code, msg)) => rpc_err(id, code, &msg),
        }
    }

    fn alloc_doc(
        &mut self,
        subtitle: Subtitle,
        source_path: Option<String>,
        format_id: Option<String>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.documents.insert(
            id,
            OpenDocument {
                id,
                subtitle,
                history: HistoryStack::new(200),
                source_path,
                format_id,
                dirty: false,
            },
        );
        id
    }

    fn dispatch(&mut self, method: &str, p: &[(String, Json)]) -> RpcResult<Json> {
        match method {
            "engine.info" => Ok(self.cmd_engine_info()),
            "formats.list" => Ok(self.cmd_formats_list()),
            "fix.rules" => Ok(cmd_fix_rules()),
            "qc.profiles" => Ok(cmd_qc_profiles()),
            "doc.open_text" => self.cmd_open_text(p),
            "doc.open_file" => self.cmd_open_file(p),
            "doc.close" => self.cmd_close(p),
            "doc.list" => Ok(self.cmd_list()),
            "doc.get" => self.cmd_get(p),
            "doc.save_text" => self.cmd_save_text(p),
            "doc.save_file" => self.cmd_save_file(p),
            "cue.update" => self.cmd_cue_update(p),
            "cue.insert" => self.cmd_cue_insert(p),
            "cue.delete" => self.cmd_cue_delete(p),
            "cue.split" => self.cmd_cue_split(p),
            "cue.merge" => self.cmd_cue_merge(p),
            "doc.undo" => self.cmd_undo(p),
            "doc.redo" => self.cmd_redo(p),
            "fix.preview" => self.cmd_fix(p, true),
            "fix.apply" => self.cmd_fix(p, false),
            "qc.check" => self.cmd_qc_check(p),
            "sync.shift" => self.cmd_sync_shift(p),
            "sync.change_fps" => self.cmd_sync_change_fps(p),
            "sync.linear" => self.cmd_sync_linear(p),
            "search.find" => self.cmd_search_find(p),
            "search.replace" => self.cmd_search_replace(p),
            "container.tracks" => cmd_container_tracks(p),
            "container.extract" => self.cmd_container_extract(p),
            other => Err((ERR_METHOD_NOT_FOUND, format!("unknown method: {other}"))),
        }
    }

    fn cmd_engine_info(&self) -> Json {
        jobj(vec![
            ("name", Json::str("subcore")),
            ("version", Json::str(ENGINE_VERSION)),
            ("protocol", Json::str("jsonrpc-2.0")),
            ("format_count", Json::int(self.registry.all().len() as i64)),
            ("fix_rule_count", Json::int(FixRule::all_rules().len() as i64)),
            (
                "capabilities",
                Json::Arr(vec![
                    Json::str("multi_doc"),
                    Json::str("undo_redo"),
                    Json::str("fix_dry_run"),
                    Json::str("qc_profiles"),
                    Json::str("linear_sync"),
                    Json::str("rtl_persian"),
                    Json::str("cjk_encodings"),
                    Json::str("container_demux"),
                    Json::str("cea708"),
                ]),
            ),
        ])
    }

    fn cmd_formats_list(&self) -> Json {
        let items: Vec<Json> = self
            .registry
            .all()
            .iter()
            .map(|f| {
                jobj(vec![
                    ("id", Json::str(f.id())),
                    ("name", Json::str(f.name())),
                    (
                        "extensions",
                        Json::Arr(f.extensions().iter().map(|e| Json::str(e)).collect()),
                    ),
                    ("is_binary", Json::Bool(f.is_binary())),
                    ("is_frame_based", Json::Bool(f.is_frame_based())),
                ])
            })
            .collect();
        Json::Arr(items)
    }

    fn cmd_open_text(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let text = req_str(p, "text")?;
        let opts = ParseOptions {
            encoding: opt_str(p, "encoding")
                .map(|s| Encoding::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
                .transpose()?,
            format: opt_str(p, "format").map(str::to_string),
            frame_rate: opt_str(p, "fps")
                .map(|s| FrameRate::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
                .transpose()?,
        };
        let rep = self
            .registry
            .parse_bytes(text.as_bytes(), &opts)
            .map_err(|e| (ERR_ENGINE, e.to_string()))?;
        let cue_count = rep.subtitle.cues.len();
        let format_id = rep.format_id;
        let confidence = rep.confidence;
        let encoding = rep.encoding.name();
        let warnings: Vec<Json> = rep
            .warnings
            .iter()
            .map(|w| {
                jobj(vec![
                    ("code", Json::str(w.code)),
                    ("message", Json::str(&w.message)),
                ])
            })
            .collect();
        let doc_id = self.alloc_doc(rep.subtitle, None, Some(format_id.to_string()));
        Ok(jobj(vec![
            ("doc_id", Json::int(doc_id as i64)),
            ("format_id", Json::str(format_id)),
            ("confidence", Json::int(confidence as i64)),
            ("encoding", Json::str(encoding)),
            ("cue_count", Json::int(cue_count as i64)),
            ("warnings", Json::Arr(warnings)),
        ]))
    }

    fn cmd_open_file(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let path_s = req_str(p, "path")?;
        let opts = ParseOptions {
            encoding: opt_str(p, "encoding")
                .map(|s| Encoding::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
                .transpose()?,
            format: opt_str(p, "format").map(str::to_string),
            frame_rate: opt_str(p, "fps")
                .map(|s| FrameRate::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
                .transpose()?,
        };
        let rep = self
            .registry
            .parse_file(Path::new(path_s), &opts)
            .map_err(|e| (ERR_ENGINE, e.to_string()))?;
        let cue_count = rep.subtitle.cues.len();
        let format_id = rep.format_id;
        let confidence = rep.confidence;
        let encoding = rep.encoding.name();
        let doc_id = self.alloc_doc(
            rep.subtitle,
            Some(path_s.to_string()),
            Some(format_id.to_string()),
        );
        Ok(jobj(vec![
            ("doc_id", Json::int(doc_id as i64)),
            ("path", Json::str(path_s)),
            ("format_id", Json::str(format_id)),
            ("confidence", Json::int(confidence as i64)),
            ("encoding", Json::str(encoding)),
            ("cue_count", Json::int(cue_count as i64)),
        ]))
    }

    fn cmd_close(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let removed = self.documents.remove(&doc_id).is_some();
        Ok(jobj(vec![("closed", Json::Bool(removed))]))
    }

    fn cmd_list(&self) -> Json {
        let items = self
            .documents
            .values()
            .map(|d| {
                jobj(vec![
                    ("doc_id", Json::int(d.id as i64)),
                    ("cue_count", Json::int(d.subtitle.cues.len() as i64)),
                    ("dirty", Json::Bool(d.dirty)),
                    ("can_undo", Json::Bool(d.history.can_undo())),
                    ("can_redo", Json::Bool(d.history.can_redo())),
                    ("format_id", opt_jstr(d.format_id.as_deref())),
                    ("source_path", opt_jstr(d.source_path.as_deref())),
                ])
            })
            .collect();
        Json::Arr(items)
    }

    fn cmd_get(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let total = doc.subtitle.cues.len();
        let offset = opt_u64(p, "offset").unwrap_or(0) as usize;
        let limit = opt_u64(p, "limit").map(|v| v as usize).unwrap_or(total);
        let cues: Vec<Json> = doc
            .subtitle
            .cues
            .iter()
            .skip(offset)
            .take(limit)
            .map(cue_to_json)
            .collect();
        let meta: Vec<(String, Json)> = doc
            .subtitle
            .metadata
            .iter()
            .map(|(k, v)| (k.clone(), Json::str(v)))
            .collect();
        Ok(jobj(vec![
            ("doc_id", Json::int(doc.id as i64)),
            ("total_cues", Json::int(total as i64)),
            ("offset", Json::int(offset as i64)),
            ("dirty", Json::Bool(doc.dirty)),
            ("can_undo", Json::Bool(doc.history.can_undo())),
            ("can_redo", Json::Bool(doc.history.can_redo())),
            ("metadata", Json::Obj(meta)),
            ("cues", Json::Arr(cues)),
        ]))
    }

    fn cmd_save_text(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let fmt_id = opt_str(p, "format")
            .or(doc.format_id.as_deref())
            .unwrap_or("srt");
        let opts = SaveOptions {
            encoding: Encoding::Utf8,
            line_ending: if opt_bool(p, "crlf").unwrap_or(false) {
                "\r\n"
            } else {
                "\n"
            },
            frame_rate: opt_str(p, "fps")
                .map(|s| FrameRate::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
                .transpose()?,
        };
        let bytes = self
            .registry
            .save_bytes(&doc.subtitle, fmt_id, &opts)
            .map_err(|e| (ERR_ENGINE, e.to_string()))?;
        let text = String::from_utf8(bytes)
            .map_err(|_| (ERR_ENGINE, "binary format cannot be returned as UTF-8 text; use doc.save_file".into()))?;
        Ok(jobj(vec![
            ("format_id", Json::str(fmt_id)),
            ("text", Json::str(&text)),
        ]))
    }

    fn cmd_save_file(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let path_s = req_str(p, "path")?;
        let fmt_id = opt_str(p, "format");
        let opts = SaveOptions {
            encoding: opt_str(p, "encoding")
                .map(|s| Encoding::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
                .transpose()?
                .unwrap_or(Encoding::Utf8),
            line_ending: if opt_bool(p, "crlf").unwrap_or(false) {
                "\r\n"
            } else {
                "\n"
            },
            frame_rate: opt_str(p, "fps")
                .map(|s| FrameRate::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
                .transpose()?,
        };
        let doc = self
            .documents
            .get_mut(&doc_id)
            .ok_or_else(|| (ERR_ENGINE, format!("document {doc_id} not found")))?;
        self.registry
            .save_file(&doc.subtitle, Path::new(path_s), fmt_id, &opts)
            .map_err(|e| (ERR_ENGINE, e.to_string()))?;
        doc.dirty = false;
        doc.source_path = Some(path_s.to_string());
        Ok(jobj(vec![
            ("saved", Json::Bool(true)),
            ("path", Json::str(path_s)),
        ]))
    }

    fn cmd_cue_update(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let index = req_u64(p, "index")? as usize;
        if index >= doc.subtitle.cues.len() {
            return Err((ERR_INVALID_PARAMS, format!("cue index out of range: {index}")));
        }
        let start_us = opt_i64(p, "start_us");
        let end_us = opt_i64(p, "end_us");
        let text = opt_str(p, "text").map(str::to_string);
        let actor = opt_str(p, "actor").map(str::to_string);
        let style = opt_str(p, "style").map(str::to_string);

        doc.history.execute("cue.update", &mut doc.subtitle, |s| {
            let c = &mut s.cues[index];
            if let Some(su) = start_us {
                c.start = Timestamp::from_micros(su);
            }
            if let Some(eu) = end_us {
                c.end = Timestamp::from_micros(eu);
            }
            if let Some(t) = text {
                c.text = t;
            }
            if let Some(a) = actor {
                c.actor = if a.is_empty() { None } else { Some(a) };
            }
            if let Some(st) = style {
                c.style = if st.is_empty() { None } else { Some(st) };
            }
        });
        doc.dirty = true;
        Ok(jobj(vec![
            ("cue", cue_to_json(&doc.subtitle.cues[index])),
            ("can_undo", Json::Bool(doc.history.can_undo())),
        ]))
    }

    fn cmd_cue_insert(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let start_us = req_i64(p, "start_us")?;
        let end_us = req_i64(p, "end_us")?;
        let text = req_str(p, "text")?.to_string();
        let at = opt_u64(p, "index")
            .map(|v| (v as usize).min(doc.subtitle.cues.len()))
            .unwrap_or(doc.subtitle.cues.len());

        doc.history.execute("cue.insert", &mut doc.subtitle, |s| {
            let mut cue = Cue::new(
                at + 1,
                Timestamp::from_micros(start_us),
                Timestamp::from_micros(end_us),
                text,
            );
            cue.id = s.alloc_id();
            s.cues.insert(at, cue);
            s.renumber();
        });
        doc.dirty = true;
        Ok(jobj(vec![
            ("index", Json::int(at as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_cue_delete(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let index = req_u64(p, "index")? as usize;
        if index >= doc.subtitle.cues.len() {
            return Err((ERR_INVALID_PARAMS, format!("cue index out of range: {index}")));
        }
        doc.history.execute("cue.delete", &mut doc.subtitle, |s| {
            s.cues.remove(index);
            s.renumber();
        });
        doc.dirty = true;
        Ok(jobj(vec![
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_cue_split(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let index = req_u64(p, "index")? as usize;
        let res = doc
            .history
            .execute("cue.split", &mut doc.subtitle, |s| split_cue(s, index));
        res.map_err(|e| (ERR_ENGINE, e.to_string()))?;
        doc.dirty = true;
        Ok(jobj(vec![
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_cue_merge(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let index = req_u64(p, "index")? as usize;
        let as_dialogue = opt_bool(p, "as_dialogue").unwrap_or(false);
        let res = doc.history.execute("cue.merge", &mut doc.subtitle, |s| {
            merge_cues(s, index, as_dialogue)
        });
        res.map_err(|e| (ERR_ENGINE, e.to_string()))?;
        doc.dirty = true;
        Ok(jobj(vec![
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_undo(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let label = doc.history.undo(&mut doc.subtitle);
        Ok(jobj(vec![
            ("applied", Json::Bool(label.is_some())),
            ("label", opt_jstr(label.as_deref())),
            ("can_undo", Json::Bool(doc.history.can_undo())),
            ("can_redo", Json::Bool(doc.history.can_redo())),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_redo(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let label = doc.history.redo(&mut doc.subtitle);
        Ok(jobj(vec![
            ("applied", Json::Bool(label.is_some())),
            ("label", opt_jstr(label.as_deref())),
            ("can_undo", Json::Bool(doc.history.can_undo())),
            ("can_redo", Json::Bool(doc.history.can_redo())),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_fix(&mut self, p: &[(String, Json)], dry_run: bool) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let rules = match obj_get(p, "rules").and_then(Json::as_arr) {
            Some(arr) => {
                let mut out = Vec::new();
                for item in arr {
                    let s = item
                        .as_str()
                        .ok_or_else(|| (ERR_INVALID_PARAMS, "rules must be strings".into()))?;
                    if s.eq_ignore_ascii_case("all") {
                        out = FixRule::all_rules();
                        break;
                    }
                    let rule = FixRule::from_id(s)
                        .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown fix rule: {s}")))?;
                    out.push(rule);
                }
                out
            }
            None => FixRule::default_rules(),
        };
        let bidi_mode = match opt_str(p, "bidi").unwrap_or("strip") {
            "rle" => BidiMode::RlePdf,
            "isolate" => BidiMode::Isolate,
            "rlm" => BidiMode::PrefixRlm,
            _ => BidiMode::Strip,
        };
        let opts = FixOptions {
            rules,
            bidi_mode,
            persian_digits: opt_bool(p, "persian_digits").unwrap_or(false),
            dry_run,
            ..Default::default()
        };

        let report = if dry_run {
            apply_fixes(&mut doc.subtitle, &opts)
        } else {
            let rep = doc
                .history
                .execute("fix.apply", &mut doc.subtitle, |s| apply_fixes(s, &opts));
            if rep.total_changes() > 0 {
                doc.dirty = true;
            }
            rep
        };

        let changes: Vec<Json> = report
            .changes
            .iter()
            .map(|c| {
                jobj(vec![
                    ("cue_number", Json::int(c.cue_number as i64)),
                    ("rule", Json::str(c.rule.id())),
                    ("before", Json::str(&c.before)),
                    ("after", Json::str(&c.after)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("dry_run", Json::Bool(dry_run)),
            ("total_changes", Json::int(report.total_changes() as i64)),
            ("changes", Json::Arr(changes)),
        ]))
    }

    fn cmd_qc_check(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let profile_name = opt_str(p, "profile").unwrap_or("netflix-en");
        let profile = QcProfile::by_name(profile_name)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown QC profile: {profile_name}")))?;
        let rep = check_qc(&doc.subtitle, &profile);
        let issues: Vec<Json> = rep
            .issues
            .iter()
            .map(|iss| {
                let sev = match iss.severity {
                    QcSeverity::Info => "info",
                    QcSeverity::Warning => "warning",
                    QcSeverity::Error => "error",
                };
                jobj(vec![
                    ("cue_number", Json::int(iss.cue_number as i64)),
                    ("severity", Json::str(sev)),
                    ("code", Json::str(iss.code)),
                    ("message", Json::str(&iss.message)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("profile", Json::str(profile.name)),
            ("error_count", Json::int(rep.error_count as i64)),
            ("warning_count", Json::int(rep.warning_count as i64)),
            ("info_count", Json::int(rep.info_count as i64)),
            ("issues", Json::Arr(issues)),
        ]))
    }

    fn cmd_sync_shift(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let shift_ms = req_i64(p, "shift_ms")?;
        doc.history.execute("sync.shift", &mut doc.subtitle, |s| {
            shift_all(s, Timestamp::from_millis(shift_ms));
        });
        doc.dirty = true;
        Ok(jobj(vec![("shifted_ms", Json::int(shift_ms))]))
    }

    fn cmd_sync_change_fps(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let from = FrameRate::parse(req_str(p, "from")?)
            .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
        let to = FrameRate::parse(req_str(p, "to")?)
            .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
        let res = doc
            .history
            .execute("sync.change_fps", &mut doc.subtitle, |s| {
                change_frame_rate(s, from, to)
            });
        res.map_err(|e| (ERR_ENGINE, e.to_string()))?;
        doc.dirty = true;
        Ok(jobj(vec![("ok", Json::Bool(true))]))
    }

    fn cmd_sync_linear(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let pts_arr = obj_get(p, "points")
            .and_then(Json::as_arr)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing 'points' array".into()))?;
        let mut pairs = Vec::with_capacity(pts_arr.len());
        for pt in pts_arr {
            let o = pt
                .as_obj()
                .ok_or_else(|| (ERR_INVALID_PARAMS, "point must be an object".into()))?;
            let old_ms = req_i64(o, "old_ms")?;
            let new_ms = req_i64(o, "new_ms")?;
            pairs.push((Timestamp::from_millis(old_ms), Timestamp::from_millis(new_ms)));
        }
        let sync = LinearSync::fit_points(&pairs).map_err(|e| (ERR_ENGINE, e.to_string()))?;
        doc.history.execute("sync.linear", &mut doc.subtitle, |s| {
            sync.apply(s);
        });
        doc.dirty = true;
        Ok(jobj(vec![("points_used", Json::int(pairs.len() as i64))]))
    }

    fn cmd_search_find(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let query = req_str(p, "query")?;
        let opts = SearchOptions {
            case_sensitive: opt_bool(p, "case_sensitive").unwrap_or(false),
            whole_word: opt_bool(p, "whole_word").unwrap_or(false),
            ignore_tags: opt_bool(p, "ignore_tags").unwrap_or(true),
        };
        let matches: Vec<Json> = find_all(&doc.subtitle, query, &opts)
            .into_iter()
            .map(|m| {
                jobj(vec![
                    ("cue_index", Json::int(m.cue_index as i64)),
                    ("byte_start", Json::int(m.byte_start as i64)),
                    ("byte_end", Json::int(m.byte_end as i64)),
                    ("matched", Json::str(&m.matched)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("count", Json::int(matches.len() as i64)),
            ("matches", Json::Arr(matches)),
        ]))
    }

    fn cmd_search_replace(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let query = req_str(p, "query")?;
        let replacement = req_str(p, "replacement")?;
        let opts = SearchOptions {
            case_sensitive: opt_bool(p, "case_sensitive").unwrap_or(false),
            whole_word: opt_bool(p, "whole_word").unwrap_or(false),
            ignore_tags: opt_bool(p, "ignore_tags").unwrap_or(true),
        };
        let count = doc
            .history
            .execute("search.replace", &mut doc.subtitle, |s| {
                replace_all(s, query, replacement, &opts)
            });
        if count > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("replaced", Json::int(count as i64))]))
    }

    fn cmd_container_extract(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let path_s = req_str(p, "path")?;
        let track = req_u64(p, "track")?;
        let bytes = std::fs::read(path_s).map_err(|e| (ERR_ENGINE, e.to_string()))?;
        let sub = extract_subtitle_track(&bytes, track).map_err(|e| (ERR_ENGINE, e.to_string()))?;
        let cue_count = sub.cues.len();
        let doc_id = self.alloc_doc(sub, Some(path_s.to_string()), None);
        Ok(jobj(vec![
            ("doc_id", Json::int(doc_id as i64)),
            ("cue_count", Json::int(cue_count as i64)),
        ]))
    }

    fn get_doc(&self, id: u64) -> RpcResult<&OpenDocument> {
        self.documents
            .get(&id)
            .ok_or_else(|| (ERR_ENGINE, format!("document {id} not found")))
    }

    fn get_doc_mut(&mut self, id: u64) -> RpcResult<&mut OpenDocument> {
        self.documents
            .get_mut(&id)
            .ok_or_else(|| (ERR_ENGINE, format!("document {id} not found")))
    }
}

/// Stateless one-shot helper for WASM, serverless, or single-call integrations.
pub fn handle_stateless_json(raw_request: &str) -> String {
    SessionHost::new().handle_json(raw_request)
}

type RpcResult<T> = std::result::Result<T, (i64, String)>;

fn cmd_fix_rules() -> Json {
    Json::Arr(
        FixRule::all_rules()
            .into_iter()
            .map(|r| Json::str(r.id()))
            .collect(),
    )
}

fn cmd_qc_profiles() -> Json {
    Json::Arr(vec![
        Json::str("netflix-en"),
        Json::str("netflix-fa"),
        Json::str("bbc"),
        Json::str("ebu"),
    ])
}

fn cmd_container_tracks(p: &[(String, Json)]) -> RpcResult<Json> {
    let path_s = req_str(p, "path")?;
    let bytes = std::fs::read(path_s).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    let tracks = list_subtitle_tracks(&bytes).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    Ok(Json::Arr(
        tracks
            .into_iter()
            .map(|t| {
                jobj(vec![
                    ("track_number", Json::int(t.track_number as i64)),
                    ("codec_id", Json::str(&t.codec_id)),
                    ("language", opt_jstr(t.language.as_deref())),
                    ("name", opt_jstr(t.name.as_deref())),
                    ("is_text", Json::Bool(t.is_text)),
                ])
            })
            .collect(),
    ))
}

fn cue_to_json(c: &Cue) -> Json {
    jobj(vec![
        ("id", Json::int(c.id as i64)),
        ("number", Json::int(c.number as i64)),
        ("start_us", Json::int(c.start.as_micros())),
        ("end_us", Json::int(c.end.as_micros())),
        ("text", Json::str(&c.text)),
        ("actor", opt_jstr(c.actor.as_deref())),
        ("style", opt_jstr(c.style.as_deref())),
        ("settings", opt_jstr(c.settings.as_deref())),
    ])
}

fn rpc_ok(id: Json, result: Json) -> String {
    jobj(vec![
        ("jsonrpc", Json::str("2.0")),
        ("id", id),
        ("result", result),
    ])
    .to_compact_string()
}

fn rpc_err(id: Json, code: i64, message: &str) -> String {
    jobj(vec![
        ("jsonrpc", Json::str("2.0")),
        ("id", id),
        (
            "error",
            jobj(vec![
                ("code", Json::int(code)),
                ("message", Json::str(message)),
            ]),
        ),
    ])
    .to_compact_string()
}

// ── Minimal zero-dependency JSON value, parser, and serializer ──────────────────

#[derive(Debug, Clone)]
enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn str(s: &str) -> Self {
        Self::Str(s.to_string())
    }
    fn int(v: i64) -> Self {
        Self::Int(v)
    }
    fn as_str(&self) -> Option<&str> {
        if let Self::Str(s) = self { Some(s) } else { None }
    }
    fn as_bool(&self) -> Option<bool> {
        if let Self::Bool(b) = self { Some(*b) } else { None }
    }
    fn as_i64(&self) -> Option<i64> {
        if let Self::Int(i) = self { Some(*i) } else { None }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        if let Self::Arr(a) = self { Some(a) } else { None }
    }
    fn as_obj(&self) -> Option<&[(String, Json)]> {
        if let Self::Obj(o) = self { Some(o) } else { None }
    }

    fn to_compact_string(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }

    fn write_to(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(i) => out.push_str(&i.to_string()),
            Self::Str(s) => write_json_str(s, out),
            Self::Arr(arr) => {
                out.push('[');
                for (i, v) in arr.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.write_to(out);
                }
                out.push(']');
            }
            Self::Obj(obj) => {
                out.push('{');
                for (i, (k, v)) in obj.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_json_str(k, out);
                    out.push(':');
                    v.write_to(out);
                }
                out.push('}');
            }
        }
    }

    fn parse(src: &str) -> std::result::Result<Self, String> {
        let mut p = Parser {
            b: src.as_bytes(),
            i: 0,
        };
        p.ws();
        let v = p.val()?;
        p.ws();
        if p.i != p.b.len() {
            return Err("trailing characters after JSON value".into());
        }
        Ok(v)
    }
}

fn jobj(entries: Vec<(&str, Json)>) -> Json {
    Json::Obj(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn opt_jstr(s: Option<&str>) -> Json {
    match s {
        Some(v) => Json::str(v),
        None => Json::Null,
    }
}

fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn opt_str<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a str> {
    obj_get(obj, key).and_then(Json::as_str)
}

fn req_str<'a>(obj: &'a [(String, Json)], key: &str) -> RpcResult<&'a str> {
    opt_str(obj, key).ok_or_else(|| (ERR_INVALID_PARAMS, format!("missing string param '{key}'")))
}

fn opt_bool(obj: &[(String, Json)], key: &str) -> Option<bool> {
    obj_get(obj, key).and_then(Json::as_bool)
}

fn opt_i64(obj: &[(String, Json)], key: &str) -> Option<i64> {
    obj_get(obj, key).and_then(Json::as_i64)
}

fn req_i64(obj: &[(String, Json)], key: &str) -> RpcResult<i64> {
    opt_i64(obj, key).ok_or_else(|| (ERR_INVALID_PARAMS, format!("missing integer param '{key}'")))
}

fn opt_u64(obj: &[(String, Json)], key: &str) -> Option<u64> {
    opt_i64(obj, key).and_then(|v| u64::try_from(v).ok())
}

fn req_u64(obj: &[(String, Json)], key: &str) -> RpcResult<u64> {
    opt_u64(obj, key).ok_or_else(|| (ERR_INVALID_PARAMS, format!("missing unsigned int param '{key}'")))
}

fn write_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn val(&mut self) -> std::result::Result<Json, String> {
        self.ws();
        match self.b.get(self.i).copied() {
            Some(b'"') => self.string().map(Json::Str),
            Some(b'{') => self.obj(),
            Some(b'[') => self.arr(),
            Some(b't') if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f') if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Json::Bool(false))
            }
            Some(b'n') if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Json::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.num(),
            _ => Err(format!("unexpected token at byte {}", self.i)),
        }
    }

    fn obj(&mut self) -> std::result::Result<Json, String> {
        self.i += 1;
        let mut out = Vec::new();
        self.ws();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(Json::Obj(out));
        }
        loop {
            self.ws();
            let k = self.string()?;
            self.ws();
            if self.b.get(self.i) != Some(&b':') {
                return Err("expected ':'".into());
            }
            self.i += 1;
            let v = self.val()?;
            out.push((k, v));
            self.ws();
            match self.b.get(self.i).copied() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Json::Obj(out));
                }
                _ => return Err("expected ',' or '}'".into()),
            }
        }
    }

    fn arr(&mut self) -> std::result::Result<Json, String> {
        self.i += 1;
        let mut out = Vec::new();
        self.ws();
        if self.b.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(Json::Arr(out));
        }
        loop {
            out.push(self.val()?);
            self.ws();
            match self.b.get(self.i).copied() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(Json::Arr(out));
                }
                _ => return Err("expected ',' or ']'".into()),
            }
        }
    }

    fn num(&mut self) -> std::result::Result<Json, String> {
        let start = self.i;
        while self.i < self.b.len()
            && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|e| e.to_string())?;
        if let Ok(v) = s.parse::<i64>() {
            Ok(Json::Int(v))
        } else {
            let f = s.parse::<f64>().map_err(|e| e.to_string())?;
            Ok(Json::Int(f.round() as i64))
        }
    }

    fn string(&mut self) -> std::result::Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err("expected '\"'".into());
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c == b'"' {
                self.i += 1;
                return Ok(out);
            }
            if c == b'\\' {
                self.i += 1;
                let esc = *self.b.get(self.i).ok_or("unterminated escape")?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let cp = self.hex4()?;
                        if (0xD800..=0xDBFF).contains(&cp)
                            && self.b.get(self.i..self.i + 2) == Some(b"\\u")
                        {
                            self.i += 2;
                            let low = self.hex4()?;
                            if (0xDC00..=0xDFFF).contains(&low) {
                                let full = 0x10000
                                    + (((cp as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                if let Some(ch) = char::from_u32(full) {
                                    out.push(ch);
                                }
                            } else {
                                return Err("invalid low surrogate in \\u escape".into());
                            }
                        } else if let Some(ch) = char::from_u32(cp as u32) {
                            out.push(ch);
                        } else {
                            return Err("unpaired surrogate in \\u escape".into());
                        }
                    }
                    other => out.push(other as char),
                }
            } else {
                let s = std::str::from_utf8(&self.b[self.i..]).map_err(|e| e.to_string())?;
                let ch = s.chars().next().ok_or("unexpected eof")?;
                out.push(ch);
                self.i += ch.len_utf8();
            }
        }
        Err("unterminated string".into())
    }

    fn hex4(&mut self) -> std::result::Result<u16, String> {
        let slice = self.b.get(self.i..self.i + 4).ok_or("short \\u escape")?;
        let s = std::str::from_utf8(slice).map_err(|e| e.to_string())?;
        self.i += 4;
        u16::from_str_radix(s, 16).map_err(|e| e.to_string())
    }
}
