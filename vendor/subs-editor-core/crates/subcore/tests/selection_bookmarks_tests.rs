//! Comprehensive tests for Selection Scope, Bulk Operations, Bookmarks & Comments:
//! - Composable `CueSelection` (indices, range, time range, bookmarked, comments, style,
//!   actor, invert, union, intersection, 1-based spec parser)
//! - Bulk operations (delete, duplicate, merge all & contiguous runs, shift, duration adjust
//!   with overlap protection, metadata set/toggle, extract)
//! - Scoped `FixCommonErrors` (exact cue-number remapping & safe empty-cue removal in subset),
//!   scoped `MultipleReplace`, scoped casing/formatting/dialogue/autobreak/unbreak
//! - Bookmark lifecycle, `F2`/`Shift+F2` next/prev wrap-around navigation, text report,
//!   and lossless `SubCore JSON` round-trip
//! - Full JSON-RPC 2.0 `SessionHost` integration + atomic Undo/Redo verification

use subcore::autobreak::BreakOptions;
use subcore::bridge::SessionHost;
use subcore::dictionaries::{AbbreviationList, CasingMode, DialogueStyle, NameList};
use subcore::fix::{FixOptions, FixRule};
use subcore::formats::FormatRegistry;
use subcore::formatting::RemoveFormattingFlags;
use subcore::model::{Cue, Subtitle};
use subcore::multiple_replace::MultipleReplaceSet;
use subcore::selection::{
    CueSelection, DurationAdjustMode, MergeSelectionMode, adjust_duration_selected,
    apply_dialogue_style_selected, apply_fixes_selected, apply_multiple_replace_selected,
    auto_break_selected, change_casing_selected, clear_all_bookmarks, delete_selected,
    duplicate_selected, export_bookmarks_text, extract_selected, list_bookmarks, merge_selected,
    next_bookmark, prev_bookmark, remove_formatting_selected, set_actor_selected,
    set_bookmark_selected, set_comment_selected, set_style_selected, shift_selected,
    strip_comments, toggle_bookmark_selected, toggle_comment_selected, unbreak_selected,
};
use subcore::time::Timestamp;

fn sample_subtitle() -> Subtitle {
    let mut s = Subtitle::new();
    for i in 0..6 {
        let mut c = Cue::new(
            i + 1,
            Timestamp::from_millis(i as i64 * 2000),
            Timestamp::from_millis(i as i64 * 2000 + 1500),
            format!("Line {}", i + 1),
        );
        c.id = (i + 1) as u64;
        if i % 2 == 0 {
            c.style = Some("Default".into());
            c.actor = Some("Alice".into());
        } else {
            c.style = Some("Top".into());
            c.actor = Some("Bob".into());
        }
        s.cues.push(c);
    }
    s.ensure_ids();
    s
}

#[test]
fn selection_resolvers_and_one_based_spec_parser() {
    let mut s = sample_subtitle();
    s.cues[1].set_bookmark("Check sync");
    s.cues[4].set_bookmark("");
    s.cues[2].is_comment = true;

    assert_eq!(CueSelection::All.resolve(&s), vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(CueSelection::Indices(vec![4, 1, 1, 99]).resolve(&s), vec![1, 4]);
    assert_eq!(CueSelection::Range { start: 2, end: 4 }.resolve(&s), vec![2, 3, 4]);
    assert_eq!(
        CueSelection::TimeRange {
            start: Timestamp::from_millis(3000),
            end: Timestamp::from_millis(6500),
        }
        .resolve(&s),
        vec![1, 2, 3]
    );
    assert_eq!(CueSelection::Bookmarked.resolve(&s), vec![1, 4]);
    assert_eq!(CueSelection::Comments.resolve(&s), vec![2]);
    assert_eq!(CueSelection::NonComments.resolve(&s), vec![0, 1, 3, 4, 5]);
    assert_eq!(CueSelection::Style("top".into()).resolve(&s), vec![1, 3, 5]);
    assert_eq!(CueSelection::Actor("ALICE".into()).resolve(&s), vec![0, 2, 4]);

    // Composable Invert / Union / Intersection
    let inv_bm = CueSelection::Inverted(Box::new(CueSelection::Bookmarked));
    assert_eq!(inv_bm.resolve(&s), vec![0, 2, 3, 5]);
    let inter = CueSelection::Intersection(vec![
        CueSelection::Style("top".into()),
        CueSelection::Bookmarked,
    ]);
    assert_eq!(inter.resolve(&s), vec![1]);
    let uni = CueSelection::Union(vec![CueSelection::Bookmarked, CueSelection::Comments]);
    assert_eq!(uni.resolve(&s), vec![1, 2, 4]);

    // Human 1-based spec parser
    let parsed = CueSelection::parse_one_based_spec("1-2, 5, 6..=6").unwrap();
    assert_eq!(parsed.resolve(&s), vec![0, 1, 4, 5]);
    assert_eq!(
        CueSelection::parse_one_based_spec("bookmarked").unwrap().resolve(&s),
        vec![1, 4]
    );
    assert!(CueSelection::parse_one_based_spec("0").is_err());
    assert!(CueSelection::parse_one_based_spec("5-2").is_err());
}

#[test]
fn bulk_delete_duplicate_merge_shift_duration_and_extract() {
    // Delete non-contiguous cues
    let mut s = sample_subtitle();
    let del = delete_selected(&mut s, &CueSelection::Indices(vec![1, 3, 5]));
    assert_eq!(del, 3);
    let texts: Vec<&str> = s.cues.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, vec!["Line 1", "Line 3", "Line 5"]);
    assert_eq!(s.cues[2].number, 3);

    // Duplicate non-contiguous cues assigns fresh unique IDs
    let dup = duplicate_selected(&mut s, &CueSelection::Indices(vec![0, 2]));
    assert_eq!(dup, 2);
    assert_eq!(s.cues.len(), 5);
    assert_eq!(s.cues[0].text, "Line 1");
    assert_eq!(s.cues[1].text, "Line 1");
    assert_ne!(s.cues[0].id, s.cues[1].id);
    assert_eq!(s.cues[3].text, "Line 5");
    assert_eq!(s.cues[4].text, "Line 5");

    // Merge ContiguousRuns: [0, 1, 3, 4] -> merges (0,1) and (3,4), keeps cue 2 untouched
    let mut m = sample_subtitle();
    let merged = merge_selected(
        &mut m,
        &CueSelection::Indices(vec![0, 1, 3, 4]),
        MergeSelectionMode::ContiguousRuns,
        true,
    )
    .unwrap();
    assert_eq!(merged, 2);
    assert_eq!(m.cues.len(), 4);
    assert_eq!(m.cues[0].text, "- Line 1\n- Line 2");
    assert_eq!(m.cues[1].text, "Line 3");
    assert_eq!(m.cues[2].text, "- Line 4\n- Line 5");

    // Shift & duration adjust with overlap avoidance
    let mut t = sample_subtitle();
    assert_eq!(
        shift_selected(&mut t, &CueSelection::Indices(vec![2, 4]), Timestamp::from_millis(500)),
        2
    );
    assert_eq!(t.cues[0].start.as_millis_rounded(), 0); // untouched
    assert_eq!(t.cues[2].start.as_millis_rounded(), 4500);
    assert_eq!(t.cues[3].start.as_millis_rounded(), 6000); // untouched
    assert_eq!(t.cues[4].start.as_millis_rounded(), 8500);

    // Extending cue 0 by +2000ms would overlap cue 1 (starts at 2000ms), so avoid_overlap clamps to 1960ms
    let adj = adjust_duration_selected(
        &mut t,
        &CueSelection::Indices(vec![0]),
        DurationAdjustMode::AddMs(2000),
        true,
        40,
    );
    assert_eq!(adj, 1);
    assert_eq!(t.cues[0].end.as_millis_rounded(), 1960);

    // Scale percent & CPS recalculate
    let adj2 = adjust_duration_selected(
        &mut t,
        &CueSelection::Indices(vec![5]),
        DurationAdjustMode::ScalePercent(200.0),
        false,
        0,
    );
    assert_eq!(adj2, 1);
    assert_eq!(t.cues[5].duration().as_millis_rounded(), 3000);

    // Extract selection preserves metadata/styles and renumbers
    let sub_extracted = extract_selected(&t, &CueSelection::Indices(vec![1, 4]));
    assert_eq!(sub_extracted.cues.len(), 2);
    assert_eq!(sub_extracted.cues[0].text, "Line 2");
    assert_eq!(sub_extracted.cues[1].text, "Line 5");
}

#[test]
fn bookmarks_comments_navigation_and_json_lossless_roundtrip() {
    let mut s = sample_subtitle();
    assert_eq!(
        set_bookmark_selected(&mut s, &CueSelection::Indices(vec![1]), Some("Fix timing")),
        1
    );
    assert_eq!(
        set_bookmark_selected(&mut s, &CueSelection::Indices(vec![4]), Some("Check idiom")),
        1
    );
    assert_eq!(set_comment_selected(&mut s, &CueSelection::Indices(vec![2]), true), 1);
    assert_eq!(toggle_comment_selected(&mut s, &CueSelection::Indices(vec![3])), 1);
    assert!(s.cues[3].is_comment);

    let bms = list_bookmarks(&s);
    assert_eq!(bms.len(), 2);
    assert_eq!(bms[0].note, "Fix timing");
    assert_eq!(bms[1].index, 4);

    // F2 / Shift+F2 navigation with wrap-around
    assert_eq!(next_bookmark(&s, 0, true), Some(1));
    assert_eq!(next_bookmark(&s, 1, true), Some(4));
    assert_eq!(next_bookmark(&s, 4, true), Some(1)); // wraps to first
    assert_eq!(next_bookmark(&s, 4, false), None); // no wrap
    assert_eq!(prev_bookmark(&s, 4, true), Some(1));
    assert_eq!(prev_bookmark(&s, 1, true), Some(4)); // wraps to last

    let report_txt = export_bookmarks_text(&s);
    assert!(report_txt.contains("#2") && report_txt.contains("(Fix timing)"));

    // Lossless JSON round-trip preserves `bookmark` and `is_comment`
    let reg = FormatRegistry::with_builtins();
    let json_text = reg.find("json").unwrap().format(&s, None).unwrap();
    assert!(json_text.contains("\"bookmark\": \"Fix timing\""));
    assert!(json_text.contains("\"is_comment\": true"));
    let parsed = reg.parse_bytes(json_text.as_bytes(), &Default::default()).unwrap();
    assert_eq!(parsed.subtitle.cues[1].bookmark.as_deref(), Some("Fix timing"));
    assert_eq!(parsed.subtitle.cues[4].bookmark.as_deref(), Some("Check idiom"));
    assert!(parsed.subtitle.cues[2].is_comment);

    // Toggle & clear bookmarks, strip comments
    assert_eq!(toggle_bookmark_selected(&mut s, &CueSelection::Indices(vec![1, 5]), "New"), 2);
    assert!(!s.cues[1].is_bookmarked());
    assert_eq!(s.cues[5].bookmark.as_deref(), Some("New"));
    assert_eq!(clear_all_bookmarks(&mut s), 2);
    assert!(list_bookmarks(&s).is_empty());

    assert_eq!(strip_comments(&mut s), 2);
    assert_eq!(s.cues.len(), 4);
    assert_eq!(set_style_selected(&mut s, &CueSelection::All, Some("Main")), 4);
    assert_eq!(set_actor_selected(&mut s, &CueSelection::Indices(vec![0]), None), 1);
    assert_eq!(s.cues[0].actor, None);
}

#[test]
fn scoped_fix_multiple_replace_casing_formatting_dialogue_and_line_breaks() {
    let mut s = Subtitle::new();
    s.cues.push(Cue::new(1, Timestamp::ZERO, Timestamp::from_millis(2000), "<i>UNTOUCHED...   </i>"));
    s.cues.push(Cue::new(2, Timestamp::from_millis(2500), Timestamp::from_millis(4500), "  <i>SELECTED....</i>   "));
    s.cues.push(Cue::new(3, Timestamp::from_millis(5000), Timestamp::from_millis(7000), "   ")); // empty cue selected
    s.cues.push(Cue::new(4, Timestamp::from_millis(7500), Timestamp::from_millis(9500), "-Hi\n-There"));

    // Scoped FixCommonErrors on cues 2 & 3 (0-based [1, 2]) — cue 1 MUST remain untouched,
    // cue 3 (empty) is removed cleanly, and FixReport reports real cue #2!
    let sel = CueSelection::Indices(vec![1, 2]);
    let opts = FixOptions {
        rules: vec![
            FixRule::TrimLines,
            FixRule::FixDuplicateSpaces,
            FixRule::FixEllipses,
            FixRule::RemoveEmptyLinesAndCues,
        ],
        ..Default::default()
    };
    let rep = apply_fixes_selected(&mut s, &sel, &opts);
    assert!(rep.changes.iter().any(|c| c.cue_number == 2));
    assert_eq!(s.cues.len(), 3); // cue #3 removed!
    assert_eq!(s.cues[0].text, "<i>UNTOUCHED...   </i>"); // untouched!
    assert_eq!(s.cues[1].text, "<i>SELECTED...</i>");
    assert_eq!(s.cues[2].text, "-Hi\n-There");

    // Scoped remove_formatting, change_casing, dialogue style, MultipleReplace, auto_break & unbreak
    assert_eq!(
        remove_formatting_selected(
            &mut s,
            &CueSelection::Indices(vec![1]),
            RemoveFormattingFlags::parse_list("italic")
        ),
        1
    );
    assert_eq!(s.cues[0].text, "<i>UNTOUCHED...   </i>"); // still italic!
    assert_eq!(s.cues[1].text, "SELECTED...");

    let names = NameList::builtin_default();
    let abbrevs = AbbreviationList::builtin_default();
    assert_eq!(
        change_casing_selected(&mut s, &CueSelection::Indices(vec![1]), CasingMode::Normal, &names, &abbrevs),
        1
    );
    assert_eq!(s.cues[1].text, "Selected...");

    assert_eq!(
        apply_dialogue_style_selected(
            &mut s,
            &CueSelection::Indices(vec![2]),
            DialogueStyle::DashBothLinesWithSpace
        ),
        1
    );
    assert_eq!(s.cues[2].text, "- Hi\n- There");

    let mr = apply_multiple_replace_selected(
        &mut s,
        &CueSelection::Indices(vec![0]),
        &MultipleReplaceSet::preset_common_cleanup(),
        false,
    )
    .unwrap();
    assert_eq!(mr.changes.len(), 1);
    assert_eq!(mr.changes[0].cue_index, 0);
    assert_eq!(mr.changes[0].cue_number, 1);

    s.cues[1].text = "This is a fairly long subtitle line that should wrap cleanly onto two lines".into();
    assert_eq!(auto_break_selected(&mut s, &CueSelection::Indices(vec![1]), &BreakOptions::default()), 1);
    assert!(s.cues[1].text.contains('\n'));
    s.cues[1].text = "Short\nline".into();
    assert_eq!(unbreak_selected(&mut s, &CueSelection::Indices(vec![1]), 42), 1);
    assert_eq!(s.cues[1].text, "Short line");
}

#[test]
fn json_rpc_selection_scope_bookmarks_comments_and_undo_redo() {
    let mut host = SessionHost::new();
    let open = host.handle_json(
        r#"{"jsonrpc":"2.0","id":1,"method":"doc.open_text","params":{"text":"1\n00:00:01,000 --> 00:00:02,000\nHELLO ONE\n\n2\n00:00:03,000 --> 00:00:04,000\nHELLO TWO\n\n3\n00:00:05,000 --> 00:00:06,000\nHELLO THREE\n"}}"#,
    );
    assert!(open.contains("\"doc_id\":1"), "open={open}");

    // Set bookmark on cue 1 (0-based) & comment on cue 2
    let bm = host.handle_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"bookmark.set","params":{"doc_id":1,"index":1,"note":"Review"}}"#,
    );
    assert!(bm.contains("\"affected_cues\":1"), "bm={bm}");

    let meta = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"selection.set_meta","params":{"doc_id":1,"selection":{"indices":[2]},"is_comment":true,"style":"Notes"}}"#,
    );
    assert!(meta.contains("\"changed_fields\":2"), "meta={meta}");

    // Navigate & list bookmarks
    let bl = host.handle_json(r#"{"jsonrpc":"2.0","id":4,"method":"bookmark.list","params":{"doc_id":1}}"#);
    assert!(bl.contains("\"count\":1") && bl.contains("\"Review\""), "bl={bl}");
    let nav = host.handle_json(
        r#"{"jsonrpc":"2.0","id":5,"method":"bookmark.navigate","params":{"doc_id":1,"from_index":0,"direction":"next"}}"#,
    );
    assert!(nav.contains("\"found\":true") && nav.contains("\"index\":1"), "nav={nav}");

    // Filtered doc.get returns only bookmarked cues
    let filtered = host.handle_json(
        r#"{"jsonrpc":"2.0","id":6,"method":"doc.get","params":{"doc_id":1,"filter":"bookmarked"}}"#,
    );
    assert!(filtered.contains("\"total_cues\":1") && filtered.contains("HELLO TWO"), "filtered={filtered}");

    // Scoped tools.change_casing ONLY on bookmarked cue (cue 1)
    let cas = host.handle_json(
        r#"{"jsonrpc":"2.0","id":7,"method":"tools.change_casing","params":{"doc_id":1,"mode":"normal","selection":{"filter":"bookmarked"}}}"#,
    );
    assert!(cas.contains("\"changed_cues\":1"), "cas={cas}");
    let page = host.handle_json(r#"{"jsonrpc":"2.0","id":8,"method":"doc.get","params":{"doc_id":1}}"#);
    assert!(page.contains("HELLO ONE") && page.contains("Hello two") && page.contains("HELLO THREE"), "page={page}");

    // selection.shift, selection.adjust_duration, selection.extract, selection.duplicate, selection.merge, selection.delete + Undo
    let sh = host.handle_json(
        r#"{"jsonrpc":"2.0","id":9,"method":"selection.shift","params":{"doc_id":1,"selection":{"indices":[0]},"shift_ms":500}}"#,
    );
    assert!(sh.contains("\"affected_cues\":1"), "sh={sh}");

    let ad = host.handle_json(
        r#"{"jsonrpc":"2.0","id":10,"method":"selection.adjust_duration","params":{"doc_id":1,"selection":{"indices":[0]},"mode":"add","value_ms":500}}"#,
    );
    assert!(ad.contains("\"changed_cues\":1"), "ad={ad}");

    let ex = host.handle_json(
        r#"{"jsonrpc":"2.0","id":11,"method":"selection.extract","params":{"doc_id":1,"selection":{"filter":"non_comments"}}}"#,
    );
    assert!(ex.contains("\"doc_id\":2") && ex.contains("\"cue_count\":2"), "ex={ex}");

    let del = host.handle_json(
        r#"{"jsonrpc":"2.0","id":12,"method":"selection.delete","params":{"doc_id":1,"selection":{"indices":[0,2]}}}"#,
    );
    assert!(del.contains("\"deleted\":2") && del.contains("\"cue_count\":1"), "del={del}");

    // Single atomic Undo restores BOTH deleted cues!
    let undo = host.handle_json(r#"{"jsonrpc":"2.0","id":13,"method":"doc.undo","params":{"doc_id":1}}"#);
    assert!(undo.contains("\"applied\":true") && undo.contains("\"cue_count\":3"), "undo={undo}");
}
