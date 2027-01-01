//! # `subcore`
//!
//! A high-precision, zero-dependency Rust subtitle engine inspired by
//! [Subtitle Edit (`libse`)](https://github.com/SubtitleEdit/subtitleedit) and
//! architected to eliminate its legacy limitations:
//!
//! - **Exact microsecond integer timing** ([`Timestamp`]) — zero floating-point drift.
//! - **Rational frame rates & SMPTE drop-frame math** ([`FrameRate`]).
//! - **Structured rich-text AST** ([`RichText`]) instead of fragile regex tag munging.
//! - **Built-in legacy encoding auto-detection** including Persian/Arabic **Windows-1256**,
//!   UTF-8/BOM, UTF-16 LE/BE, UTF-32 LE/BE, and Windows-1252.
//! - **First-class Persian (Farsi) / Arabic / Hebrew RTL & BiDi support** ([`rtl`]).
//! - **Confidence-scored multi-format registry** with 30 codecs ([`formats`]).
//! - **Audit-logged `FixCommonErrors` pipeline** with dry-run diff previews ([`fix`]).
//! - **Smart linguistic `AutoBreakLine`** (English & Persian conjunctions, tag-safe).
//! - **Broadcast QC linter** (Netflix EN/FA, BBC, EBU profiles) ([`qc`]).
//! - **Two-point & multi-point least-squares drift sync** and shot-change snapping ([`sync`]).
//! - **Built-in Undo/Redo history stack** ([`HistoryStack`]).

pub mod assa;
pub mod autobreak;
pub mod autosync;
pub mod batch;
pub mod bridge;
pub mod cea708;
pub mod containers;
pub mod converter;
pub mod dictionaries;
pub mod encoding;
pub mod encoding_cjk;
pub mod error;
pub mod fix;
pub mod formats;
pub mod formatting;
pub mod hash;
pub mod history;
pub mod language;
pub mod media;
pub mod merge;
pub mod model;
pub mod multiple_replace;
pub mod ocr_fix;
pub mod ops;
pub mod persian;
pub mod qc;
pub mod regex;
pub mod richtext;
pub mod rtl;
pub mod search;
pub mod selection;
pub mod sync;
pub mod teletext;
pub mod text_length;
pub mod time;
pub mod tools;
pub mod translate;

pub use assa::{
    AssOverrideBlock, AssSegment, AssTag, FontScaleRun, KaraokeKind, KaraokeSyllable,
    apply_alignment, apply_background_box, apply_color, apply_fade, ass_to_srt_text,
    build_karaoke, calculate_length_assa, delete_style, display_resolution, duplicate_style,
    font_scale_runs, format_ass_num, format_ass_segments, generate_word_karaoke,
    get_layout_resolution, get_play_res, has_size_tags, is_comment_only,
    layout_resolution_after_resample, parse_ass_segments, parse_karaoke, remove_comment_blocks,
    remove_comment_blocks_subtitle, remove_override_tag, remove_ssa_tags, rename_style,
    resample_ass_full, resample_override_tags_drawing, resample_override_tags_font,
    resample_override_tags_position, set_layout_resolution, set_override_tag, set_play_res,
    strip_karaoke, upsert_style,
};
pub use batch::{
    BatchFileResult, BatchFileStatus, BatchOptions, BatchPipeline, BatchReport, batch_convert,
    collect_batch_inputs,
};
pub use bridge::{OpenDocument, SessionHost, handle_stateless_json};
pub use converter::{apply_position_to_assa, webvtt_to_assa};
pub use dictionaries::{
    AbbreviationList, CasingMode, DialogueStyle, NameList, NoBreakAfterList, apply_dialogue_style,
    change_casing, change_casing_text, fix_dialogue_dashes, fix_dialogue_spaces,
};
pub use encoding::Encoding;
pub use error::{ParseWarning, Result, SubError, WarningSeverity};
pub use fix::{FixChange, FixOptions, FixReport, FixRule, apply_fixes};
pub use formats::{FormatRegistry, ParseOptions, ParseReport, SaveOptions, SubtitleFormat};
pub use formatting::{
    ActorCasing, ActorConvertResult, ActorSource, ActorTarget, DiffEntry, DiffKind,
    RemoveFormattingFlags, SubtitleDiff, convert_actors, convert_colors_to_dialog, diff_subtitles,
    remove_formatting, remove_formatting_subtitle,
};
pub use hash::{movie_hash_bytes, movie_hash_file, movie_hash_reader, murmurhash3_32};
pub use history::HistoryStack;
pub use language::{
    DetectedLanguage, LanguageInfo, detect_language, detect_language_from_filename,
    detect_language_from_subtitle, lookup_language,
};
pub use media::{
    SpeechRegion, VadOptions, WavInfo, WaveformPeak, WaveformPeaks, detect_speech_regions,
    encode_wav_pcm16, extract_wav_peaks, format_shot_changes_frames, format_shot_changes_seconds,
    parse_shot_changes, snap_cues_to_speech,
};
pub use merge::{
    PlainTextImportOptions, PlainTextSplitMode, import_plain_text, merge_lines_same_text,
    merge_roll_up_captions, merge_roll_up_captions_with_max_lines, merge_short_lines,
    qualifies_for_merge,
};
pub use model::{Color, Cue, StyleDef, Subtitle};
pub use multiple_replace::{
    MultipleReplaceReport, MultipleReplaceSet, ReplaceChange, ReplaceGroup, ReplaceRule,
    ReplaceRuleKind, RuleHitCount,
};
pub use ocr_fix::{
    OcrFixChange, OcrFixEngine, OcrFixOptions, OcrFixReplaceList, OcrFixReport, OcrRegexRule,
    UnknownWordHit, WordDictionary,
};
pub use persian::{
    DigitStyle, EzafeStyle, PersianFixChange, PersianFixReport, PersianOrthographyOptions,
    normalize_persian_subtitle, normalize_persian_text,
};
pub use qc::{QcIssue, QcProfile, QcReport, QcSeverity, check_qc};
pub use regex::{
    Regex, RegexMatch, RegexOptions, build_whole_word_pattern, count_newline_safe, escape_regex,
    expand_replacement, fix_newline_pattern, replace_newline_safe,
};
pub use richtext::{RichText, Span, TextStyle};
pub use rtl::{BidiMode, DetectedScript};
pub use search::{
    RegexSearchMatch, RegexSearchOptions, SearchMatch, SearchOptions, find_regex, replace_regex,
};
pub use selection::{
    BookmarkEntry, CueSelection, DurationAdjustMode, MergeSelectionMode, adjust_duration_selected,
    apply_dialogue_style_selected, apply_fixes_selected, apply_multiple_replace_selected,
    auto_break_selected, change_casing_selected, clear_all_bookmarks, cue_matches_filter,
    delete_selected, duplicate_selected, export_bookmarks_text, extract_selected, list_bookmarks,
    merge_selected, next_bookmark, prev_bookmark, remove_formatting_selected, set_actor_selected,
    set_bookmark_selected, set_comment_selected, set_style_selected, shift_selected,
    strip_comments, toggle_bookmark_selected, toggle_comment_selected, unbreak_selected,
};
pub use sync::{
    ExtrapolationMode, LinearSync, PiecewiseSync, ReferenceSyncMode, ReferenceSyncOptions,
    ReferenceSyncReport, interval_overlap_f1, sync_via_other_subtitle,
};
pub use teletext::{
    DEFAULT_COLOR_MAP, G0_DESIGNATION_COUNT, NATIONAL_SUBSET_POSITIONS, TeletextDecoder,
    TeletextPageSummary, TeletextPesPacket, X26_G2_MODE, add_odd_parity, apply_x26_diacritic,
    color_to_teletext_rgb12, create_dvbttx_header, create_latin_g0_row, decode_latin_g2,
    decode_teletext_pes_stream, encode_teletext_pes_stream, hamming_8_4_decode,
    hamming_8_4_encode, hamming_24_18_decode, hamming_24_18_encode, parse_dvbttx_header,
    teletext_color_to_html, teletext_data_units_per_packet, try_get_latin_g0_code,
    try_get_x26_replacement,
};
pub use text_length::{
    TextLengthStrategy, calculate_length, chars_per_second_with, is_cjk_char, max_line_length_with,
};
pub use time::{FrameRate, Timestamp};
pub use translate::{
    CuePair, DualMergeMode, DualMergeOptions, ProtectedText, SplitMode, TranslationApplyReport,
    TranslationBatch, TranslationBatchItem, append_subtitles, apply_translated_items,
    build_translation_batches, merge_dual_subtitles, pair_subtitles, protect_tags, restore_tags,
    split_subtitle,
};
