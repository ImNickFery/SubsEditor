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

use crate::assa::{
    KaraokeKind, apply_alignment, apply_background_box, apply_color, apply_fade, ass_to_srt_text,
    delete_style, duplicate_style, generate_word_karaoke, get_layout_resolution, get_play_res,
    is_comment_only, parse_karaoke, remove_comment_blocks, remove_comment_blocks_subtitle,
    remove_override_tag, rename_style, resample_ass_full, set_layout_resolution, strip_karaoke,
    upsert_style,
};
use crate::batch::{BatchFileStatus, BatchOptions, BatchPipeline, batch_convert};
use crate::containers::{extract_subtitle_track, list_subtitle_tracks, ts};
use crate::converter::webvtt_to_assa;
use crate::dictionaries::{
    AbbreviationList, CasingMode, DialogueStyle, NameList, apply_dialogue_style, change_casing,
};
use crate::encoding::Encoding;
use crate::fix::{FixOptions, FixRule};
use crate::formats::{FormatRegistry, ParseOptions, SaveOptions};
use crate::formatting::{
    ActorCasing, ActorSource, ActorTarget, DiffKind, RemoveFormattingFlags, convert_actors,
    convert_colors_to_dialog, diff_subtitles, remove_formatting_subtitle,
};
use crate::hash::movie_hash_file;
use crate::history::HistoryStack;
use crate::language::{detect_language, detect_language_from_filename, detect_language_from_subtitle};
use crate::media::{VadOptions, detect_speech_regions, extract_wav_peaks, parse_shot_changes};
use crate::merge::{
    PlainTextImportOptions, PlainTextSplitMode, import_plain_text, merge_lines_same_text,
    merge_short_lines,
};
use crate::model::{Color, Cue, StyleDef, Subtitle};
use crate::multiple_replace::{MultipleReplaceSet, ReplaceGroup, ReplaceRule, ReplaceRuleKind};
use crate::ocr_fix::{OcrFixEngine, OcrFixReplaceList};
use crate::ops::{merge_cues, split_cue};
use crate::persian::{
    DigitStyle, EzafeStyle, PersianOrthographyOptions, normalize_persian_subtitle,
};
use crate::qc::{QcProfile, QcSeverity, check_qc};
use crate::rtl::BidiMode;
use crate::search::{RegexSearchOptions, SearchOptions, find_all, find_regex, replace_all, replace_regex};
use crate::selection::{
    CueSelection, DurationAdjustMode, MergeSelectionMode, adjust_duration_selected,
    apply_dialogue_style_selected, apply_fixes_selected, apply_multiple_replace_selected,
    change_casing_selected, cue_matches_filter, delete_selected, duplicate_selected,
    extract_selected, list_bookmarks, merge_selected, next_bookmark, prev_bookmark,
    remove_formatting_selected, set_actor_selected, set_bookmark_selected, set_comment_selected,
    set_style_selected, shift_selected, toggle_bookmark_selected, toggle_comment_selected,
};
use crate::sync::{
    ExtrapolationMode, LinearSync, PiecewiseSync, ReferenceSyncMode, ReferenceSyncOptions,
    change_frame_rate, shift_all, sync_via_other_subtitle,
};
use crate::text_length::TextLengthStrategy;
use crate::time::{FrameRate, Timestamp};
use crate::tools::{
    RemoveHiOptions, SortBy, fix_duration_limits, remove_text_for_hi, sort_cues, unbreak_lines,
};
use crate::translate::{
    DualMergeMode, DualMergeOptions, SplitMode, build_translation_batches, merge_dual_subtitles,
    pair_subtitles, split_subtitle,
};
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
            "sync.piecewise" => self.cmd_sync_piecewise(p),
            "sync.via_reference" => self.cmd_sync_via_reference(p),
            "search.find" => self.cmd_search_find(p),
            "search.replace" => self.cmd_search_replace(p),
            "replace.multiple" => self.cmd_replace_multiple(p),
            "container.tracks" => cmd_container_tracks(p),
            "container.extract" => self.cmd_container_extract(p),
            "lang.detect" => self.cmd_lang_detect(p),
            "fmt.remove" => self.cmd_fmt_remove(p),
            "fmt.colors_to_dialog" => self.cmd_fmt_colors_to_dialog(p),
            "fmt.convert_actors" => self.cmd_fmt_convert_actors(p),
            "tools.sort" => self.cmd_tools_sort(p),
            "tools.unbreak" => self.cmd_tools_unbreak(p),
            "tools.fix_duration_limits" => self.cmd_tools_fix_duration_limits(p),
            "tools.remove_hi" => self.cmd_tools_remove_hi(p),
            "tools.webvtt_to_assa" => self.cmd_tools_webvtt_to_assa(p),
            "tools.change_casing" => self.cmd_tools_change_casing(p),
            "tools.dialog_style" => self.cmd_tools_dialog_style(p),
            "tools.merge_rollup" => self.cmd_tools_merge_rollup(p),
            "tools.merge_short_lines" => self.cmd_tools_merge_short_lines(p),
            "doc.import_plain_text" => self.cmd_doc_import_plain_text(p),
            "doc.merge_dual" => self.cmd_doc_merge_dual(p),
            "doc.pair" => self.cmd_doc_pair(p),
            "doc.split" => self.cmd_doc_split(p),
            "translate.batches" => self.cmd_translate_batches(p),
            "doc.diff" => self.cmd_doc_diff(p),
            "media.movie_hash" => cmd_media_movie_hash(p),
            "media.waveform" => cmd_media_waveform(p),
            "media.shot_changes" => cmd_media_shot_changes(p),
            "selection.resolve" => self.cmd_selection_resolve(p),
            "selection.delete" => self.cmd_selection_delete(p),
            "selection.duplicate" => self.cmd_selection_duplicate(p),
            "selection.merge" => self.cmd_selection_merge(p),
            "selection.shift" => self.cmd_selection_shift(p),
            "selection.adjust_duration" => self.cmd_selection_adjust_duration(p),
            "selection.set_meta" => self.cmd_selection_set_meta(p),
            "selection.extract" => self.cmd_selection_extract(p),
            "bookmark.list" => self.cmd_bookmark_list(p),
            "bookmark.set" => self.cmd_bookmark_set(p),
            "bookmark.navigate" => self.cmd_bookmark_navigate(p),
            "assa.styles.list" => self.cmd_assa_styles_list(p),
            "assa.styles.upsert" => self.cmd_assa_styles_upsert(p),
            "assa.styles.delete" => self.cmd_assa_styles_delete(p),
            "assa.styles.rename" => self.cmd_assa_styles_rename(p),
            "assa.styles.duplicate" => self.cmd_assa_styles_duplicate(p),
            "assa.background_box" => self.cmd_assa_background_box(p),
            "assa.resample" => self.cmd_assa_resample(p),
            "assa.override" => self.cmd_assa_override(p),
            "assa.karaoke.parse" => self.cmd_assa_karaoke_parse(p),
            "persian.normalize" => self.cmd_persian_normalize(p),
            "ocr.fix" => self.cmd_ocr_fix(p),
            "ocr.unknown_words" => self.cmd_ocr_unknown_words(p),
            "ocr.suggest" => cmd_ocr_suggest(p),
            "teletext.pages" => cmd_teletext_pages(p),
            "teletext.extract" => self.cmd_teletext_extract(p),
            "batch.convert" => cmd_batch_convert(p),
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
                    Json::str("language_detect"),
                    Json::str("text_length_strategies"),
                    Json::str("remove_formatting"),
                    Json::str("actor_converter"),
                    Json::str("webvtt_to_assa"),
                    Json::str("subtitle_diff"),
                    Json::str("movie_hasher"),
                    Json::str("smart_casing"),
                    Json::str("dialogue_style"),
                    Json::str("rollup_merge"),
                    Json::str("plain_text_import"),
                    Json::str("translation_batching"),
                    Json::str("dual_subtitles"),
                    Json::str("wav_waveform_vad"),
                    Json::str("shot_changes"),
                    Json::str("regex_engine"),
                    Json::str("multiple_replace"),
                    Json::str("selection_scope"),
                    Json::str("bookmarks_comments"),
                    Json::str("piecewise_sync"),
                    Json::str("reference_auto_sync"),
                    Json::str("assa_styles"),
                    Json::str("assa_resampler"),
                    Json::str("assa_karaoke"),
                    Json::str("assa_tags"),
                    Json::str("persian_orthography"),
                    Json::str("ocr_fix_engine"),
                    Json::str("spell_suggestions"),
                    Json::str("dvb_teletext"),
                    Json::str("mpeg_ps_vob"),
                    Json::str("batch_convert"),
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
        let filter = opt_str(p, "filter").unwrap_or("all");
        let filtered: Vec<&Cue> = doc
            .subtitle
            .cues
            .iter()
            .filter(|c| cue_matches_filter(c, filter))
            .collect();
        let total = filtered.len();
        let offset = opt_u64(p, "offset").unwrap_or(0) as usize;
        let limit = opt_u64(p, "limit").map(|v| v as usize).unwrap_or(total);
        let cues: Vec<Json> = filtered
            .into_iter()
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
        let is_comment = opt_bool(p, "is_comment");
        let layer = opt_i64(p, "layer").map(|v| v as i32);
        let effect = opt_str(p, "effect").map(str::to_string);
        let bookmark_patch: Option<Option<String>> = obj_get(p, "bookmark").map(|v| match v {
            Json::Null => None,
            Json::Str(s) => Some(s.clone()),
            _ => Some(String::new()),
        });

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
            if let Some(ic) = is_comment {
                c.is_comment = ic;
            }
            if let Some(ly) = layer {
                c.layer = ly;
            }
            if let Some(eff) = effect {
                c.effect = if eff.is_empty() { None } else { Some(eff) };
            }
            if let Some(bm) = bookmark_patch {
                c.bookmark = bm;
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

        let sel = parse_optional_selection(p)?;
        let report = if dry_run {
            apply_fixes_selected(&mut doc.subtitle, &sel, &opts)
        } else {
            let rep = doc
                .history
                .execute("fix.apply", &mut doc.subtitle, |s| {
                    apply_fixes_selected(s, &sel, &opts)
                });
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
        let mut profile = QcProfile::by_name(profile_name)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown QC profile: {profile_name}")))?;
        if let Some(strat_s) = opt_str(p, "length_strategy") {
            profile.length_strategy = TextLengthStrategy::parse(strat_s).ok_or_else(|| {
                (ERR_INVALID_PARAMS, format!("unknown length_strategy: {strat_s}"))
            })?;
        }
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
        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let shift_ms = req_i64(p, "shift_ms")?;
        let count = doc.history.execute("sync.shift", &mut doc.subtitle, |s| {
            if matches!(sel, CueSelection::All) {
                shift_all(s, Timestamp::from_millis(shift_ms));
                s.cues.len()
            } else {
                shift_selected(s, &sel, Timestamp::from_millis(shift_ms))
            }
        });
        if count > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("shifted_ms", Json::int(shift_ms)),
            ("affected_cues", Json::int(count as i64)),
        ]))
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

    fn cmd_sync_piecewise(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let extrap = match opt_str(p, "extrapolation") {
            Some(s) => ExtrapolationMode::parse(s)
                .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown extrapolation mode: {s}")))?,
            None => ExtrapolationMode::ConstantOffset,
        };
        let clamp = opt_bool(p, "clamp_non_negative").unwrap_or(true);

        let mut pw = if let Some(cue_pts) = obj_get(p, "cue_points").and_then(Json::as_arr) {
            let mut pairs = Vec::with_capacity(cue_pts.len());
            for pt in cue_pts {
                let o = pt
                    .as_obj()
                    .ok_or_else(|| (ERR_INVALID_PARAMS, "cue_point must be an object".into()))?;
                let idx = req_u64(o, "index")? as usize;
                let target_ms = req_i64(o, "target_ms")?;
                pairs.push((idx, Timestamp::from_millis(target_ms)));
            }
            let doc = self.get_doc(doc_id)?;
            PiecewiseSync::from_cue_anchors(&doc.subtitle, &pairs, extrap)
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?
        } else if let Some(pts) = obj_get(p, "points").and_then(Json::as_arr) {
            let mut pairs = Vec::with_capacity(pts.len());
            for pt in pts {
                let o = pt
                    .as_obj()
                    .ok_or_else(|| (ERR_INVALID_PARAMS, "point must be an object".into()))?;
                let old_ms = req_i64(o, "old_ms")?;
                let new_ms = req_i64(o, "new_ms")?;
                pairs.push((Timestamp::from_millis(old_ms), Timestamp::from_millis(new_ms)));
            }
            PiecewiseSync::from_anchors(&pairs, extrap)
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?
        } else {
            return Err((ERR_INVALID_PARAMS, "provide 'points' or 'cue_points' array".into()));
        };
        pw.clamp_non_negative = clamp;

        let anchor_count = pw.anchors().len();
        let doc = self.get_doc_mut(doc_id)?;
        doc.history.execute("sync.piecewise", &mut doc.subtitle, |s| {
            pw.apply(s);
        });
        doc.dirty = true;
        Ok(jobj(vec![
            ("anchor_count", Json::int(anchor_count as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_sync_via_reference(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let ref_doc_id = req_u64(p, "reference_doc_id")?;
        let reference = self.get_doc(ref_doc_id)?.subtitle.clone();
        let dry_run = opt_bool(p, "dry_run").unwrap_or(false);

        let mut opts = ReferenceSyncOptions {
            detect_fps_drift: opt_bool(p, "detect_fps_drift").unwrap_or(true),
            detect_mid_movie_cuts: opt_bool(p, "detect_mid_movie_cuts").unwrap_or(true),
            max_offset_ms: opt_i64(p, "max_offset_ms").unwrap_or(600_000),
            max_cut_jump_ms: opt_i64(p, "max_cut_jump_ms").unwrap_or(120_000),
            cut_jump_threshold_ms: opt_i64(p, "cut_jump_threshold_ms").unwrap_or(600),
            min_confidence: opt_i64(p, "min_confidence_pct")
                .map(|v| (v.clamp(0, 100) as f64) / 100.0)
                .unwrap_or(0.25),
            snap_threshold_ms: opt_i64(p, "snap_threshold_ms").unwrap_or(0),
            dry_run: true,
        };

        let doc = self.get_doc_mut(doc_id)?;
        // Always validate in dry-run first so low-confidence errors never pollute Undo history.
        let probe = sync_via_other_subtitle(&mut doc.subtitle, &reference, &opts)
            .map_err(|e| (ERR_ENGINE, e.to_string()))?;

        let report = if dry_run {
            probe
        } else {
            opts.dry_run = false;
            let rep = doc
                .history
                .execute("sync.via_reference", &mut doc.subtitle, |s| {
                    sync_via_other_subtitle(s, &reference, &opts)
                })
                .map_err(|e| (ERR_ENGINE, e.to_string()))?;
            if rep.cues_adjusted > 0 {
                doc.dirty = true;
            }
            rep
        };

        let mode_s = match report.mode {
            ReferenceSyncMode::GlobalLinear => "global_linear",
            ReferenceSyncMode::PiecewiseCuts => "piecewise_cuts",
        };
        let anchors_json: Vec<Json> = report
            .anchors
            .into_iter()
            .map(|(old_t, new_t)| {
                jobj(vec![
                    ("old_us", Json::int(old_t.as_micros())),
                    ("new_us", Json::int(new_t.as_micros())),
                ])
            })
            .collect();

        Ok(jobj(vec![
            ("dry_run", Json::Bool(dry_run)),
            ("mode", Json::str(mode_s)),
            (
                "detected_scale_ppm",
                Json::int((report.detected_scale * 1_000_000.0).round() as i64),
            ),
            (
                "global_offset_ms",
                Json::int(report.global_offset_ms.round() as i64),
            ),
            (
                "before_score_pct",
                Json::int((report.before_score * 100.0).round() as i64),
            ),
            (
                "confidence_pct",
                Json::int((report.confidence * 100.0).round() as i64),
            ),
            ("matched_cues", Json::int(report.matched_cues as i64)),
            ("detected_cuts", Json::int(report.detected_cuts as i64)),
            ("cues_adjusted", Json::int(report.cues_adjusted as i64)),
            ("anchors", Json::Arr(anchors_json)),
        ]))
    }

    fn cmd_search_find(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let query = req_str(p, "query")?;
        if opt_bool(p, "regex").unwrap_or(false) {
            let opts = RegexSearchOptions {
                case_sensitive: opt_bool(p, "case_sensitive").unwrap_or(false),
                multiline: opt_bool(p, "multiline").unwrap_or(true),
                dot_all: opt_bool(p, "dot_all").unwrap_or(false),
                ignore_tags: opt_bool(p, "ignore_tags").unwrap_or(false),
                max_replacements_per_cue: None,
            };
            let matches: Vec<Json> = find_regex(&doc.subtitle, query, &opts)
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?
                .into_iter()
                .map(|m| {
                    jobj(vec![
                        ("cue_index", Json::int(m.cue_index as i64)),
                        ("byte_start", Json::int(m.byte_start as i64)),
                        ("byte_end", Json::int(m.byte_end as i64)),
                        ("matched", Json::str(&m.matched)),
                        (
                            "groups",
                            Json::Arr(
                                m.groups
                                    .into_iter()
                                    .map(|g| g.map_or(Json::Null, |s| Json::str(&s)))
                                    .collect(),
                            ),
                        ),
                    ])
                })
                .collect();
            return Ok(jobj(vec![
                ("count", Json::int(matches.len() as i64)),
                ("matches", Json::Arr(matches)),
            ]));
        }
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
        if opt_bool(p, "regex").unwrap_or(false) {
            let opts = RegexSearchOptions {
                case_sensitive: opt_bool(p, "case_sensitive").unwrap_or(false),
                multiline: opt_bool(p, "multiline").unwrap_or(true),
                dot_all: opt_bool(p, "dot_all").unwrap_or(false),
                ignore_tags: opt_bool(p, "ignore_tags").unwrap_or(false),
                max_replacements_per_cue: opt_u64(p, "max_per_cue").map(|v| v as usize),
            };
            // Validate regex before recording history snapshot.
            let _ = find_regex(&doc.subtitle, query, &opts)
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
            let res = doc
                .history
                .execute("search.replace_regex", &mut doc.subtitle, |s| {
                    replace_regex(s, query, replacement, &opts)
                })
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
            if res > 0 {
                doc.dirty = true;
            }
            return Ok(jobj(vec![("replaced", Json::int(res as i64))]));
        }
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

    fn cmd_replace_multiple(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let dry_run = opt_bool(p, "dry_run").unwrap_or(false);

        let set = if let Some(xml) = opt_str(p, "xml") {
            MultipleReplaceSet::from_subtitle_edit_xml(xml)
        } else if let Some(preset) = opt_str(p, "preset") {
            match preset.to_ascii_lowercase().as_str() {
                "common" => MultipleReplaceSet::preset_common_cleanup(),
                "persian" | "fa" => MultipleReplaceSet::preset_persian_cleanup(),
                other => {
                    return Err((
                        ERR_INVALID_PARAMS,
                        format!("unknown multiple_replace preset: {other}"),
                    ));
                }
            }
        } else if let Some(rules_arr) = obj_get(p, "rules").and_then(Json::as_arr) {
            let rules = parse_json_replace_rules(rules_arr)?;
            MultipleReplaceSet::from_rules("Inline", rules)
        } else if let Some(groups_arr) = obj_get(p, "groups").and_then(Json::as_arr) {
            let mut set = MultipleReplaceSet::new();
            for g in groups_arr {
                let go = g
                    .as_obj()
                    .ok_or_else(|| (ERR_INVALID_PARAMS, "group must be an object".into()))?;
                let name = opt_str(go, "name").unwrap_or("Group").to_string();
                let enabled = opt_bool(go, "enabled").unwrap_or(true);
                let rules_arr = obj_get(go, "rules")
                    .and_then(Json::as_arr)
                    .ok_or_else(|| (ERR_INVALID_PARAMS, "group missing 'rules' array".into()))?;
                let rules = parse_json_replace_rules(rules_arr)?;
                set.groups.push(ReplaceGroup {
                    name,
                    enabled,
                    rules,
                });
            }
            set
        } else {
            return Err((
                ERR_INVALID_PARAMS,
                "provide 'rules', 'groups', 'xml', or 'preset'".into(),
            ));
        };

        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc_mut(doc_id)?;
        let report = if dry_run {
            apply_multiple_replace_selected(&mut doc.subtitle, &sel, &set, true)
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?
        } else {
            // Validate dry-run first so invalid regex does not pollute Undo history.
            let _ = apply_multiple_replace_selected(&mut doc.subtitle, &sel, &set, true)
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
            let rep = doc
                .history
                .execute("replace.multiple", &mut doc.subtitle, |s| {
                    apply_multiple_replace_selected(s, &sel, &set, false)
                })
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
            if rep.cues_changed > 0 {
                doc.dirty = true;
            }
            rep
        };

        let hits: Vec<Json> = report
            .rule_hits
            .into_iter()
            .map(|h| {
                jobj(vec![
                    ("group", Json::str(&h.group_name)),
                    ("rule_index", Json::int(h.rule_index as i64)),
                    ("label", Json::str(&h.label)),
                    ("hits", Json::int(h.hits as i64)),
                ])
            })
            .collect();
        let changes: Vec<Json> = report
            .changes
            .into_iter()
            .map(|c| {
                jobj(vec![
                    ("cue_index", Json::int(c.cue_index as i64)),
                    ("cue_number", Json::int(c.cue_number as i64)),
                    ("before", Json::str(&c.before)),
                    ("after", Json::str(&c.after)),
                    (
                        "applied_rules",
                        Json::Arr(c.applied_rules.iter().map(|r| Json::str(r)).collect()),
                    ),
                ])
            })
            .collect();

        Ok(jobj(vec![
            ("dry_run", Json::Bool(dry_run)),
            ("total_replacements", Json::int(report.total_replacements as i64)),
            ("cues_changed", Json::int(report.cues_changed as i64)),
            ("rule_hits", Json::Arr(hits)),
            ("changes", Json::Arr(changes)),
        ]))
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

    fn cmd_lang_detect(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let from_file = opt_str(p, "filename").and_then(detect_language_from_filename);
        let detected = if let Some(doc_id) = opt_u64(p, "doc_id") {
            detect_language_from_subtitle(&self.get_doc(doc_id)?.subtitle)
        } else if let Some(text) = opt_str(p, "text") {
            detect_language(text)
        } else if let Some(info) = from_file {
            return Ok(jobj(vec![
                ("iso639_1", Json::str(info.iso639_1)),
                ("iso639_2", Json::str(info.iso639_2)),
                ("name", Json::str(info.name)),
                ("is_rtl", Json::Bool(info.is_rtl)),
                ("confidence_pct", Json::int(90)),
            ]));
        } else {
            return Err((ERR_INVALID_PARAMS, "provide 'doc_id', 'text', or 'filename'".into()));
        };

        match detected {
            Some(d) => Ok(jobj(vec![
                ("iso639_1", Json::str(d.info.iso639_1)),
                ("iso639_2", Json::str(d.info.iso639_2)),
                ("name", Json::str(d.info.name)),
                ("is_rtl", Json::Bool(d.info.is_rtl)),
                ("confidence_pct", Json::int((d.confidence * 100.0).round() as i64)),
            ])),
            None => match from_file {
                Some(info) => Ok(jobj(vec![
                    ("iso639_1", Json::str(info.iso639_1)),
                    ("iso639_2", Json::str(info.iso639_2)),
                    ("name", Json::str(info.name)),
                    ("is_rtl", Json::Bool(info.is_rtl)),
                    ("confidence_pct", Json::int(80)),
                ])),
                None => Ok(Json::Null),
            },
        }
    }

    fn cmd_fmt_remove(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let rules = opt_str(p, "rules").unwrap_or("all");
        let flags = RemoveFormattingFlags::parse_list(rules);
        let changed = doc
            .history
            .execute("fmt.remove", &mut doc.subtitle, |s| {
                if matches!(sel, CueSelection::All) {
                    remove_formatting_subtitle(s, flags)
                } else {
                    remove_formatting_selected(s, &sel, flags)
                }
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_cues", Json::int(changed as i64))]))
    }

    fn cmd_fmt_colors_to_dialog(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let dash_first = opt_bool(p, "dash_on_first").unwrap_or(true);
        let changed = doc
            .history
            .execute("fmt.colors_to_dialog", &mut doc.subtitle, |s| {
                convert_colors_to_dialog(s, dash_first)
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_cues", Json::int(changed as i64))]))
    }

    fn cmd_fmt_convert_actors(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let source = match opt_str(p, "source").unwrap_or("square") {
            "square" | "brackets" => ActorSource::SquareBrackets,
            "parens" | "parentheses" => ActorSource::Parentheses,
            "colon" | "before_colon" => ActorSource::BeforeColon,
            "actor" | "actor_field" => ActorSource::ActorField,
            other => return Err((ERR_INVALID_PARAMS, format!("unknown actor source: {other}"))),
        };
        let target = match opt_str(p, "target").unwrap_or("actor") {
            "square" | "brackets" => ActorTarget::SquareBrackets,
            "parens" | "parentheses" => ActorTarget::Parentheses,
            "colon" | "before_colon" => ActorTarget::BeforeColon,
            "actor" | "actor_field" => ActorTarget::ActorField,
            "strip" => ActorTarget::Strip,
            other => return Err((ERR_INVALID_PARAMS, format!("unknown actor target: {other}"))),
        };
        let casing = match opt_str(p, "casing").unwrap_or("keep") {
            "upper" => ActorCasing::Upper,
            "lower" => ActorCasing::Lower,
            "title" => ActorCasing::Title,
            _ => ActorCasing::Keep,
        };
        let res = doc
            .history
            .execute("fmt.convert_actors", &mut doc.subtitle, |s| {
                convert_actors(s, source, target, casing)
            });
        if res.changed_cues > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("changed_cues", Json::int(res.changed_cues as i64)),
            (
                "actors",
                Json::Arr(res.actors.iter().map(|a| Json::str(a)).collect()),
            ),
        ]))
    }

    fn cmd_tools_sort(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let by_s = opt_str(p, "by").unwrap_or("start");
        let by = SortBy::parse(by_s)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown sort key: {by_s}")))?;
        let desc = opt_bool(p, "descending").unwrap_or(false);
        doc.history.execute("tools.sort", &mut doc.subtitle, |s| {
            sort_cues(s, by, desc);
        });
        doc.dirty = true;
        Ok(jobj(vec![("sorted", Json::Bool(true))]))
    }

    fn cmd_tools_unbreak(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let max_len = opt_u64(p, "max_len").unwrap_or(42) as usize;
        let changed = doc
            .history
            .execute("tools.unbreak", &mut doc.subtitle, |s| {
                unbreak_lines(s, max_len)
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_cues", Json::int(changed as i64))]))
    }

    fn cmd_tools_fix_duration_limits(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let min_ms = opt_i64(p, "min_ms").unwrap_or(1_000);
        let max_ms = opt_i64(p, "max_ms").unwrap_or(7_000);
        let min_gap_ms = opt_i64(p, "min_gap_ms").unwrap_or(40);
        let changed = doc
            .history
            .execute("tools.fix_duration_limits", &mut doc.subtitle, |s| {
                fix_duration_limits(s, min_ms, max_ms, min_gap_ms)
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_cues", Json::int(changed as i64))]))
    }

    fn cmd_tools_remove_hi(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let mut opts = RemoveHiOptions::default();
        if let Some(v) = opt_bool(p, "square_brackets") {
            opts.remove_square_brackets = v;
        }
        if let Some(v) = opt_bool(p, "parentheses") {
            opts.remove_parentheses = v;
        }
        if let Some(v) = opt_bool(p, "music_lines") {
            opts.remove_music_lines = v;
        }
        if let Some(v) = opt_bool(p, "speaker_colon") {
            opts.remove_speaker_before_colon = v;
        }
        if let Some(v) = opt_bool(p, "only_uppercase_speakers") {
            opts.only_uppercase_speakers = v;
        }
        if let Some(v) = opt_bool(p, "interjections") {
            opts.remove_interjections = v;
        }
        if let Some(v) = opt_bool(p, "remove_empty_cues") {
            opts.remove_empty_cues = v;
        }
        let changed = doc
            .history
            .execute("tools.remove_hi", &mut doc.subtitle, |s| {
                remove_text_for_hi(s, &opts)
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("changed_cues", Json::int(changed as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_tools_webvtt_to_assa(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let width = opt_u64(p, "width").unwrap_or(1920) as u32;
        let height = opt_u64(p, "height").unwrap_or(1080) as u32;
        doc.history
            .execute("tools.webvtt_to_assa", &mut doc.subtitle, |s| {
                *s = webvtt_to_assa(s, width, height);
            });
        doc.format_id = Some("ass".into());
        doc.dirty = true;
        Ok(jobj(vec![
            ("style_count", Json::int(doc.subtitle.styles.len() as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_tools_change_casing(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let mode_s = opt_str(p, "mode").unwrap_or("normal");
        let mode = CasingMode::parse(mode_s)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown casing mode: {mode_s}")))?;
        let mut names = NameList::builtin_default();
        if let Some(arr) = obj_get(p, "custom_names").and_then(Json::as_arr) {
            for item in arr {
                if let Some(n) = item.as_str() {
                    names.add(n);
                }
            }
        }
        let abbrevs = AbbreviationList::builtin_default();
        let changed = doc
            .history
            .execute("tools.change_casing", &mut doc.subtitle, |s| {
                if matches!(sel, CueSelection::All) {
                    change_casing(s, mode, &names, &abbrevs)
                } else {
                    change_casing_selected(s, &sel, mode, &names, &abbrevs)
                }
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_cues", Json::int(changed as i64))]))
    }

    fn cmd_tools_dialog_style(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let style_s = opt_str(p, "style").unwrap_or("both-space");
        let style = DialogueStyle::parse(style_s)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown dialog style: {style_s}")))?;
        let changed = doc
            .history
            .execute("tools.dialog_style", &mut doc.subtitle, |s| {
                if matches!(sel, CueSelection::All) {
                    apply_dialogue_style(s, style)
                } else {
                    apply_dialogue_style_selected(s, &sel, style)
                }
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_cues", Json::int(changed as i64))]))
    }

    fn cmd_tools_merge_rollup(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let max_gap_ms = opt_i64(p, "max_gap_ms").unwrap_or(250);
        let inc = opt_bool(p, "include_incrementing").unwrap_or(true);
        let before = doc.subtitle.cues.len();
        doc.history
            .execute("tools.merge_rollup", &mut doc.subtitle, |s| {
                *s = merge_lines_same_text(s, max_gap_ms, inc);
            });
        let after = doc.subtitle.cues.len();
        if after != before {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("before_count", Json::int(before as i64)),
            ("after_count", Json::int(after as i64)),
        ]))
    }

    fn cmd_tools_merge_short_lines(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let max_gap_ms = opt_i64(p, "max_gap_ms").unwrap_or(500);
        let max_cpl = opt_u64(p, "max_cpl").unwrap_or(42) as usize;
        let only_cont = opt_bool(p, "only_continuation").unwrap_or(true);
        let before = doc.subtitle.cues.len();
        doc.history
            .execute("tools.merge_short_lines", &mut doc.subtitle, |s| {
                *s = merge_short_lines(s, max_gap_ms, max_cpl, only_cont);
            });
        let after = doc.subtitle.cues.len();
        if after != before {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("before_count", Json::int(before as i64)),
            ("after_count", Json::int(after as i64)),
        ]))
    }

    fn cmd_doc_import_plain_text(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let text = req_str(p, "text")?;
        let split_mode = match opt_str(p, "mode").unwrap_or("auto") {
            "one-line" | "line" => PlainTextSplitMode::OneLinePerCue,
            "paragraph" | "para" => PlainTextSplitMode::ParagraphPerCue,
            _ => PlainTextSplitMode::AutoSplit,
        };
        let opts = PlainTextImportOptions {
            split_mode,
            max_chars_per_line: opt_u64(p, "max_cpl").unwrap_or(42) as usize,
            max_lines_per_cue: opt_u64(p, "max_lines").unwrap_or(2) as usize,
            target_cps: opt_i64(p, "target_cps").map(|v| v as f64).unwrap_or(17.0),
            min_duration_ms: opt_i64(p, "min_ms").unwrap_or(1_000),
            max_duration_ms: opt_i64(p, "max_ms").unwrap_or(6_000),
            gap_ms: opt_i64(p, "gap_ms").unwrap_or(80),
            start_offset: Timestamp::from_millis(opt_i64(p, "start_offset_ms").unwrap_or(0)),
        };
        let sub = import_plain_text(text, &opts);
        let cue_count = sub.cues.len();
        let doc_id = self.alloc_doc(sub, None, Some("srt".into()));
        Ok(jobj(vec![
            ("doc_id", Json::int(doc_id as i64)),
            ("cue_count", Json::int(cue_count as i64)),
        ]))
    }

    fn cmd_doc_merge_dual(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let primary = self.get_doc(req_u64(p, "primary_doc_id")?)?.subtitle.clone();
        let secondary = self.get_doc(req_u64(p, "secondary_doc_id")?)?.subtitle.clone();
        let mode_s = opt_str(p, "mode").unwrap_or("bottom-and-top");
        let mode = DualMergeMode::parse(mode_s)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown dual merge mode: {mode_s}")))?;
        let opts = DualMergeOptions {
            mode,
            secondary_color: opt_str(p, "secondary_color").map(str::to_string),
            secondary_style: opt_str(p, "secondary_style").map(str::to_string),
            min_overlap_ratio: 0.2,
        };
        let merged = merge_dual_subtitles(&primary, &secondary, &opts);
        let cue_count = merged.cues.len();
        let doc_id = self.alloc_doc(merged, None, Some("srt".into()));
        Ok(jobj(vec![
            ("doc_id", Json::int(doc_id as i64)),
            ("cue_count", Json::int(cue_count as i64)),
        ]))
    }

    fn cmd_doc_pair(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let orig = &self.get_doc(req_u64(p, "original_doc_id")?)?.subtitle;
        let tr = &self.get_doc(req_u64(p, "translated_doc_id")?)?.subtitle;
        let pairs = pair_subtitles(orig, tr, 0.15);
        let arr: Vec<Json> = pairs
            .into_iter()
            .map(|cp| {
                jobj(vec![
                    (
                        "original_index",
                        cp.original_index.map_or(Json::Null, |v| Json::int(v as i64)),
                    ),
                    (
                        "translated_index",
                        cp.translated_index
                            .map_or(Json::Null, |v| Json::int(v as i64)),
                    ),
                    ("overlap_pct", Json::int((cp.overlap_ratio * 100.0).round() as i64)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("count", Json::int(arr.len() as i64)),
            ("pairs", Json::Arr(arr)),
        ]))
    }

    fn cmd_doc_split(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sub = self.get_doc(req_u64(p, "doc_id")?)?.subtitle.clone();
        let rebase = opt_bool(p, "rebase_to_zero").unwrap_or(true);
        let mode = if let Some(arr) = obj_get(p, "cut_points_ms").and_then(Json::as_arr) {
            let mut cuts = Vec::with_capacity(arr.len());
            for item in arr {
                let ms = item
                    .as_i64()
                    .ok_or_else(|| (ERR_INVALID_PARAMS, "cut_points_ms must contain integers".into()))?;
                cuts.push(Timestamp::from_millis(ms));
            }
            SplitMode::AtTimestamps {
                cut_points: cuts,
                rebase_to_zero: rebase,
            }
        } else {
            let parts = opt_u64(p, "parts").unwrap_or(2) as usize;
            SplitMode::ByPartCount {
                parts,
                rebase_to_zero: rebase,
            }
        };
        let split = split_subtitle(&sub, &mode);
        let mut ids = Vec::with_capacity(split.len());
        for part in split {
            let id = self.alloc_doc(part, None, Some("srt".into()));
            ids.push(Json::int(id as i64));
        }
        Ok(jobj(vec![("doc_ids", Json::Arr(ids))]))
    }

    fn cmd_translate_batches(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let max_chars = opt_u64(p, "max_chars").unwrap_or(2_000) as usize;
        let max_cues = opt_u64(p, "max_cues").unwrap_or(30) as usize;
        let batches = build_translation_batches(&doc.subtitle, max_chars, max_cues);
        let arr: Vec<Json> = batches
            .into_iter()
            .map(|b| {
                let items: Vec<Json> = b
                    .items
                    .into_iter()
                    .map(|it| {
                        jobj(vec![
                            ("cue_index", Json::int(it.cue_index as i64)),
                            ("clean_text", Json::str(&it.protected.clean_text)),
                            (
                                "tokens",
                                Json::Arr(it.protected.tokens.iter().map(|t| Json::str(t)).collect()),
                            ),
                        ])
                    })
                    .collect();
                jobj(vec![
                    ("batch_index", Json::int(b.batch_index as i64)),
                    ("total_chars", Json::int(b.total_chars as i64)),
                    ("items", Json::Arr(items)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("batch_count", Json::int(arr.len() as i64)),
            ("batches", Json::Arr(arr)),
        ]))
    }

    fn cmd_doc_diff(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let a = self.get_doc(req_u64(p, "doc_a")?)?;
        let b = self.get_doc(req_u64(p, "doc_b")?)?;
        let d = diff_subtitles(&a.subtitle, &b.subtitle);
        let entries: Vec<Json> = d
            .entries
            .iter()
            .filter(|e| !matches!(e.kind, DiffKind::Unchanged))
            .map(|e| {
                let (kind_s, tc, tmc) = match e.kind {
                    DiffKind::Unchanged => ("unchanged", false, false),
                    DiffKind::Modified {
                        text_changed,
                        timing_changed,
                    } => ("modified", text_changed, timing_changed),
                    DiffKind::Added => ("added", true, true),
                    DiffKind::Removed => ("removed", true, true),
                };
                jobj(vec![
                    ("index", Json::int(e.index as i64)),
                    ("kind", Json::str(kind_s)),
                    ("text_changed", Json::Bool(tc)),
                    ("timing_changed", Json::Bool(tmc)),
                    ("left", e.left.as_ref().map_or(Json::Null, cue_to_json)),
                    ("right", e.right.as_ref().map_or(Json::Null, cue_to_json)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("unchanged", Json::int(d.unchanged as i64)),
            ("modified", Json::int(d.modified as i64)),
            ("added", Json::int(d.added as i64)),
            ("removed", Json::int(d.removed as i64)),
            ("differences", Json::Arr(entries)),
        ]))
    }

    fn cmd_selection_resolve(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let sel = parse_optional_selection(p)?;
        let indices = sel.resolve(&doc.subtitle);
        Ok(jobj(vec![
            ("count", Json::int(indices.len() as i64)),
            (
                "indices",
                Json::Arr(indices.into_iter().map(|i| Json::int(i as i64)).collect()),
            ),
        ]))
    }

    fn cmd_selection_delete(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let removed = doc
            .history
            .execute("selection.delete", &mut doc.subtitle, |s| {
                delete_selected(s, &sel)
            });
        if removed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("deleted", Json::int(removed as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_selection_duplicate(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let added = doc
            .history
            .execute("selection.duplicate", &mut doc.subtitle, |s| {
                duplicate_selected(s, &sel)
            });
        if added > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("duplicated", Json::int(added as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_selection_merge(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let mode = match opt_str(p, "mode").unwrap_or("all") {
            "contiguous" | "runs" | "contiguous-runs" => MergeSelectionMode::ContiguousRuns,
            _ => MergeSelectionMode::AllIntoOne,
        };
        let as_dialogue = opt_bool(p, "as_dialogue").unwrap_or(false);
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        if sel.resolve(&doc.subtitle).len() < 2 {
            return Err((
                ERR_INVALID_PARAMS,
                "selection.merge requires at least 2 selected cues".into(),
            ));
        }
        let merged = doc
            .history
            .execute("selection.merge", &mut doc.subtitle, |s| {
                merge_selected(s, &sel, mode, as_dialogue)
            })
            .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
        if merged > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("merged_away", Json::int(merged as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_selection_shift(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let shift_ms = req_i64(p, "shift_ms")?;
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let affected = doc
            .history
            .execute("selection.shift", &mut doc.subtitle, |s| {
                shift_selected(s, &sel, Timestamp::from_millis(shift_ms))
            });
        if affected > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("shifted_ms", Json::int(shift_ms)),
            ("affected_cues", Json::int(affected as i64)),
        ]))
    }

    fn cmd_selection_adjust_duration(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let avoid_overlap = opt_bool(p, "avoid_overlap").unwrap_or(true);
        let min_gap_ms = opt_i64(p, "min_gap_ms").unwrap_or(40);
        let mode = match opt_str(p, "mode").unwrap_or("add") {
            "add" | "add-ms" => DurationAdjustMode::AddMs(req_i64(p, "value_ms")?),
            "percent" | "scale" => {
                let pct = req_i64(p, "percent")? as f64;
                DurationAdjustMode::ScalePercent(pct)
            }
            "fixed" | "fixed-ms" => DurationAdjustMode::FixedMs(req_i64(p, "value_ms")?),
            "cps" | "recalculate" => DurationAdjustMode::RecalculateByCps {
                cps: opt_i64(p, "cps").map(|v| v as f64).unwrap_or(17.0),
                min_ms: opt_i64(p, "min_ms").unwrap_or(1_000),
                max_ms: opt_i64(p, "max_ms").unwrap_or(6_000),
            },
            other => {
                return Err((
                    ERR_INVALID_PARAMS,
                    format!("unknown duration adjust mode: {other}"),
                ));
            }
        };
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let changed = doc
            .history
            .execute("selection.adjust_duration", &mut doc.subtitle, |s| {
                adjust_duration_selected(s, &sel, mode, avoid_overlap, min_gap_ms)
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_cues", Json::int(changed as i64))]))
    }

    fn cmd_selection_set_meta(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let style_patch: Option<Option<String>> = obj_get(p, "style").map(|v| match v {
            Json::Null => None,
            Json::Str(s) if !s.trim().is_empty() => Some(s.clone()),
            _ => None,
        });
        let actor_patch: Option<Option<String>> = obj_get(p, "actor").map(|v| match v {
            Json::Null => None,
            Json::Str(s) if !s.trim().is_empty() => Some(s.clone()),
            _ => None,
        });
        let is_comment = opt_bool(p, "is_comment");
        let toggle_comment = opt_bool(p, "toggle_comment").unwrap_or(false);
        let bookmark_patch: Option<Option<String>> = obj_get(p, "bookmark").map(|v| match v {
            Json::Null => None,
            Json::Str(s) => Some(s.clone()),
            _ => Some(String::new()),
        });
        let toggle_bookmark = opt_bool(p, "toggle_bookmark").unwrap_or(false);
        let default_note = opt_str(p, "default_note").unwrap_or("").to_string();

        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let changed = doc
            .history
            .execute("selection.set_meta", &mut doc.subtitle, |s| {
                let mut c = 0usize;
                if let Some(ref st) = style_patch {
                    c += set_style_selected(s, &sel, st.as_deref());
                }
                if let Some(ref ac) = actor_patch {
                    c += set_actor_selected(s, &sel, ac.as_deref());
                }
                if let Some(ic) = is_comment {
                    c += set_comment_selected(s, &sel, ic);
                } else if toggle_comment {
                    c += toggle_comment_selected(s, &sel);
                }
                if let Some(ref bm) = bookmark_patch {
                    c += set_bookmark_selected(s, &sel, bm.as_deref());
                } else if toggle_bookmark {
                    c += toggle_bookmark_selected(s, &sel, &default_note);
                }
                c
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("changed_fields", Json::int(changed as i64))]))
    }

    fn cmd_selection_extract(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let extracted = {
            let doc = self.get_doc(req_u64(p, "doc_id")?)?;
            extract_selected(&doc.subtitle, &sel)
        };
        let cue_count = extracted.cues.len();
        let new_id = self.alloc_doc(extracted, None, Some("srt".into()));
        Ok(jobj(vec![
            ("doc_id", Json::int(new_id as i64)),
            ("cue_count", Json::int(cue_count as i64)),
        ]))
    }

    fn cmd_bookmark_list(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let items: Vec<Json> = list_bookmarks(&doc.subtitle)
            .into_iter()
            .map(|b| {
                jobj(vec![
                    ("index", Json::int(b.index as i64)),
                    ("number", Json::int(b.number as i64)),
                    ("id", Json::int(b.id as i64)),
                    ("start_us", Json::int(b.start.as_micros())),
                    ("end_us", Json::int(b.end.as_micros())),
                    ("text", Json::str(&b.text)),
                    ("note", Json::str(&b.note)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("count", Json::int(items.len() as i64)),
            ("bookmarks", Json::Arr(items)),
        ]))
    }

    fn cmd_bookmark_set(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let toggle = opt_bool(p, "toggle").unwrap_or(false);
        let note_patch: Option<String> = match obj_get(p, "note") {
            Some(Json::Null) => None,
            Some(Json::Str(s)) => Some(s.clone()),
            None if opt_bool(p, "clear").unwrap_or(false) => None,
            _ => Some(String::new()),
        };
        let sel = if let Some(idx) = opt_u64(p, "index") {
            CueSelection::Indices(vec![idx as usize])
        } else {
            parse_optional_selection(p)?
        };

        let doc = self.get_doc_mut(doc_id)?;
        let affected = doc
            .history
            .execute("bookmark.set", &mut doc.subtitle, |s| {
                if toggle {
                    toggle_bookmark_selected(s, &sel, note_patch.as_deref().unwrap_or(""))
                } else {
                    set_bookmark_selected(s, &sel, note_patch.as_deref())
                }
            });
        if affected > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![("affected_cues", Json::int(affected as i64))]))
    }

    fn cmd_bookmark_navigate(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let from_index = opt_u64(p, "from_index").unwrap_or(0) as usize;
        let direction = opt_str(p, "direction").unwrap_or("next");
        let wrap = opt_bool(p, "wrap").unwrap_or(true);
        let found = if direction.eq_ignore_ascii_case("prev")
            || direction.eq_ignore_ascii_case("previous")
        {
            prev_bookmark(&doc.subtitle, from_index, wrap)
        } else {
            next_bookmark(&doc.subtitle, from_index, wrap)
        };
        match found {
            Some(idx) => Ok(jobj(vec![
                ("found", Json::Bool(true)),
                ("index", Json::int(idx as i64)),
                ("cue", cue_to_json(&doc.subtitle.cues[idx])),
            ])),
            None => Ok(jobj(vec![
                ("found", Json::Bool(false)),
                ("index", Json::Null),
                ("cue", Json::Null),
            ])),
        }
    }

    fn cmd_assa_styles_list(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let items: Vec<Json> = doc.subtitle.styles.iter().map(style_to_json).collect();
        Ok(jobj(vec![
            ("count", Json::int(items.len() as i64)),
            ("styles", Json::Arr(items)),
        ]))
    }

    fn cmd_assa_styles_upsert(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let style_obj = obj_get(p, "style")
            .and_then(Json::as_obj)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing 'style' object".into()))?;
        let name = req_str(style_obj, "name")?.trim().to_string();
        if name.is_empty() {
            return Err((ERR_INVALID_PARAMS, "style 'name' cannot be empty".into()));
        }
        let base = self
            .get_doc(doc_id)?
            .subtitle
            .find_style(&name)
            .cloned()
            .unwrap_or_else(|| StyleDef {
                name: name.clone(),
                ..StyleDef::default()
            });
        let merged = parse_style_patch(base, style_obj)?;
        let out_json = style_to_json(&merged);

        let doc = self.get_doc_mut(doc_id)?;
        let updated = doc
            .history
            .execute("assa.styles.upsert", &mut doc.subtitle, |s| {
                upsert_style(s, merged)
            });
        doc.dirty = true;
        Ok(jobj(vec![
            ("updated", Json::Bool(updated)),
            ("style_count", Json::int(doc.subtitle.styles.len() as i64)),
            ("style", out_json),
        ]))
    }

    fn cmd_assa_styles_delete(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let name = req_str(p, "name")?.to_string();
        let fallback = opt_str(p, "fallback_style").map(str::to_string);
        let (removed, reassigned) = doc
            .history
            .execute("assa.styles.delete", &mut doc.subtitle, |s| {
                delete_style(s, &name, fallback.as_deref())
            });
        if removed {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("removed", Json::Bool(removed)),
            ("cues_reassigned", Json::int(reassigned as i64)),
            ("style_count", Json::int(doc.subtitle.styles.len() as i64)),
        ]))
    }

    fn cmd_assa_styles_rename(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let old_name = req_str(p, "old_name")?.to_string();
        let new_name = req_str(p, "new_name")?.trim().to_string();
        if new_name.is_empty() {
            return Err((ERR_INVALID_PARAMS, "new_name cannot be empty".into()));
        }
        // Validate before recording history snapshot.
        {
            let sub = &self.get_doc(doc_id)?.subtitle;
            if sub.find_style(&old_name).is_none() {
                return Err((ERR_INVALID_PARAMS, format!("style '{old_name}' not found")));
            }
            if !old_name.eq_ignore_ascii_case(&new_name) && sub.find_style(&new_name).is_some() {
                return Err((ERR_INVALID_PARAMS, format!("style '{new_name}' already exists")));
            }
        }
        let doc = self.get_doc_mut(doc_id)?;
        let updated = doc
            .history
            .execute("assa.styles.rename", &mut doc.subtitle, |s| {
                rename_style(s, &old_name, &new_name)
            })
            .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
        doc.dirty = true;
        Ok(jobj(vec![("cues_updated", Json::int(updated as i64))]))
    }

    fn cmd_assa_styles_duplicate(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let source_name = req_str(p, "source_name")?.to_string();
        let new_name = req_str(p, "new_name")?.trim().to_string();
        if new_name.is_empty() {
            return Err((ERR_INVALID_PARAMS, "new_name cannot be empty".into()));
        }
        {
            let sub = &self.get_doc(doc_id)?.subtitle;
            if sub.find_style(&source_name).is_none() {
                return Err((
                    ERR_INVALID_PARAMS,
                    format!("style '{source_name}' not found"),
                ));
            }
            if sub.find_style(&new_name).is_some() {
                return Err((ERR_INVALID_PARAMS, format!("style '{new_name}' already exists")));
            }
        }
        let doc = self.get_doc_mut(doc_id)?;
        doc.history
            .execute("assa.styles.duplicate", &mut doc.subtitle, |s| {
                duplicate_style(s, &source_name, &new_name)
            })
            .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
        doc.dirty = true;
        Ok(jobj(vec![(
            "style_count",
            Json::int(doc.subtitle.styles.len() as i64),
        )]))
    }

    fn cmd_assa_background_box(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let style_name = opt_str(p, "style_name").unwrap_or("Box").to_string();
        let box_color = match opt_str(p, "color") {
            Some(s) => Color::parse(s)
                .ok_or_else(|| (ERR_INVALID_PARAMS, format!("invalid color: {s}")))?,
            None => Color {
                r: 0,
                g: 0,
                b: 0,
                a: 192,
            },
        };
        let padding_px = if let Some(p10) = opt_i64(p, "padding_x10") {
            (p10.max(0) as f64) / 10.0
        } else {
            opt_i64(p, "padding_px").unwrap_or(4).max(0) as f64
        };
        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let affected = doc
            .history
            .execute("assa.background_box", &mut doc.subtitle, |s| {
                apply_background_box(s, &sel, &style_name, box_color, padding_px)
            });
        doc.dirty = true;
        Ok(jobj(vec![
            ("style_name", Json::str(&style_name)),
            ("affected_cues", Json::int(affected as i64)),
            ("style_count", Json::int(doc.subtitle.styles.len() as i64)),
        ]))
    }

    fn cmd_assa_resample(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc_id = req_u64(p, "doc_id")?;
        let width = req_u64(p, "width")? as u32;
        let height = req_u64(p, "height")? as u32;
        if width == 0 || height == 0 {
            return Err((
                ERR_INVALID_PARAMS,
                "width and height must be positive integers".into(),
            ));
        }
        let clear_layout = opt_bool(p, "clear_layout").unwrap_or(false);
        let explicit_layout = match (opt_u64(p, "layout_width"), opt_u64(p, "layout_height")) {
            (Some(lw), Some(lh)) => Some((lw as u32, lh as u32)),
            (None, None) => None,
            _ => {
                return Err((
                    ERR_INVALID_PARAMS,
                    "provide both layout_width and layout_height".into(),
                ));
            }
        };

        let doc = self.get_doc_mut(doc_id)?;
        let changed = doc
            .history
            .execute("assa.resample", &mut doc.subtitle, |s| {
                let res = resample_ass_full(s, width, height);
                if clear_layout {
                    set_layout_resolution(s, 0, 0);
                } else if let Some((lw, lh)) = explicit_layout {
                    set_layout_resolution(s, lw, lh);
                }
                res
            })
            .map_err(|e| (ERR_ENGINE, e.to_string()))?;
        doc.dirty = true;

        let (prx, pry) = get_play_res(&doc.subtitle).unwrap_or((width, height));
        let layout = get_layout_resolution(&doc.subtitle);
        Ok(jobj(vec![
            ("play_res_x", Json::int(prx as i64)),
            ("play_res_y", Json::int(pry as i64)),
            (
                "layout_res_x",
                layout.map_or(Json::Null, |(lw, _)| Json::int(lw as i64)),
            ),
            (
                "layout_res_y",
                layout.map_or(Json::Null, |(_, lh)| Json::int(lh as i64)),
            ),
            ("changed_cues", Json::int(changed as i64)),
        ]))
    }

    fn cmd_assa_override(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let doc_id = req_u64(p, "doc_id")?;

        let fade = match (opt_i64(p, "fade_in_ms"), opt_i64(p, "fade_out_ms")) {
            (Some(fi), Some(fo)) => Some((fi, fo)),
            (Some(fi), None) => Some((fi, 0)),
            (None, Some(fo)) => Some((0, fo)),
            (None, None) => None,
        };
        let alignment = match opt_u64(p, "alignment") {
            Some(an) if (1..=9).contains(&an) => Some(an as u8),
            Some(an) => {
                return Err((
                    ERR_INVALID_PARAMS,
                    format!("alignment must be in 1..=9 (got {an})"),
                ));
            }
            None => None,
        };
        let color = match opt_str(p, "color") {
            Some(cs) => {
                let c = Color::parse(cs)
                    .ok_or_else(|| (ERR_INVALID_PARAMS, format!("invalid color: {cs}")))?;
                let ch = opt_u64(p, "color_channel").unwrap_or(1);
                if !(1..=4).contains(&ch) {
                    return Err((
                        ERR_INVALID_PARAMS,
                        format!("color_channel must be in 1..=4 (got {ch})"),
                    ));
                }
                Some((ch as u8, c))
            }
            None => None,
        };
        let remove_tag = opt_str(p, "remove_tag").map(str::to_string);
        let strip_comments = opt_bool(p, "strip_comments").unwrap_or(false);
        let strip_kar = opt_bool(p, "strip_karaoke").unwrap_or(false);
        let karaoke_kind = match opt_str(p, "karaoke_kind") {
            Some(ks) => Some(
                KaraokeKind::parse(ks)
                    .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown karaoke_kind: {ks}")))?,
            ),
            None => None,
        };
        let to_srt_html = opt_bool(p, "to_srt_html").unwrap_or(false);
        let keep_alignment = opt_bool(p, "keep_alignment").unwrap_or(false);

        let doc = self.get_doc_mut(doc_id)?;
        let changed = doc
            .history
            .execute("assa.override", &mut doc.subtitle, |s| {
                let mut touched = 0usize;
                if strip_comments {
                    if matches!(sel, CueSelection::All) {
                        let cleaned = remove_comment_blocks_subtitle(s);
                        if cleaned.cues != s.cues {
                            let before_len = s.cues.len();
                            let mut diff = before_len.abs_diff(cleaned.cues.len());
                            for (a, b) in s.cues.iter().zip(cleaned.cues.iter()) {
                                if a.text != b.text {
                                    diff += 1;
                                }
                            }
                            *s = cleaned;
                            touched += diff.max(1);
                        }
                    } else {
                        let idxs = sel.resolve(s);
                        let mut to_drop = Vec::new();
                        for idx in idxs {
                            if is_comment_only(&s.cues[idx].text) {
                                to_drop.push(idx);
                            } else {
                                let updated = remove_comment_blocks(&s.cues[idx].text);
                                if updated != s.cues[idx].text {
                                    s.cues[idx].text = updated;
                                    touched += 1;
                                }
                            }
                        }
                        for idx in to_drop.into_iter().rev() {
                            s.cues.remove(idx);
                            touched += 1;
                        }
                        s.renumber();
                    }
                }
                if let Some(ref key) = remove_tag {
                    for idx in sel.resolve(s) {
                        let updated = remove_override_tag(&s.cues[idx].text, key);
                        if updated != s.cues[idx].text {
                            s.cues[idx].text = updated;
                            touched += 1;
                        }
                    }
                }
                if strip_kar {
                    for idx in sel.resolve(s) {
                        let updated = strip_karaoke(&s.cues[idx].text);
                        if updated != s.cues[idx].text {
                            s.cues[idx].text = updated;
                            touched += 1;
                        }
                    }
                }
                if let Some(kind) = karaoke_kind {
                    for idx in sel.resolve(s) {
                        let updated = generate_word_karaoke(&s.cues[idx], kind);
                        if updated != s.cues[idx].text {
                            s.cues[idx].text = updated;
                            touched += 1;
                        }
                    }
                }
                if let Some((fi, fo)) = fade {
                    touched += apply_fade(s, &sel, fi, fo);
                }
                if let Some(an) = alignment {
                    touched += apply_alignment(s, &sel, an).unwrap_or(0);
                }
                if let Some((ch, col)) = color {
                    touched += apply_color(s, &sel, ch, col).unwrap_or(0);
                }
                if to_srt_html {
                    for idx in sel.resolve(s) {
                        let updated = ass_to_srt_text(&s.cues[idx].text, keep_alignment);
                        if updated != s.cues[idx].text {
                            s.cues[idx].text = updated;
                            touched += 1;
                        }
                    }
                }
                touched
            });
        if changed > 0 {
            doc.dirty = true;
        }
        Ok(jobj(vec![
            ("changed_cues", Json::int(changed as i64)),
            ("cue_count", Json::int(doc.subtitle.cues.len() as i64)),
        ]))
    }

    fn cmd_assa_karaoke_parse(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let index = req_u64(p, "index")? as usize;
        if index >= doc.subtitle.cues.len() {
            return Err((
                ERR_INVALID_PARAMS,
                format!("cue index out of range: {index}"),
            ));
        }
        let syllables: Vec<Json> = parse_karaoke(&doc.subtitle.cues[index])
            .into_iter()
            .map(|s| {
                jobj(vec![
                    ("text", Json::str(&s.text)),
                    ("kind", Json::str(s.kind.tag_name())),
                    ("duration_cs", Json::int(s.duration_cs as i64)),
                    ("start_us", Json::int(s.start.as_micros())),
                    ("end_us", Json::int(s.end.as_micros())),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("count", Json::int(syllables.len() as i64)),
            ("syllables", Json::Arr(syllables)),
        ]))
    }

    fn cmd_persian_normalize(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let dry_run = opt_bool(p, "dry_run").unwrap_or(false);
        let mut opts = match opt_str(p, "preset") {
            Some(name) => PersianOrthographyOptions::by_preset(name).ok_or_else(|| {
                (ERR_INVALID_PARAMS, format!("unknown Persian preset: {name}"))
            })?,
            None => PersianOrthographyOptions::standard(),
        };
        if let Some(v) = opt_bool(p, "normalize_letters") {
            opts.normalize_letters = v;
        }
        if let Some(v) = opt_bool(p, "normalize_teh_marbuta") {
            opts.normalize_teh_marbuta = v;
        }
        if let Some(es) = opt_str(p, "ezafe_style") {
            opts.ezafe_style = EzafeStyle::parse(es)
                .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown ezafe_style: {es}")))?;
        }
        if let Some(v) = opt_bool(p, "strip_kashida") {
            opts.strip_kashida = v;
        }
        if let Some(v) = opt_bool(p, "strip_diacritics") {
            opts.strip_diacritics = v;
        }
        if let Some(ds) = opt_str(p, "digits") {
            opts.digits = DigitStyle::parse(ds)
                .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown digits style: {ds}")))?;
        }
        if let Some(v) = opt_bool(p, "fix_zwnj_prefixes") {
            opts.fix_zwnj_prefixes = v;
        }
        if let Some(v) = opt_bool(p, "fix_joined_mi") {
            opts.fix_joined_mi = v;
        }
        if let Some(v) = opt_bool(p, "fix_zwnj_suffixes") {
            opts.fix_zwnj_suffixes = v;
        }
        if let Some(v) = opt_bool(p, "fix_zwnj_compounds") {
            opts.fix_zwnj_compounds = v;
        }
        if let Some(v) = opt_bool(p, "strip_non_joining_zwnj") {
            opts.strip_non_joining_zwnj = v;
        }
        if let Some(v) = opt_bool(p, "fix_punctuation") {
            opts.fix_punctuation = v;
        }
        if let Some(v) = opt_bool(p, "fix_spacing") {
            opts.fix_spacing = v;
        }
        if let Some(v) = opt_bool(p, "convert_quotes_to_guillemets") {
            opts.convert_quotes_to_guillemets = v;
        }

        let doc = self.get_doc_mut(req_u64(p, "doc_id")?)?;
        let report = if dry_run {
            normalize_persian_subtitle(&mut doc.subtitle, &sel, &opts, true)
        } else {
            let rep = doc
                .history
                .execute("persian.normalize", &mut doc.subtitle, |s| {
                    normalize_persian_subtitle(s, &sel, &opts, false)
                });
            if !rep.changes.is_empty() {
                doc.dirty = true;
            }
            rep
        };

        let changes: Vec<Json> = report
            .changes
            .into_iter()
            .map(|c| {
                jobj(vec![
                    ("cue_index", Json::int(c.cue_index as i64)),
                    ("cue_number", Json::int(c.cue_number as i64)),
                    ("before", Json::str(&c.before)),
                    ("after", Json::str(&c.after)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("dry_run", Json::Bool(dry_run)),
            ("changed_cues", Json::int(changes.len() as i64)),
            ("changes", Json::Arr(changes)),
        ]))
    }

    fn cmd_ocr_fix(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let dry_run = opt_bool(p, "dry_run").unwrap_or(false);
        let doc_id = req_u64(p, "doc_id")?;
        let sample: String = self
            .get_doc(doc_id)?
            .subtitle
            .cues
            .iter()
            .take(40)
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let lang = opt_str(p, "language").unwrap_or("auto");
        let mut engine = OcrFixEngine::for_language(lang, &sample);

        if let Some(xml) = opt_str(p, "xml") {
            let parsed = OcrFixReplaceList::from_subtitle_edit_xml(xml);
            if opt_bool(p, "replace_builtin").unwrap_or(false) {
                engine.replace_list = parsed;
            } else {
                engine.replace_list.merge(parsed);
            }
        }
        if let Some(words) = obj_get(p, "custom_words").and_then(Json::as_arr) {
            for item in words {
                if let Some(w) = item.as_str() {
                    engine.dictionary.add(w);
                }
            }
        }
        if let Some(v) = opt_bool(p, "fix_i_l_and_digits") {
            engine.options.fix_i_l_and_digits = v;
        }
        if let Some(v) = opt_bool(p, "use_dictionary_partial_fixes") {
            engine.options.use_dictionary_partial_fixes = v;
        }
        if let Some(v) = opt_bool(p, "apply_regex_rules") {
            engine.options.apply_regex_rules = v;
        }
        if let Some(v) = opt_bool(p, "apply_persian_orthography") {
            engine.options.apply_persian_orthography = v;
        }

        let doc = self.get_doc_mut(doc_id)?;
        let report = if dry_run {
            engine.fix_subtitle(&mut doc.subtitle, &sel, true)
        } else {
            let rep = doc.history.execute("ocr.fix", &mut doc.subtitle, |s| {
                engine.fix_subtitle(s, &sel, false)
            });
            if !rep.changes.is_empty() {
                doc.dirty = true;
            }
            rep
        };

        let changes: Vec<Json> = report
            .changes
            .into_iter()
            .map(|c| {
                jobj(vec![
                    ("cue_index", Json::int(c.cue_index as i64)),
                    ("cue_number", Json::int(c.cue_number as i64)),
                    ("before", Json::str(&c.before)),
                    ("after", Json::str(&c.after)),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("dry_run", Json::Bool(dry_run)),
            ("changed_cues", Json::int(changes.len() as i64)),
            ("changes", Json::Arr(changes)),
        ]))
    }

    fn cmd_ocr_unknown_words(&self, p: &[(String, Json)]) -> RpcResult<Json> {
        let sel = parse_optional_selection(p)?;
        let doc = self.get_doc(req_u64(p, "doc_id")?)?;
        let sample: String = doc
            .subtitle
            .cues
            .iter()
            .take(40)
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let lang = opt_str(p, "language").unwrap_or("auto");
        let mut engine = OcrFixEngine::for_language(lang, &sample);
        if let Some(words) = obj_get(p, "custom_words").and_then(Json::as_arr) {
            for item in words {
                if let Some(w) = item.as_str() {
                    engine.dictionary.add(w);
                }
            }
        }
        let max_sugg = opt_u64(p, "max_suggestions").unwrap_or(5) as usize;
        let limit = opt_u64(p, "limit").map(|v| v as usize);
        let mut hits = engine.find_unknown_words(&doc.subtitle, &sel, max_sugg);
        if let Some(lim) = limit {
            hits.truncate(lim);
        }
        let arr: Vec<Json> = hits
            .into_iter()
            .map(|h| {
                jobj(vec![
                    ("cue_index", Json::int(h.cue_index as i64)),
                    ("cue_number", Json::int(h.cue_number as i64)),
                    ("word", Json::str(&h.word)),
                    (
                        "suggestions",
                        Json::Arr(h.suggestions.iter().map(|s| Json::str(s)).collect()),
                    ),
                ])
            })
            .collect();
        Ok(jobj(vec![
            ("count", Json::int(arr.len() as i64)),
            ("hits", Json::Arr(arr)),
        ]))
    }

    fn cmd_teletext_extract(&mut self, p: &[(String, Json)]) -> RpcResult<Json> {
        let path_s = req_str(p, "path")?;
        let pid = opt_u64(p, "pid").map(|v| v as u16);
        let page = opt_u64(p, "page").map(|v| v as u16);
        let bytes = std::fs::read(path_s).map_err(|e| (ERR_ENGINE, e.to_string()))?;
        let sub = ts::extract_teletext_subtitle(&bytes, pid, page)
            .map_err(|e| (ERR_ENGINE, e.to_string()))?;
        let chosen_page = sub
            .metadata
            .get("TeletextPage")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(888);
        let cue_count = sub.cues.len();
        let doc_id = self.alloc_doc(sub, Some(path_s.to_string()), Some("srt".into()));
        Ok(jobj(vec![
            ("doc_id", Json::int(doc_id as i64)),
            ("page", Json::int(chosen_page)),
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
        Json::str("netflix-cjk"),
        Json::str("bbc"),
        Json::str("ebu"),
    ])
}

fn cmd_media_movie_hash(p: &[(String, Json)]) -> RpcResult<Json> {
    let path_s = req_str(p, "path")?;
    let hash = movie_hash_file(Path::new(path_s)).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    Ok(jobj(vec![("hash", Json::str(&hash))]))
}

fn cmd_ocr_suggest(p: &[(String, Json)]) -> RpcResult<Json> {
    let word = req_str(p, "word")?;
    let lang = opt_str(p, "language").unwrap_or("auto");
    let max_sugg = opt_u64(p, "max_suggestions").unwrap_or(5) as usize;
    let mut engine = OcrFixEngine::for_language(lang, word);
    if let Some(words) = obj_get(p, "custom_words").and_then(Json::as_arr) {
        for item in words {
            if let Some(w) = item.as_str() {
                engine.dictionary.add(w);
            }
        }
    }
    let known = engine.dictionary.contains(word) || engine.names.contains(word);
    let suggestions = if known {
        Vec::new()
    } else {
        engine.dictionary.suggest(word, max_sugg)
    };
    Ok(jobj(vec![
        ("word", Json::str(word)),
        ("known", Json::Bool(known)),
        (
            "suggestions",
            Json::Arr(suggestions.iter().map(|s| Json::str(s)).collect()),
        ),
    ]))
}

fn cmd_teletext_pages(p: &[(String, Json)]) -> RpcResult<Json> {
    let path_s = req_str(p, "path")?;
    let pid = opt_u64(p, "pid").map(|v| v as u16);
    let bytes = std::fs::read(path_s).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    let pages = ts::extract_teletext_pages(&bytes, pid).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    let items: Vec<Json> = pages
        .into_iter()
        .map(|(page, sub)| {
            jobj(vec![
                ("page", Json::int(page as i64)),
                ("cue_count", Json::int(sub.cues.len() as i64)),
            ])
        })
        .collect();
    Ok(jobj(vec![
        ("count", Json::int(items.len() as i64)),
        ("pages", Json::Arr(items)),
    ]))
}

fn cmd_batch_convert(p: &[(String, Json)]) -> RpcResult<Json> {
    let inputs_arr = obj_get(p, "inputs")
        .and_then(Json::as_arr)
        .ok_or_else(|| (ERR_INVALID_PARAMS, "missing 'inputs' path array".into()))?;
    let mut inputs = Vec::with_capacity(inputs_arr.len());
    for item in inputs_arr {
        let s = item
            .as_str()
            .ok_or_else(|| (ERR_INVALID_PARAMS, "inputs must contain path strings".into()))?;
        inputs.push(std::path::PathBuf::from(s));
    }

    let mut opts = BatchOptions {
        target_format: opt_str(p, "target_format").unwrap_or("srt").to_string(),
        output_dir: opt_str(p, "output_dir").map(std::path::PathBuf::from),
        recursive: opt_bool(p, "recursive").unwrap_or(false),
        preserve_tree: opt_bool(p, "preserve_tree").unwrap_or(true),
        suffix: opt_str(p, "suffix").unwrap_or("").to_string(),
        overwrite: opt_bool(p, "overwrite").unwrap_or(false),
        dry_run: opt_bool(p, "dry_run").unwrap_or(false),
        ..BatchOptions::default()
    };
    if let Some(exts) = obj_get(p, "extensions").and_then(Json::as_arr) {
        for item in exts {
            if let Some(e) = item.as_str() {
                opts.extensions.push(e.to_string());
            }
        }
    }
    if let Some(enc) = opt_str(p, "encoding") {
        opts.save_options.encoding =
            Encoding::parse(enc).map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
    }
    if opt_bool(p, "crlf").unwrap_or(false) {
        opts.save_options.line_ending = "\r\n";
    }
    if let Some(fps_s) = opt_str(p, "fps") {
        opts.save_options.frame_rate =
            Some(FrameRate::parse(fps_s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?);
    }

    let mut pipe = BatchPipeline::default();
    if let Some(rules_arr) = obj_get(p, "fix_rules").and_then(Json::as_arr) {
        let mut rules = Vec::new();
        for item in rules_arr {
            let s = item
                .as_str()
                .ok_or_else(|| (ERR_INVALID_PARAMS, "fix_rules must contain strings".into()))?;
            if s.eq_ignore_ascii_case("all") {
                rules = FixRule::all_rules();
                break;
            }
            rules.push(
                FixRule::from_id(s)
                    .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown fix rule: {s}")))?,
            );
        }
        pipe.fix_options = Some(FixOptions {
            rules,
            ..FixOptions::default()
        });
    }
    if let Some(preset) = opt_str(p, "persian_preset") {
        pipe.persian = Some(PersianOrthographyOptions::by_preset(preset).ok_or_else(|| {
            (
                ERR_INVALID_PARAMS,
                format!("unknown persian_preset: {preset}"),
            )
        })?);
    }
    if let Some(ocr_lang) = opt_str(p, "ocr_lang") {
        pipe.ocr_fix_language = Some(ocr_lang.to_string());
    }
    if let Some(fmt_strip) = opt_str(p, "strip_formatting") {
        pipe.remove_formatting = Some(fmt_strip.to_string());
    }
    pipe.shift_ms = opt_i64(p, "shift_ms");
    if let (Some(ff), Some(ft)) = (opt_str(p, "fps_from"), opt_str(p, "fps_to")) {
        let f1 = FrameRate::parse(ff).map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
        let f2 = FrameRate::parse(ft).map_err(|e| (ERR_INVALID_PARAMS, e.to_string()))?;
        pipe.change_fps = Some((f1, f2));
    }
    if let (Some(w), Some(h)) = (opt_u64(p, "ass_width"), opt_u64(p, "ass_height")) {
        pipe.ass_resample = Some((w as u32, h as u32));
    }
    pipe.strip_comments = opt_bool(p, "strip_comments").unwrap_or(false);
    pipe.strip_ass_comment_blocks = opt_bool(p, "strip_ass_comment_blocks").unwrap_or(false);
    pipe.qc_profile = opt_str(p, "qc_profile").map(str::to_string);
    opts.pipeline = pipe;

    let rep = batch_convert(&inputs, &opts).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    let files: Vec<Json> = rep
        .files
        .into_iter()
        .map(|f| {
            let (status_s, message) = match f.status {
                BatchFileStatus::Succeeded => ("succeeded", None),
                BatchFileStatus::Skipped(m) => ("skipped", Some(m)),
                BatchFileStatus::Failed(m) => ("failed", Some(m)),
            };
            jobj(vec![
                ("input_path", Json::str(&f.input_path.to_string_lossy())),
                ("output_path", Json::str(&f.output_path.to_string_lossy())),
                ("source_format", opt_jstr(f.source_format.as_deref())),
                ("source_encoding", opt_jstr(f.source_encoding.as_deref())),
                ("cue_count_before", Json::int(f.cue_count_before as i64)),
                ("cue_count_after", Json::int(f.cue_count_after as i64)),
                ("qc_errors", Json::int(f.qc_errors as i64)),
                ("qc_warnings", Json::int(f.qc_warnings as i64)),
                ("status", Json::str(status_s)),
                ("message", opt_jstr(message.as_deref())),
            ])
        })
        .collect();

    Ok(jobj(vec![
        ("dry_run", Json::Bool(rep.dry_run)),
        ("total", Json::int(rep.total as i64)),
        ("succeeded", Json::int(rep.succeeded as i64)),
        ("skipped", Json::int(rep.skipped as i64)),
        ("failed", Json::int(rep.failed as i64)),
        ("files", Json::Arr(files)),
    ]))
}

fn parse_json_replace_rules(arr: &[Json]) -> RpcResult<Vec<ReplaceRule>> {
    let mut rules = Vec::with_capacity(arr.len());
    for item in arr {
        let o = item
            .as_obj()
            .ok_or_else(|| (ERR_INVALID_PARAMS, "rule must be an object".into()))?;
        let find = req_str(o, "find")?.to_string();
        let replace_with = opt_str(o, "replace_with").unwrap_or("").to_string();
        let kind_s = opt_str(o, "kind").unwrap_or("normal");
        let kind = ReplaceRuleKind::parse(kind_s)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("unknown rule kind: {kind_s}")))?;
        rules.push(ReplaceRule {
            enabled: opt_bool(o, "enabled").unwrap_or(true),
            find,
            replace_with,
            kind,
            description: opt_str(o, "description").unwrap_or("").to_string(),
            ignore_tags: opt_bool(o, "ignore_tags").unwrap_or(false),
        });
    }
    Ok(rules)
}

fn cmd_media_waveform(p: &[(String, Json)]) -> RpcResult<Json> {
    let path_s = req_str(p, "path")?;
    let pps = opt_u64(p, "peaks_per_second").unwrap_or(50) as u32;
    let run_vad = opt_bool(p, "detect_speech").unwrap_or(false);
    let bytes = std::fs::read(path_s).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    let wf = extract_wav_peaks(&bytes, pps).map_err(|e| (ERR_ENGINE, e.to_string()))?;
    let peaks_json: Vec<Json> = wf
        .peaks
        .iter()
        .map(|pk| {
            jobj(vec![
                ("min_milli", Json::int((pk.min * 1000.0).round() as i64)),
                ("max_milli", Json::int((pk.max * 1000.0).round() as i64)),
                ("rms_milli", Json::int((pk.rms * 1000.0).round() as i64)),
            ])
        })
        .collect();
    let speech_json = if run_vad {
        let regions = detect_speech_regions(&wf, &VadOptions::default());
        Json::Arr(
            regions
                .into_iter()
                .map(|r| {
                    jobj(vec![
                        ("start_us", Json::int(r.start.as_micros())),
                        ("end_us", Json::int(r.end.as_micros())),
                        ("peak_rms_milli", Json::int((r.peak_rms * 1000.0).round() as i64)),
                    ])
                })
                .collect(),
        )
    } else {
        Json::Null
    };
    Ok(jobj(vec![
        ("sample_rate", Json::int(wf.info.sample_rate as i64)),
        ("channels", Json::int(wf.info.channels as i64)),
        ("bits_per_sample", Json::int(wf.info.bits_per_sample as i64)),
        ("duration_us", Json::int(wf.info.duration.as_micros())),
        ("peaks_per_second", Json::int(wf.peaks_per_second as i64)),
        ("peak_count", Json::int(peaks_json.len() as i64)),
        ("peaks", Json::Arr(peaks_json)),
        ("speech_regions", speech_json),
    ]))
}

fn cmd_media_shot_changes(p: &[(String, Json)]) -> RpcResult<Json> {
    let text = req_str(p, "text")?;
    let fps = opt_str(p, "fps")
        .map(|s| FrameRate::parse(s).map_err(|e| (ERR_INVALID_PARAMS, e.to_string())))
        .transpose()?
        .unwrap_or(FrameRate::FPS_23_976);
    let ts = parse_shot_changes(text, fps);
    let arr: Vec<Json> = ts.iter().map(|t| Json::int(t.as_micros())).collect();
    Ok(jobj(vec![
        ("count", Json::int(arr.len() as i64)),
        ("timestamps_us", Json::Arr(arr)),
    ]))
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
        ("is_comment", Json::Bool(c.is_comment)),
        ("bookmark", opt_jstr(c.bookmark.as_deref())),
    ])
}

fn color_to_hex(c: Color) -> String {
    if c.a == 255 {
        c.to_hex_rgb()
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", c.r, c.g, c.b, c.a)
    }
}

fn style_to_json(s: &StyleDef) -> Json {
    jobj(vec![
        ("name", Json::str(&s.name)),
        ("font_name", Json::str(&s.font_name)),
        ("font_size", Json::int(s.font_size as i64)),
        ("primary_color", Json::str(&color_to_hex(s.primary_color))),
        ("secondary_color", Json::str(&color_to_hex(s.secondary_color))),
        ("outline_color", Json::str(&color_to_hex(s.outline_color))),
        ("back_color", Json::str(&color_to_hex(s.back_color))),
        ("bold", Json::Bool(s.bold)),
        ("italic", Json::Bool(s.italic)),
        ("underline", Json::Bool(s.underline)),
        ("strikeout", Json::Bool(s.strikeout)),
        ("scale_x", Json::int(s.scale_x as i64)),
        ("scale_y", Json::int(s.scale_y as i64)),
        ("spacing", Json::int(s.spacing as i64)),
        ("angle", Json::int(s.angle as i64)),
        ("border_style", Json::int(s.border_style as i64)),
        ("outline_x10", Json::int(s.outline_x10 as i64)),
        ("shadow_x10", Json::int(s.shadow_x10 as i64)),
        ("alignment", Json::int(s.alignment as i64)),
        ("margin_l", Json::int(s.margin_l as i64)),
        ("margin_r", Json::int(s.margin_r as i64)),
        ("margin_v", Json::int(s.margin_v as i64)),
        ("encoding", Json::int(s.encoding as i64)),
    ])
}

fn parse_style_patch(mut st: StyleDef, o: &[(String, Json)]) -> RpcResult<StyleDef> {
    if let Some(v) = opt_str(o, "name") {
        st.name = v.trim().to_string();
    }
    if let Some(v) = opt_str(o, "font_name") {
        st.font_name = v.to_string();
    }
    if let Some(v) = opt_i64(o, "font_size") {
        st.font_size = v.max(1) as i32;
    }
    if let Some(v) = opt_str(o, "primary_color") {
        st.primary_color = Color::parse(v)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("invalid primary_color: {v}")))?;
    }
    if let Some(v) = opt_str(o, "secondary_color") {
        st.secondary_color = Color::parse(v)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("invalid secondary_color: {v}")))?;
    }
    if let Some(v) = opt_str(o, "outline_color") {
        st.outline_color = Color::parse(v)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("invalid outline_color: {v}")))?;
    }
    if let Some(v) = opt_str(o, "back_color") {
        st.back_color = Color::parse(v)
            .ok_or_else(|| (ERR_INVALID_PARAMS, format!("invalid back_color: {v}")))?;
    }
    if let Some(v) = opt_bool(o, "bold") {
        st.bold = v;
    }
    if let Some(v) = opt_bool(o, "italic") {
        st.italic = v;
    }
    if let Some(v) = opt_bool(o, "underline") {
        st.underline = v;
    }
    if let Some(v) = opt_bool(o, "strikeout") {
        st.strikeout = v;
    }
    if let Some(v) = opt_i64(o, "scale_x") {
        st.scale_x = v as i32;
    }
    if let Some(v) = opt_i64(o, "scale_y") {
        st.scale_y = v as i32;
    }
    if let Some(v) = opt_i64(o, "spacing") {
        st.spacing = v as i32;
    }
    if let Some(v) = opt_i64(o, "angle") {
        st.angle = v as i32;
    }
    if let Some(v) = opt_i64(o, "border_style") {
        st.border_style = v as i32;
    }
    if let Some(v) = opt_i64(o, "outline_x10") {
        st.outline_x10 = v as i32;
    }
    if let Some(v) = opt_i64(o, "shadow_x10") {
        st.shadow_x10 = v as i32;
    }
    if let Some(v) = opt_u64(o, "alignment") {
        if !(1..=9).contains(&v) {
            return Err((ERR_INVALID_PARAMS, format!("alignment must be 1..=9 (got {v})")));
        }
        st.alignment = v as u8;
    }
    if let Some(v) = opt_i64(o, "margin_l") {
        st.margin_l = v as i32;
    }
    if let Some(v) = opt_i64(o, "margin_r") {
        st.margin_r = v as i32;
    }
    if let Some(v) = opt_i64(o, "margin_v") {
        st.margin_v = v as i32;
    }
    if let Some(v) = opt_i64(o, "encoding") {
        st.encoding = v as i32;
    }
    Ok(st)
}

fn parse_optional_selection(p: &[(String, Json)]) -> RpcResult<CueSelection> {
    let src = match obj_get(p, "selection") {
        Some(Json::Obj(o)) => o.as_slice(),
        Some(Json::Str(spec)) => {
            return CueSelection::parse_one_based_spec(spec)
                .map_err(|e| (ERR_INVALID_PARAMS, e.to_string()));
        }
        Some(Json::Null) | None => p,
        _ => {
            return Err((
                ERR_INVALID_PARAMS,
                "'selection' must be an object or string".into(),
            ));
        }
    };

    let mut clauses: Vec<CueSelection> = Vec::new();
    if let Some(arr) = obj_get(src, "indices").and_then(Json::as_arr) {
        let mut idxs = Vec::with_capacity(arr.len());
        for item in arr {
            let v = item.as_i64().ok_or_else(|| {
                (
                    ERR_INVALID_PARAMS,
                    "indices must contain non-negative integers".into(),
                )
            })?;
            if v < 0 {
                return Err((ERR_INVALID_PARAMS, "negative cue index".into()));
            }
            idxs.push(v as usize);
        }
        clauses.push(CueSelection::Indices(idxs));
    }
    if let Some(ro) = obj_get(src, "range").and_then(Json::as_obj) {
        let start = req_u64(ro, "start")? as usize;
        let end = req_u64(ro, "end")? as usize;
        clauses.push(CueSelection::Range { start, end });
    }
    if let Some(tr) = obj_get(src, "time_range_us").and_then(Json::as_obj) {
        let start = Timestamp::from_micros(req_i64(tr, "start")?);
        let end = Timestamp::from_micros(req_i64(tr, "end")?);
        clauses.push(CueSelection::TimeRange { start, end });
    }
    if let Some(filter) = opt_str(src, "filter") {
        match filter.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "all" => clauses.push(CueSelection::All),
            "bookmarked" | "bookmarks" => clauses.push(CueSelection::Bookmarked),
            "comments" | "comment" => clauses.push(CueSelection::Comments),
            "non_comments" | "dialogues" | "active" => clauses.push(CueSelection::NonComments),
            other => {
                return Err((
                    ERR_INVALID_PARAMS,
                    format!("unknown selection filter: {other}"),
                ));
            }
        }
    }
    if let Some(st) = opt_str(src, "style_filter") {
        clauses.push(CueSelection::Style(st.to_string()));
    }
    if let Some(ac) = opt_str(src, "actor_filter") {
        clauses.push(CueSelection::Actor(ac.to_string()));
    }

    let base = match clauses.len() {
        0 => CueSelection::All,
        1 => clauses.pop().unwrap_or(CueSelection::All),
        _ => CueSelection::Intersection(clauses),
    };
    if opt_bool(src, "invert").unwrap_or(false) {
        Ok(CueSelection::Inverted(Box::new(base)))
    } else {
        Ok(base)
    }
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
