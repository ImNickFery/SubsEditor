//! Integration tests for the JSON-RPC 2.0 UI bridge (`SessionHost`).

use subcore::bridge::{SessionHost, handle_stateless_json};

#[test]
fn rpc_meta_and_error_handling() {
    let info = handle_stateless_json(r#"{"jsonrpc":"2.0","id":1,"method":"engine.info"}"#);
    assert!(info.contains("\"protocol\":\"jsonrpc-2.0\""));
    assert!(info.contains("\"format_count\":28"));
    assert!(info.contains("\"fix_rule_count\":42"));

    let bad_json = handle_stateless_json("{not valid");
    assert!(bad_json.contains("-32700"));

    let unknown = handle_stateless_json(r#"{"jsonrpc":"2.0","id":2,"method":"nope.xyz"}"#);
    assert!(unknown.contains("-32601"));
}

#[test]
fn rpc_full_editor_lifecycle_with_undo_redo_fix_qc_sync_and_pagination() {
    let mut host = SessionHost::new();

    // 1. Open SRT document
    let open = host.handle_json(
        r#"{"jsonrpc":"2.0","id":1,"method":"doc.open_text","params":{"text":"1\n00:00:01,000 --> 00:00:03,000\nHello ,world ..\n\n2\n00:00:04,000 --> 00:00:06,000\nSecond line here\n"}}"#,
    );
    assert!(open.contains("\"doc_id\":1"));
    assert!(open.contains("\"format_id\":\"srt\""));
    assert!(open.contains("\"cue_count\":2"));

    // 2. Paginated read
    let page = host.handle_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"doc.get","params":{"doc_id":1,"offset":1,"limit":1}}"#,
    );
    assert!(page.contains("\"total_cues\":2"));
    assert!(page.contains("Second line here"));
    assert!(!page.contains("Hello ,world"));

    // 3. Dry-run fix preview does NOT mutate
    let preview = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"fix.preview","params":{"doc_id":1,"rules":["ellipses","punctuation-spaces"]}}"#,
    );
    assert!(preview.contains("\"dry_run\":true"));
    assert!(!preview.contains("\"total_changes\":0"));
    let still_dirty = host.handle_json(r#"{"jsonrpc":"2.0","id":4,"method":"doc.list"}"#);
    assert!(still_dirty.contains("\"dirty\":false"));

    // 4. Apply fix -> mutate + undo checkpoint
    let apply = host.handle_json(
        r#"{"jsonrpc":"2.0","id":5,"method":"fix.apply","params":{"doc_id":1,"rules":["ellipses","punctuation-spaces"]}}"#,
    );
    assert!(apply.contains("\"dry_run\":false"));
    assert!(apply.contains("Hello, world..."));

    // 5. Undo restores original text, Redo reapplies
    let undo = host.handle_json(r#"{"jsonrpc":"2.0","id":6,"method":"doc.undo","params":{"doc_id":1}}"#);
    assert!(undo.contains("\"applied\":true"));
    assert!(undo.contains("\"can_redo\":true"));
    let after_undo = host.handle_json(r#"{"jsonrpc":"2.0","id":7,"method":"doc.get","params":{"doc_id":1}}"#);
    assert!(after_undo.contains("Hello ,world .."));

    let redo = host.handle_json(r#"{"jsonrpc":"2.0","id":8,"method":"doc.redo","params":{"doc_id":1}}"#);
    assert!(redo.contains("\"applied\":true"));

    // 6. Cue update, split, merge
    let upd = host.handle_json(
        r#"{"jsonrpc":"2.0","id":9,"method":"cue.update","params":{"doc_id":1,"index":0,"text":"First part\nSecond part"}}"#,
    );
    assert!(upd.contains("First part\\nSecond part"));

    let split = host.handle_json(r#"{"jsonrpc":"2.0","id":10,"method":"cue.split","params":{"doc_id":1,"index":0}}"#);
    assert!(split.contains("\"cue_count\":3"));

    let merge = host.handle_json(
        r#"{"jsonrpc":"2.0","id":11,"method":"cue.merge","params":{"doc_id":1,"index":0,"as_dialogue":true}}"#,
    );
    assert!(merge.contains("\"cue_count\":2"));

    // 7. Shift sync + search/replace + QC + export as WebVTT
    let shift = host.handle_json(
        r#"{"jsonrpc":"2.0","id":12,"method":"sync.shift","params":{"doc_id":1,"shift_ms":500}}"#,
    );
    assert!(shift.contains("\"shifted_ms\":500"));

    let linear = host.handle_json(
        r#"{"jsonrpc":"2.0","id":13,"method":"sync.linear","params":{"doc_id":1,"points":[{"old_ms":1500,"new_ms":2000},{"old_ms":6500,"new_ms":7000}]}}"#,
    );
    assert!(linear.contains("\"points_used\":2"));

    let found = host.handle_json(
        r#"{"jsonrpc":"2.0","id":14,"method":"search.find","params":{"doc_id":1,"query":"Second line"}}"#,
    );
    assert!(found.contains("\"count\":1"));

    let rep = host.handle_json(
        r#"{"jsonrpc":"2.0","id":15,"method":"search.replace","params":{"doc_id":1,"query":"Second line","replacement":"Updated line"}}"#,
    );
    assert!(rep.contains("\"replaced\":1"));

    let qc = host.handle_json(
        r#"{"jsonrpc":"2.0","id":16,"method":"qc.check","params":{"doc_id":1,"profile":"netflix-en"}}"#,
    );
    assert!(qc.contains("\"profile\":\"Netflix EN\""));

    let saved = host.handle_json(
        r#"{"jsonrpc":"2.0","id":17,"method":"doc.save_text","params":{"doc_id":1,"format":"vtt"}}"#,
    );
    assert!(saved.contains("WEBVTT"));
    assert!(saved.contains("Updated line here"));

    // 8. Close document
    let closed = host.handle_json(r#"{"jsonrpc":"2.0","id":18,"method":"doc.close","params":{"doc_id":1}}"#);
    assert!(closed.contains("\"closed\":true"));
    assert_eq!(host.open_count(), 0);
}
