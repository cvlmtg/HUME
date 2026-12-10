// Edit + navigation primitives: apply-text-edits!,
// apply-workspace-edit!, goto-location!, and the workspace/applyEdit
// server-request swap.

use super::lsp_rig::{LspRig, RigSpec, file_uri};
use super::*;
use crate::editor::lsp::edits::apply_edit_request_response;
use hume_lsp::test_util::RecordingLspBackend;

/// `marked` in a file attached to a `Running` scripted server negotiated on
/// UTF-8, after handing `configure` the backend to script canned responses
/// on (called before the handshake). Negotiating the non-default encoding
/// here does not by itself prove `apply-text-edits!` consults it rather
/// than assuming UTF-16. A wire offset only diverges between the two
/// encodings on a line with a multi-byte character, so most fixtures below
/// (all ASCII) would pass identically either way. The actual proof is
/// `apply_text_edits_utf8_server_uses_byte_offsets_not_utf16_units`, whose
/// fixture is chosen specifically to make that divergence observable.
fn utf8_rig(
    tmp: &std::path::Path,
    marked: &str,
    configure: impl FnOnce(&mut RecordingLspBackend),
) -> LspRig {
    let (mut backend, _, _) = RecordingLspBackend::new();
    backend.respond_to(
        "initialize",
        serde_json::json!({"capabilities": {"positionEncoding": "utf-8"}}),
    );
    configure(&mut backend);
    LspRig::drained(tmp, RigSpec::rust(marked), backend)
}

/// One wire `TextEdit` JSON object, the shape `apply-text-edits!`
/// requires every entry to be tagged as (via a real response).
fn wire_edit(start: (u64, u64), end: (u64, u64), new_text: &str) -> serde_json::Value {
    serde_json::json!({
        "range": {
            "start": {"line": start.0, "character": start.1},
            "end": {"line": end.0, "character": end.1},
        },
        "newText": new_text,
    })
}

/// [`utf8_rig`]'s editor, with `edits` (built with [`wire_edit`]) as the
/// canned response to a `test/textEdits` request.
fn text_edits_editor(tmp: &std::path::Path, marked: &str, edits: Vec<serde_json::Value>) -> Editor {
    utf8_rig(tmp, marked, |backend| {
        backend.respond_to("test/textEdits", serde_json::Value::Array(edits));
    })
    .ed
}

/// Sends the `test/textEdits` request [`text_edits_editor`] scripted and
/// applies the response to the focused buffer via `apply-text-edits!`: the
/// one way a test can hand it a server-tagged value.
/// `expect_gen_clause` is spliced into the call verbatim (empty string to
/// omit `#:expect-generation`).
fn apply_wire_text_edits(ed: &mut Editor, tmp: &std::path::Path, expect_gen_clause: &str) {
    run(
        ed,
        tmp,
        &format!(
            r#"(define-typed-command! "go" "" (lambda (bid)
                 (lsp-request! bid "test/textEdits" (hashmap (make-default-comparator)) (lambda (err res)
                   (apply-text-edits! bid (json-list res){expect_gen_clause})))))"#
        ),
    );
    type_cmd(ed, ":go");
    ed.drain_lsp();
    ed.settle();
}

/// Stores the focused buffer's `buffer-generation` in the Scheme global
/// `snap`.
fn snap_generation(ed: &mut Editor, tmp: &std::path::Path) {
    run(
        ed,
        tmp,
        r#"(define snap #f)
           (define-typed-command! "snap" "" (lambda (bid) (set! snap (buffer-generation bid))))"#,
    );
    type_cmd(ed, ":snap");
}

// ── apply-text-edits! ───────────────────────────────────────────────────────

#[test]
fn apply_text_edits_single_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![wire_edit((0, 1), (0, 3), "XY")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "aXYdef\n");
}

#[test]
fn apply_text_edits_on_a_busy_buffer_is_refused_naming_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![wire_edit((0, 1), (0, 3), "XY")],
    );
    let bid = ed.focused_buffer_id();
    let _hold = ed.state.buffers.get_mut(bid).hold_text();
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "abcdef\n");
    let busy = format!("{} is busy: a pipe is running", ed.doc().display_name());
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.text.contains(&busy)),
        "the refusal names the buffer"
    );
}

/// A server replacing the whole document with text that has no final newline
/// leaves the buffer's structural `\n` in place.
#[test]
fn apply_text_edits_whole_document_replace_keeps_the_final_newline() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bc\ndef\n",
        vec![wire_edit((0, 0), (2, 0), "xyz")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "xyz\n");
}

/// Deleting only the final newline leaves the text as it was.
#[test]
fn apply_text_edits_deleting_the_final_newline_keeps_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bc\ndef\n",
        vec![wire_edit((1, 3), (2, 0), "")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "abc\ndef\n");
}

/// Text a server inserts after the final newline becomes a last line of its
/// own, ended by the structural `\n`.
#[test]
fn apply_text_edits_insert_after_the_final_newline_ends_with_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bc\ndef\n",
        vec![wire_edit((2, 0), (2, 0), "tail")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "abc\ndef\ntail\n");
}

/// A server can send `new_text` in its own platform's line-ending
/// convention; nothing guarantees it's `\n`-only. `apply-text-edits!` must
/// normalize it the same way every other text-insertion path does.
#[test]
fn apply_text_edits_normalizes_crlf_in_new_text() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![wire_edit((0, 1), (0, 3), "X\r\nY")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "aX\nYdef\n");
}

/// On line "aébcdef", `é` is 1 char but 2 UTF-8 bytes
/// and only 1 UTF-16 code unit, so byte offset 3 and code-unit offset 3 name
/// different characters (`b` vs `c`). A wire edit of `(0,3)-(0,4)` must
/// replace `b`, not `c`. If `apply-text-edits!` ever stopped consulting the
/// negotiated encoding and assumed UTF-16, this would silently corrupt the
/// wrong character instead of failing loudly.
#[test]
fn apply_text_edits_utf8_server_uses_byte_offsets_not_utf16_units() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>ébcdef\n",
        vec![wire_edit((0, 3), (0, 4), "X")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "aéXcdef\n");
}

#[test]
fn apply_text_edits_multiple_edits_same_line_apply_descending() {
    let tmp = tempfile::tempdir().unwrap();
    // Two edits on the same line, given out of order: must not corrupt
    // each other's offsets (the classic ascending-with-fixups bug).
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![
            wire_edit((0, 0), (0, 1), "Z"),
            wire_edit((0, 4), (0, 5), "W"),
        ],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "ZbcdWf\n");
}

/// Two inserts at the same position must land in the order
/// the `edits` array gives them (LSP spec: array order defines apply order
/// for same-position edits). A descending sort followed by a whole-`Vec`
/// `.reverse()` kept the tie in original order through the sort but then
/// flipped it via the reverse, applying them backwards.
#[test]
fn apply_text_edits_same_position_inserts_apply_in_array_order() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![
            wire_edit((0, 0), (0, 0), "1"),
            wire_edit((0, 0), (0, 0), "2"),
        ],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(
        ed.doc().text().to_string(),
        "12abcdef\n",
        "\"1\" must land before \"2\", matching the edits array's own order"
    );
}

#[test]
fn apply_text_edits_adjacent_not_overlapping_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![
            wire_edit((0, 0), (0, 2), "AA"),
            wire_edit((0, 2), (0, 4), "BB"),
        ],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "AABBef\n");
}

#[test]
fn apply_text_edits_overlapping_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![
            wire_edit((0, 0), (0, 3), "A"),
            wire_edit((0, 2), (0, 5), "B"),
        ],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(
        ed.doc().text().to_string(),
        "abcdef\n",
        "overlapping edits must reject with no partial application"
    );
}

#[test]
fn apply_text_edits_reversed_range_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![wire_edit((0, 3), (0, 0), "X")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(
        ed.doc().text().to_string(),
        "abcdef\n",
        "a reversed range (end before start) must reject cleanly, not panic on underflow"
    );
}

/// A range may end at the document end, `(line count, 0)`, but a line past
/// it names no text: the edit is refused whole instead of applied to a
/// clamped range.
#[test]
fn apply_text_edits_range_past_the_document_end_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bc\ndef\n",
        vec![wire_edit((0, 1), (3, 0), "X")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(
        ed.doc().text().to_string(),
        "abc\ndef\n",
        "a range past the document end must reject with no partial application"
    );
    assert!(
        error_log(&ed)
            .iter()
            .any(|e| e.contains("past the end of the document")),
        "the error must say why: {:?}",
        error_log(&ed)
    );
}

/// A line past `u32`, the protocol's own width, is past the document end
/// like any other line beyond it.
#[test]
fn apply_text_edits_line_past_u32_rejected_as_past_the_document_end() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bc\ndef\n",
        vec![wire_edit((0, 1), (u64::from(u32::MAX) + 1, 0), "X")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "abc\ndef\n");
    assert!(
        error_log(&ed)
            .iter()
            .any(|e| e.contains("past the end of the document")),
        "the error must say why: {:?}",
        error_log(&ed)
    );
}

/// A character past `u32` on a line that exists clamps to that line's end,
/// as any character past the line's length does.
#[test]
fn apply_text_edits_character_past_u32_clamps_to_the_line_end() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bc\ndef\n",
        vec![wire_edit((0, 1), (0, u64::from(u32::MAX) + 1), "X")],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "aX\ndef\n");
}

#[test]
fn apply_text_edits_is_one_undo_step() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![
            wire_edit((0, 0), (0, 1), "Z"),
            wire_edit((0, 5), (0, 6), "W"),
        ],
    );
    apply_wire_text_edits(&mut ed, tmp.path(), "");
    assert_eq!(ed.doc().text().to_string(), "Zbcdew\n".replace('w', "W"));

    ed.handle_key(key('u'));
    assert_eq!(
        ed.doc().text().to_string(),
        "abcdef\n",
        "a single 'u' must restore the pre-edit text: both edits are one undo step"
    );
}

/// An empty list changes nothing, so a stale generation does not refuse it.
#[test]
fn apply_text_edits_with_an_empty_list_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(tmp.path(), "-[a]>bcdef\n", vec![]);
    snap_generation(&mut ed, tmp.path());
    ed.handle_key(key('d'));
    ed.handle_key(key('u'));

    apply_wire_text_edits(&mut ed, tmp.path(), " #:expect-generation snap");
    assert_eq!(ed.doc().text().to_string(), "abcdef\n");
    assert_eq!(error_log(&ed), Vec::<String>::new());
}

/// An empty list changes nothing, so a read-only buffer does not refuse it.
#[test]
fn apply_text_edits_with_an_empty_list_changes_nothing_in_a_read_only_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_with_read_only_view("abcdef\n", "view");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (apply-text-edits! pane (list))
             (log! 'trace "applied")))"#,
    );

    type_cmd(&mut ed, ":go");

    assert_eq!(ed.doc().text().to_string(), "abcdef\n");
    assert_eq!(error_log(&ed), Vec::<String>::new());
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Trace && e.text == "applied"),
        "apply-text-edits! returned"
    );
}

#[test]
fn apply_text_edits_version_mismatch_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![wire_edit((0, 0), (0, 1), "Z")],
    );
    snap_generation(&mut ed, tmp.path());
    // Make an unrelated edit first so the buffer's generation moves past
    // what the (fictional) LSP response was computed against.
    ed.handle_key(key('i'));
    ed.handle_key(key('!'));
    ed.handle_key(key_esc());

    let before = ed.doc().text().to_string();
    apply_wire_text_edits(&mut ed, tmp.path(), " #:expect-generation snap");
    assert_eq!(
        ed.doc().text().to_string(),
        before,
        "a stale expect-generation must reject the edit"
    );
}

/// `apply-text-edits!` only accepts server-tagged wire edits (via a real
/// response). A hand-built entry (constructed directly in Scheme, never
/// crossed through a response) has no producing server to have negotiated
/// an encoding with, so it is rejected before ever reaching the host. Any
/// encoding guessed for it could be silently wrong.
#[test]
fn apply_text_edits_rejects_a_hand_built_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = utf8_rig(tmp.path(), "-[a]>bcdef\n", |_| {}).ed;
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (apply-text-edits! bid
               (list (hashmap (make-default-comparator) "range" (hashmap (make-default-comparator) "start" (hashmap (make-default-comparator) "line" 0 "character" 0)
                                       "end" (hashmap (make-default-comparator) "line" 0 "character" 1))
                      "newText" "X")))))"#,
    );
    let before = ed.doc().text().to_string();
    type_cmd(&mut ed, ":go");
    assert_eq!(
        ed.doc().text().to_string(),
        before,
        "a hand-built (untagged) edit must be rejected, not applied with a guessed encoding"
    );
}

// ── apply-workspace-edit! ────────────────────────────────────────────────────

/// [`utf8_rig`]'s editor on a one-line `x`, with `wsedit` (a
/// `WorkspaceEdit` JSON blob) as the canned response to a
/// `test/workspaceEdit` request.
fn workspace_edit_editor(tmp: &std::path::Path, wsedit: serde_json::Value) -> Editor {
    utf8_rig(tmp, "-[x]>\n", |backend| {
        backend.respond_to("test/workspaceEdit", wsedit);
    })
    .ed
}

/// Sends the `test/workspaceEdit` request [`workspace_edit_editor`]
/// scripted and applies the response via `apply-workspace-edit!`: the one
/// way a test can hand it a server-tagged value, since a hand-built hashmap
/// carries no encoding.
fn apply_wire_workspace_edit(ed: &mut Editor, tmp: &std::path::Path) {
    run(
        ed,
        tmp,
        r#"(define-typed-command! "go" "" (lambda (bid)
             (lsp-request! bid "test/workspaceEdit" (hashmap (make-default-comparator)) (lambda (err res)
               (apply-workspace-edit! bid res)))))"#,
    );
    type_cmd(ed, ":go");
    ed.drain_lsp();
    ed.settle();
}

#[test]
fn apply_workspace_edit_changes_shape() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, "abcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = workspace_edit_editor(
        tmp.path(),
        serde_json::json!({"changes": {uri.as_str(): [
            {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}},
             "newText": "XYZ"},
        ]}}),
    );
    apply_wire_workspace_edit(&mut ed, tmp.path());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "abcdef\n",
        "workspace edits must not touch disk; :wa does that"
    );
    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("file must have been opened as a buffer");
    assert_eq!(ed.state.buffers.get(bid).text().to_string(), "XYZdef\n");
}

#[test]
fn apply_workspace_edit_with_nothing_to_apply_reports_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = workspace_edit_editor(tmp.path(), serde_json::json!({"changes": {}}));
    apply_wire_workspace_edit(&mut ed, tmp.path());
    assert_eq!(ed.state.status_msg.text(), None);
}

#[test]
fn apply_workspace_edit_document_changes_shape() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, "abcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = workspace_edit_editor(
        tmp.path(),
        serde_json::json!({"documentChanges": [
            {"textDocument": {"uri": uri.as_str(), "version": null},
             "edits": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                         "newText": "Z"}]},
        ]}),
    );
    apply_wire_workspace_edit(&mut ed, tmp.path());
    let bid = ed.state.buffers.find_by_path(&canonical).unwrap();
    assert_eq!(ed.state.buffers.get(bid).text().to_string(), "Zbcdef\n");
}

/// `apply-workspace-edit!` decodes the whole edit in the *response's own*
/// tagged encoding, not the (possibly brand-new, unattached) target file's
/// (the script-entry-point counterpart to
/// `server_initiated_apply_edit_into_unopened_file_uses_the_requesting_servers_encoding`).
/// Same divergent fixture: byte offset 3 is `b`, UTF-16 code-unit offset 3
/// is `c`.
#[test]
fn apply_workspace_edit_into_unopened_file_uses_the_responses_encoding() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("new.txt");
    std::fs::write(&file, "aébcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = workspace_edit_editor(
        tmp.path(),
        serde_json::json!({"changes": {uri.as_str(): [
            {"range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 4}},
             "newText": "X"},
        ]}}),
    );
    apply_wire_workspace_edit(&mut ed, tmp.path());

    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("file must have been opened as a buffer");
    assert_eq!(
        ed.state.buffers.get(bid).text().to_string(),
        "aéXcdef\n",
        "must decode the edit in the response's own UTF-8 encoding, not guess UTF-16"
    );
}

#[test]
fn apply_workspace_edit_mixed_open_and_unopened_files() {
    let tmp = tempfile::tempdir().unwrap();
    let opened_path = tmp.path().join("opened.txt");
    let unopened_path = tmp.path().join("unopened.txt");
    std::fs::write(&opened_path, "hello\n").unwrap();
    std::fs::write(&unopened_path, "world\n").unwrap();
    let opened_canonical = AbsolutePath::canonicalize(&opened_path).unwrap();
    let unopened_canonical = AbsolutePath::canonicalize(&unopened_path).unwrap();
    let opened_uri = hume_lsp::uri::path_to_uri(&opened_canonical).unwrap();
    let unopened_uri = hume_lsp::uri::path_to_uri(&unopened_canonical).unwrap();

    let mut ed = workspace_edit_editor(
        tmp.path(),
        serde_json::json!({"changes": {
            opened_uri.as_str(): [
                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                 "newText": "H"},
            ],
            unopened_uri.as_str(): [
                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                 "newText": "W"},
            ],
        }}),
    );
    // Opened without focusing it: the request goes out from the attached
    // buffer.
    ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&opened_path))
        .expect("opened.txt opens");
    assert!(ed.state.buffers.find_by_path(&unopened_canonical).is_none());

    apply_wire_workspace_edit(&mut ed, tmp.path());

    let opened_bid = ed.state.buffers.find_by_path(&opened_canonical).unwrap();
    assert_eq!(
        ed.state.buffers.get(opened_bid).text().to_string(),
        "Hello\n"
    );
    let unopened_bid = ed
        .state
        .buffers
        .find_by_path(&unopened_canonical)
        .expect("the unopened file must have been opened as a buffer");
    assert_eq!(
        ed.state.buffers.get(unopened_bid).text().to_string(),
        "World\n"
    );
}

/// The invalid entry is a directory, not a missing path: `resolve_or_open`
/// tolerates a missing path (opens a new-file buffer, same as `:e`), so only
/// a target that can't be opened (`NewBuffer::file_or_new` only
/// tolerates `NotFound`) still triggers this abort.
#[test]
fn apply_workspace_edit_one_invalid_file_aborts_the_whole_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let ok_path = tmp.path().join("ok.txt");
    std::fs::write(&ok_path, "abcdef\n").unwrap();
    let ok_canonical = AbsolutePath::canonicalize(&ok_path).unwrap();
    let ok_uri = hume_lsp::uri::path_to_uri(&ok_canonical).unwrap();
    let invalid_dir = tmp.path().join("a_directory");
    std::fs::create_dir(&invalid_dir).unwrap();
    let invalid_uri =
        hume_lsp::uri::path_to_uri(&std::fs::canonicalize(&invalid_dir).unwrap()).unwrap();

    let mut ed = workspace_edit_editor(
        tmp.path(),
        // The invalid entry is listed FIRST: documentChanges is an ordered
        // list (unlike `changes`' hashmap), so validation reaches it before
        // ever touching the valid file.
        serde_json::json!({"documentChanges": [
            {"textDocument": {"uri": invalid_uri.as_str(), "version": null},
             "edits": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                         "newText": "Z"}]},
            {"textDocument": {"uri": ok_uri.as_str(), "version": null},
             "edits": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                         "newText": "Z"}]},
        ]}),
    );
    apply_wire_workspace_edit(&mut ed, tmp.path());

    assert_eq!(
        std::fs::read_to_string(&ok_path).unwrap(),
        "abcdef\n",
        "the valid file's on-disk content is untouched (workspace edits never touch disk anyway)"
    );
    assert!(
        ed.state.buffers.find_by_path(&ok_canonical).is_none(),
        "the valid file must not even have been opened: validation stopped at the invalid entry first"
    );
}

/// A file later in the plan with another pane's open insert session aborts
/// the whole edit before any earlier file's changeset is committed. Called
/// directly through `EditHost`, not the `apply_wire_workspace_edit`/
/// `lsp-request!` round trip: this needs no LSP server, only a second pane
/// to issue the edit from.
#[test]
fn apply_workspace_edit_conflicting_session_on_another_pane_leaves_earlier_files_untouched() {
    use hume_core::PaneHandle;
    use hume_editing::text::BufferText;
    use hume_engine::pipeline::Direction;
    use hume_scripting::host::EditWrites;

    let tmp = tempfile::tempdir().unwrap();
    let ok_path = tmp.path().join("ok.txt");
    std::fs::write(&ok_path, "abcdef\n").unwrap();
    let ok_canonical = AbsolutePath::canonicalize(&ok_path).unwrap();
    let ok_uri = hume_lsp::uri::path_to_uri(&ok_canonical).unwrap();

    let conflict_path = tmp.path().join("conflict.txt");
    std::fs::write(&conflict_path, "ghijkl\n").unwrap();
    let conflict_canonical = AbsolutePath::canonicalize(&conflict_path).unwrap();
    let conflict_uri = hume_lsp::uri::path_to_uri(&conflict_canonical).unwrap();

    let mut ed = editor_from("-[x]>\n");
    // Open conflict.txt on the focused pane and start (but don't close) an
    // Insert session on it: an open `paste_session` that must survive.
    ed.execute_typed("e", Some(conflict_path.to_str().unwrap()))
        .unwrap();
    let conflict_bid = ed.focused_buffer_id();
    ed.feed_key(key('i'));
    type_chars(&mut ed, "Z");
    assert_eq!(
        ed.state.mode(),
        Mode::Insert,
        "sanity: Insert open on conflict.txt"
    );

    // A second, unrelated pane issues the workspace edit, "remote" relative
    // to the focused pane's own open session, the same shape a `call!`
    // targeting a different pane would produce.
    let other_bid = ed.open_scratch(BufferText::from("misc\n"));
    let pid_b = ed.split_onto(other_bid, Direction::Horizontal);

    // ok.txt listed first, conflict.txt second. A check made only at commit
    // time would already have committed ok.txt by the time conflict.txt's
    // own conflict aborted the loop.
    let wsedit = serde_json::json!({"documentChanges": [
        {"textDocument": {"uri": ok_uri.as_str(), "version": null},
         "edits": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                     "newText": "Z"}]},
        {"textDocument": {"uri": conflict_uri.as_str(), "version": null},
         "edits": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                     "newText": "Z"}]},
    ]});

    let pane_b = PaneHandle::with_pane(other_bid, pid_b);
    let result = live_host!(ed).apply_workspace_edit(
        pane_b,
        &wsedit,
        hume_rope::position_encoding::PositionEncoding::Utf16,
        None,
    );
    assert!(
        result.is_err(),
        "must refuse: conflict.txt has an open session on another pane"
    );

    let ok_bid = ed
        .state
        .buffers
        .find_by_path(&ok_canonical)
        .expect("ok.txt is still opened as a side effect of planning, just never committed");
    assert_eq!(
        ed.state.buffers.get(ok_bid).text().to_string(),
        "abcdef\n",
        "ok.txt must be untouched: the conflict on conflict.txt must abort before any commit"
    );
    assert_eq!(
        ed.state.buffers.get(conflict_bid).text().to_string(),
        "Zghijkl\n",
        "conflict.txt keeps only its own still-open session's own edit, not the workspace edit"
    );
}

/// A file entry with no edits changes nothing: its file is not opened, and
/// with nothing to apply a stale generation refuses nothing.
#[test]
fn apply_workspace_edit_skips_a_file_with_no_edits() {
    use hume_core::PaneHandle;
    use hume_scripting::host::EditWrites;

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("untouched.txt");
    std::fs::write(&path, "abcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&path).unwrap();
    let wsedit = serde_json::json!({"documentChanges": [
        {"textDocument": {"uri": file_uri(&canonical), "version": 1}, "edits": []},
    ]});

    let mut ed = editor_from("-[x]>\n");
    let bid = ed.focused_buffer_id();
    let stale_gen = ed.state.buffers.get(bid).text().generation() + 1;
    let pane = PaneHandle::with_pane(bid, ed.view.focused_pane());
    let modified = live_host!(ed)
        .apply_workspace_edit(
            pane,
            &wsedit,
            hume_rope::position_encoding::PositionEncoding::Utf16,
            Some(stale_gen),
        )
        .expect("an edit with nothing to apply changes nothing");
    assert_eq!(modified, 0);
    assert!(ed.state.buffers.find_by_path(&canonical).is_none());
}

/// A busy file later in the plan aborts the whole edit before any earlier
/// file's changeset is committed.
#[test]
fn apply_workspace_edit_busy_file_leaves_earlier_files_untouched() {
    use hume_core::PaneHandle;
    use hume_scripting::host::EditWrites;

    let tmp = tempfile::tempdir().unwrap();
    let ok_path = tmp.path().join("ok.txt");
    std::fs::write(&ok_path, "abcdef\n").unwrap();
    let ok_canonical = AbsolutePath::canonicalize(&ok_path).unwrap();
    let ok_uri = file_uri(&ok_canonical);

    let busy_path = tmp.path().join("busy.txt");
    std::fs::write(&busy_path, "ghijkl\n").unwrap();
    let busy_canonical = AbsolutePath::canonicalize(&busy_path).unwrap();
    let busy_uri = file_uri(&busy_canonical);

    let mut ed = editor_from("-[x]>\n");
    ed.execute_typed("e", Some(busy_path.to_str().unwrap()))
        .unwrap();
    let busy_bid = ed.focused_buffer_id();
    let _hold = ed.state.buffers.get_mut(busy_bid).hold_text();

    let wsedit = serde_json::json!({"documentChanges": [
        {"textDocument": {"uri": ok_uri, "version": null},
         "edits": [wire_edit((0, 0), (0, 1), "Z")]},
        {"textDocument": {"uri": busy_uri, "version": null},
         "edits": [wire_edit((0, 0), (0, 1), "Z")]},
    ]});

    let pane = PaneHandle::with_pane(busy_bid, ed.view.focused_pane());
    let err = live_host!(ed)
        .apply_workspace_edit(
            pane,
            &wsedit,
            hume_rope::position_encoding::PositionEncoding::Utf16,
            None,
        )
        .expect_err("busy.txt is busy");
    assert!(err.contains("busy"), "{err}");

    let ok_bid = ed
        .state
        .buffers
        .find_by_path(&ok_canonical)
        .expect("planning opens ok.txt");
    assert_eq!(ed.state.buffers.get(ok_bid).text().to_string(), "abcdef\n");
    assert_eq!(
        ed.state.buffers.get(busy_bid).text().to_string(),
        "ghijkl\n"
    );
}

/// Two `documentChanges` entries for the same file (the spec
/// doesn't forbid it; server-controlled input) must be rejected, not build
/// a second changeset against text the first entry's already assumes and
/// panic in `commit_changeset`'s `cs.apply(&text).expect(...)`.
#[test]
fn apply_workspace_edit_duplicate_entry_for_the_same_file_is_rejected_not_a_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, "abcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = workspace_edit_editor(
        tmp.path(),
        serde_json::json!({"documentChanges": [
            {"textDocument": {"uri": uri.as_str(), "version": null},
             "edits": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                         "newText": "X"}]},
            {"textDocument": {"uri": uri.as_str(), "version": null},
             "edits": [{"range": {"start": {"line": 0, "character": 1}, "end": {"line": 0, "character": 2}},
                         "newText": "Y"}]},
        ]}),
    );
    apply_wire_workspace_edit(&mut ed, tmp.path()); // must not panic

    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("the first entry opens the file before the duplicate is detected");
    assert_eq!(
        ed.state.buffers.get(bid).text().to_string(),
        "abcdef\n",
        "a rejected edit must leave the buffer untouched, no partial apply"
    );
}

// ── goto-location! ───────────────────────────────────────────────────────────

#[test]
fn goto_location_pane_target_takes_a_char_offset() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let bid = ed.focused_buffer_id();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target bid 'char-offset 3))))"#,
    );
    let before = state(&ed);
    type_cmd(&mut ed, ":go");
    assert_ne!(state(&ed), before);
    assert_eq!(ed.current_view().primary().head().offset(), co(3));

    // A jump entry was pushed: Ctrl-o must return to the origin.
    ed.handle_key(key_ctrl('o'));
    assert_eq!(state(&ed), before);
    let _ = bid;
}

/// `goto-location!` to the position the cursor is already on is a no-op and
/// must not truncate forward jump-list history.
#[test]
fn goto_location_noop_does_not_clobber_forward_history() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target bid 'char-offset 0))))"#,
    );

    // `%`: jump-flagged, moves elsewhere, records a jump.
    ed.handle_key(key('%'));
    let after_percent = state(&ed);

    // Jump backward to the original head-0 position.
    ed.handle_key(key_ctrl('o'));
    let back_at_start = state(&ed);
    assert_ne!(back_at_start, after_percent);
    assert_eq!(ed.current_view().primary().head().offset(), co(0));

    // `:go` targets char 0 (already there): a no-op.
    type_cmd(&mut ed, ":go");
    assert_eq!(
        state(&ed),
        back_at_start,
        ":go to the current position must not move"
    );

    // Forward history (the jump from `%`) must still be there.
    ed.handle_key(key_ctrl('i'));
    assert_eq!(
        state(&ed),
        after_percent,
        "a no-op goto-location! must not have truncated forward jump-list history"
    );
}

#[test]
fn goto_location_other_open_buffer_by_path_string() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("other.txt");
    std::fs::write(&file, "xyz\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();

    let mut ed = editor_from("-[a]>bcdef\n");
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    let other_bid = ed.state.buffers.find_by_path(&canonical).unwrap();
    // `:e` recorded a jump. Jump back to the original scratch buffer, so
    // goto has to switch panes to reach the already-open "other.txt" buffer.
    ed.handle_key(key_ctrl('o'));
    assert_ne!(ed.focused_buffer_id(), other_bid);

    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (bid)
                 (goto-location! bid (hashmap (make-default-comparator) 'target {:?} 'line 0 'char-col 1))))"#,
            file.to_str().unwrap()
        ),
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.focused_buffer_id(), other_bid);
    assert_eq!(ed.current_view().primary().head().offset(), co(1));
}

#[test]
fn goto_location_unopened_path_opens_it() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("fresh.txt");
    std::fs::write(&file, "hello\n").unwrap();

    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (bid)
                 (goto-location! bid (hashmap (make-default-comparator) 'target {:?} 'line 0 'char-col 2))))"#,
            file.to_str().unwrap()
        ),
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.doc().text().to_string(), "hello\n");
    assert_eq!(ed.current_view().primary().head().offset(), co(2));
}

/// The offset at the buffer's end follows the final line break: the jump
/// lands on the last character, the structural newline.
#[test]
fn goto_location_pane_offset_at_the_buffer_end_lands_on_the_last_char() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target bid 'char-offset 7))))"#,
    );
    type_cmd(&mut ed, ":go");
    let len_chars = ed.doc().text().end();
    let head = ed.current_view().primary().head().offset();
    assert!(
        head < len_chars,
        "head must satisfy head < len_chars(): got head={head:?}, len_chars={len_chars:?}"
    );
    assert_eq!(head, len_chars.shift(-1));
}

/// A pane target's char offset inside a character lands on the character's
/// start, for a combining sequence and for a ZWJ emoji sequence.
#[test]
fn goto_location_pane_offset_inside_a_character_lands_on_its_start() {
    let tmp = tempfile::tempdir().unwrap();
    // "ae\u{301}x\n": `e` + U+0301 is chars 1..3.
    let mut ed = editor_from("-[a]>e\u{301}x\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target bid 'char-offset 2))))"#,
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.current_view().primary().head().offset(), co(1));

    let tmp = tempfile::tempdir().unwrap();
    // "a" + man + ZWJ + woman + "x\n": the sequence is chars 1..4.
    let mut ed = editor_from("-[a]>\u{1F468}\u{200D}\u{1F469}x\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target bid 'char-offset 3))))"#,
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.current_view().primary().head().offset(), co(1));
}

/// A char offset past the buffer's end was computed wrongly by the script:
/// the call raises and nothing moves.
#[test]
fn goto_location_pane_offset_past_the_end_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target bid 'char-offset 8))))"#,
    );
    let before = state(&ed);
    type_cmd(&mut ed, ":go");
    assert_eq!(state(&ed), before);
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("goto-location!") && log.contains("past the end of the buffer"),
        "got: {log:?}"
    );
}

/// A path target whose line is past the file's last line names a place that
/// does not exist: the call answers `#f`, nothing moves, and the file it had
/// to open for the check is not left behind.
#[test]
fn goto_location_path_target_past_the_last_line_answers_false() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("short.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let target = script_path(&file);
    let answer = log_probe(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(text-of (goto-location! bid (hashmap (make-default-comparator) 'target {target} 'line 2 'char-col 0)))"#
        ),
    );
    assert_eq!(answer, "#f");
    assert!(
        ed.state.buffers.find_by_path(&canonical).is_none(),
        "the file opened for the check must be closed again"
    );
    assert_eq!(ed.doc().text().to_string(), "abcdef\n", "no jump happened");
}

/// An existing line answers the pane, now showing the file, and a file
/// already open stays open when the answer is `#f`.
#[test]
fn goto_location_answers_the_pane_after_a_jump_and_keeps_an_open_buffer_on_false() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("other.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    let other = ed.state.buffers.find_by_path(&canonical).unwrap();
    ed.handle_key(key_ctrl('o'));
    let target = script_path(&file);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "missing" "" (lambda (bid)
                 (log! 'info (text-of (goto-location! bid (hashmap (make-default-comparator) 'target {target} 'line 5 'char-col 0))))))
               (define-typed-command! "hit" "" (lambda (bid)
                 (log! 'info (buffer-name (goto-location! bid (hashmap (make-default-comparator) 'target {target} 'line 1 'char-col 1))))))"#
        ),
    );

    type_cmd(&mut ed, ":missing");
    assert_eq!(ed.state.status_msg.text(), Some("#f"));
    assert_eq!(
        ed.state.buffers.find_by_path(&canonical),
        Some(other),
        "a buffer that was already open is not closed"
    );

    type_cmd(&mut ed, ":hit");
    assert_eq!(ed.state.status_msg.text(), Some("other.txt"));
    assert_eq!(ed.focused_buffer_id(), other);
}

/// `goto_location` must center the jump the same way `zz` does (by display
/// line, via `scroll::scroll_cursor_to_display_line`), not by re-deriving a
/// buffer-line-based centering of its own. The two only agree when nothing
/// wraps; under wrap they diverge, and a hand-rolled line-based centering
/// leaves `top()`'s slot untouched entirely (`Viewport::top_at`'s own
/// doc names this exact call site as why a stale write must self-heal on
/// the next read).
#[test]
fn goto_location_centers_by_display_line_not_buffer_line_under_wrap() {
    // Each line is 25 'x's, wrapped at width 10 into three display lines:
    // 10 + 10 + 5, the last one short of the wrap width so it doesn't also
    // trigger the trailing '\n' sentinel's own wrap onto a further display
    // line (`format_buffer_line`'s end-of-line sentinel handling). A jump
    // deep into the file makes buffer-line and display-line centering
    // diverge sharply: line-based would center on line 20 directly;
    // display-line must center on line 20's own first display line, three
    // times as far down.
    let content: String = (0..30).map(|_| format!("{}\n", "x".repeat(25))).collect();
    let text = hume_editing::text::BufferText::from(content.as_str());
    let sels = sels_at(&text, &[(0, 0)], 0);
    let mut ed = Editor::for_testing_with(test_fixtures::testing::state(text, sels));
    let pid = ed.view.focused_pane();
    ed.execute_typed("set", Some("pane wrap-mode=soft:10"))
        .unwrap();
    ed.resize_terminal(80, 11);

    let tmp = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target bid 'char-offset 520))))"#,
    );
    type_cmd(&mut ed, ":go");

    let cursor_char = ed.current_view().primary().head();
    let size = ed.pane_size(pid);
    let layout_key = ed.state.layout_key(&ed.view, pid, size);
    let Editor { state, view, .. } = &mut ed;
    let (mut dlm, viewport) = crate::editor::frame::settled_pane_view(
        &state.buffers,
        &mut state.panes.entries,
        &mut view.panes,
        pid,
        &layout_key,
    );
    let top = viewport.top();
    let cursor_pos = dlm.locate_display_line(cursor_char);
    assert_eq!(
        dlm.distance(top, cursor_pos, 20),
        Some(5),
        "the cursor must land exactly height/2 (5) display lines below the new top"
    );
}

/// A directory target can't be opened (`NewBuffer::file_or_new`
/// only tolerates `NotFound`, not `IsADirectory`). A plain missing path
/// would not do here: `resolve_or_open` shares `:e`'s tolerance for those
/// (see `goto_missing_path_opens_new_file_buffer` below).
#[test]
fn goto_location_directory_target_errors_with_no_jump_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let dir_target = script_path(tmp.path());
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target {dir_target} 'line 0 'char-col 0))))"#
        ),
    );
    let before = state(&ed);
    type_cmd(&mut ed, ":go");
    assert_eq!(state(&ed), before, "a failed goto must not move the cursor");

    // No jump entry means Ctrl-o has nothing to do: state stays put.
    ed.handle_key(key_ctrl('o'));
    assert_eq!(state(&ed), before);
}

/// `(goto-location! loc)`'s wire shape decodes `loc`'s position in the
/// response's own tagged encoding. Same divergent fixture as
/// `apply_text_edits_utf8_server_uses_byte_offsets_not_utf16_units`: on
/// "aébcdef", byte offset 3 is `b`, UTF-16 code-unit offset 3 is `c`.
#[test]
fn goto_location_wire_shape_decodes_with_the_responses_encoding() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("target.txt");
    std::fs::write(&file, "aébcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = utf8_rig(tmp.path(), "-[a]>bcdef\n", |backend| {
        backend.respond_to(
            "test/gotoTarget",
            serde_json::json!({
                "uri": uri.as_str(),
                "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 3}},
            }),
        );
    })
    .ed;
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (lsp-request! bid "test/gotoTarget" (hashmap (make-default-comparator)) (lambda (err res)
               (goto-location! bid res)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.drain_lsp();
    ed.settle();

    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("goto-location! must have opened the target file");
    assert_eq!(ed.focused_buffer_id(), bid);
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(2),
        "byte offset 3 on \"aébcdef\" names char index 2 ('b'); a UTF-16 guess would land on \
         char index 3 ('c') instead"
    );
}

/// A location that cannot be decoded raises with the builtin's name once.
#[test]
fn goto_location_names_itself_once_in_a_decode_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = utf8_rig(tmp.path(), "-[a]>bcdef\n", |backend| {
        backend.respond_to(
            "test/gotoTarget",
            serde_json::json!({
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
            }),
        );
    })
    .ed;
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (lsp-request! bid "test/gotoTarget" (hashmap (make-default-comparator)) (lambda (err res)
               (goto-location! bid res)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.drain_lsp();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(log.contains("missing uri"), "got: {log:?}");
    assert_eq!(
        log.matches("goto-location!").count(),
        1,
        "the builtin's name appears once: {log:?}"
    );
}

/// A wire location whose line is past the file's last line names a place
/// that does not exist: `goto-location!` answers `#f` and the file it opened
/// to find out is closed again.
#[test]
fn goto_location_wire_shape_past_the_last_line_answers_false() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("target.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = utf8_rig(tmp.path(), "-[a]>bcdef\n", |backend| {
        backend.respond_to(
            "test/gotoTarget",
            serde_json::json!({
                "uri": uri.as_str(),
                "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 0}},
            }),
        );
    })
    .ed;
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (lsp-request! bid "test/gotoTarget" (hashmap (make-default-comparator)) (lambda (err res)
               (log! 'info (text-of (goto-location! bid res)))))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.drain_lsp();
    ed.settle();

    assert_eq!(ed.state.status_msg.text(), Some("#f"));
    assert!(ed.state.buffers.find_by_path(&canonical).is_none());
    assert_eq!(ed.doc().text().to_string(), "abcdef\n");
}

/// `goto-location!` with a path target, a `'line` and a `'char-col`, on a path that doesn't exist yet
/// must open a new-file buffer and jump to it, the same tolerance `:e` has:
/// both go through `lifecycle::open_or_dedup_and_notify` and its
/// `NewBuffer::file_or_new` chokepoint.
#[test]
fn goto_missing_path_opens_new_file_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let target = tmp.path().join("not-yet-created.txt");
    let target_str = script_path(&target);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target {target_str} 'line 0 'char-col 0))))"#
        ),
    );
    let start_bid = ed.focused_buffer_id();

    type_cmd(&mut ed, ":go");

    assert_ne!(
        ed.focused_buffer_id(),
        start_bid,
        "goto must have switched to the new-file buffer"
    );
    assert!(ed.doc().is_new_file());
}

/// A script's path is a file name, not shell input: a `$HOME` in it names
/// the file called `$HOME`.
#[test]
fn goto_path_takes_a_variable_sigil_literally() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let target = tmp.path().join("$HOME");
    std::fs::write(&target, "found\n").unwrap();
    let target_str = script_path(&target);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (bid)
             (goto-location! bid (hashmap (make-default-comparator) 'target {target_str} 'line 0 'char-col 0))))"#
        ),
    );

    type_cmd(&mut ed, ":go");

    assert_eq!(ed.doc().text().to_string(), "found\n");
}

// ── workspace/applyEdit server-request swap ──────────────────────────────────

/// A server-initiated `workspace/applyEdit` into a file this edit is
/// opening for the *first time* must still decode positions in the
/// requesting server's own negotiated encoding. The new buffer has no
/// attached server yet (`detect_pending_languages` only runs after this
/// returns), so resolving the encoding from the *target* buffer instead of
/// the *requesting server* would silently fall back to UTF-16 and corrupt
/// any non-ASCII line. Same fixture divergence as
/// `apply_text_edits_utf8_server_uses_byte_offsets_not_utf16_units`: byte
/// offset 3 is `b` (`a`, then `é`'s 2 bytes, then `b`), but UTF-16 code-unit
/// offset 3 is `c` (`é` is one code unit).
#[test]
fn server_initiated_apply_edit_into_unopened_file_uses_the_requesting_servers_encoding() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("new.txt");
    std::fs::write(&file, "aébcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let rig = utf8_rig(tmp.path(), "-[x]>\n", |_| {});
    let sid = rig.sid("rust-analyzer");
    let mut ed = rig.ed;
    let params = serde_json::json!({
        "edit": {
            "changes": {
                uri.as_str(): [{
                    "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 4}},
                    "newText": "X",
                }]
            }
        }
    });
    let result = apply_edit_request_response(&mut ed.state, &mut ed.view, &params, sid).unwrap();
    assert_eq!(result["applied"], serde_json::json!(true));

    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("workspace/applyEdit must have opened the file as a buffer");
    assert_eq!(
        ed.state.buffers.get(bid).text().to_string(),
        "aéXcdef\n",
        "must decode the edit in the requesting server's UTF-8 encoding, not guess UTF-16"
    );
}

#[test]
fn server_initiated_apply_edit_applies_answers_true_and_reports_the_buffer_count() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("srv.txt");
    std::fs::write(&file, "abcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let rig = utf8_rig(tmp.path(), "-[x]>\n", |_| {});
    let sid = rig.sid("rust-analyzer");
    let mut ed = rig.ed;
    let params = serde_json::json!({
        "edit": {
            "changes": {
                uri.as_str(): [wire_edit((0, 0), (0, 3), "XYZ")]
            }
        }
    });
    let result = apply_edit_request_response(&mut ed.state, &mut ed.view, &params, sid).unwrap();
    assert_eq!(result["applied"], serde_json::json!(true));
    insta::assert_snapshot!(status(&ed), @"1 buffer modified — :wa writes all");

    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("workspace/applyEdit must have opened the file as a buffer");
    assert_eq!(ed.state.buffers.get(bid).text().to_string(), "XYZdef\n");
}

/// A server's edit whose one file has no edits applies, reports nothing, and
/// never opens that file.
#[test]
fn server_initiated_apply_edit_with_nothing_to_apply_reports_nothing_and_opens_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("untouched.txt");
    std::fs::write(&file, "abcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let rig = utf8_rig(tmp.path(), "-[x]>\n", |_| {});
    let sid = rig.sid("rust-analyzer");
    let mut ed = rig.ed;
    let params = serde_json::json!({
        "edit": {
            "changes": {
                uri.as_str(): []
            }
        }
    });
    let status_before = ed.state.status_msg.clone();
    let result = apply_edit_request_response(&mut ed.state, &mut ed.view, &params, sid).unwrap();
    assert_eq!(result["applied"], serde_json::json!(true));
    assert_eq!(ed.state.status_msg, status_before);
    assert!(
        ed.state.buffers.find_by_path(&canonical).is_none(),
        "a file with no edits must not be opened"
    );
}

/// `workspace/applyEdit` opens files via `lsp::edits::resolve_or_open` →
/// `buffer::lifecycle::open_or_dedup_and_notify`, which can't detect language
/// inline (see that function's doc); it queues the buffer onto
/// `EditorState.pending_language_detection`. Nothing on this path (a
/// server-initiated request answered from `drain_lsp`) reaches
/// `apply_script_effects`, so the opened buffer's language comes from the
/// next `settle`.
#[test]
fn server_initiated_apply_edit_detects_language_of_newly_opened_file() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("new.rs");
    std::fs::write(&file, "fn helper() {}\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let rig = utf8_rig(tmp.path(), "-[x]>\n", |_| {});
    let sid = rig.sid("rust-analyzer");
    let mut ed = rig.ed;

    let params = serde_json::json!({
        "edit": {
            "changes": {
                uri.as_str(): [{
                    "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                    "newText": "",
                }]
            }
        }
    });
    let result = apply_edit_request_response(&mut ed.state, &mut ed.view, &params, sid).unwrap();
    assert_eq!(result["applied"], serde_json::json!(true));
    ed.settle();

    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("workspace/applyEdit must have opened the file as a buffer");
    assert_eq!(
        ed.state.buffers.get(bid).language,
        ed.state.config.languages.id_of("rust"),
        "workspace/applyEdit must detect the newly-opened file's language"
    );
}

#[test]
fn server_initiated_apply_edit_answers_false_with_a_reason_on_bad_uri() {
    let tmp = tempfile::tempdir().unwrap();
    let rig = utf8_rig(tmp.path(), "-[x]>\n", |_| {});
    let sid = rig.sid("rust-analyzer");
    let mut ed = rig.ed;
    let params = serde_json::json!({
        "edit": { "changes": { "not-a-uri": [wire_edit((0, 0), (0, 0), "x")] } }
    });
    let result = apply_edit_request_response(&mut ed.state, &mut ed.view, &params, sid).unwrap();
    assert_eq!(result["applied"], serde_json::json!(false));
    assert!(result["failureReason"].is_string());
}

// ── apply-text-edits! on a value with no pane ───────────────────────────────

/// Defines `:go`, which sends `test/textEdits` and applies the response
/// through the buffer a pane shows, as `(buffers)` lists it: a value that
/// names a buffer and no pane.
fn define_go_without_a_pane(ed: &mut Editor, tmp: &std::path::Path) {
    run(
        ed,
        tmp,
        r#"(define (shown-buffer)
             (car (filter (lambda (b) (pair? (buffer-panes b))) (buffers))))
           (define-typed-command! "go" "" (lambda (bid)
             (lsp-request! bid "test/textEdits" (hashmap (make-default-comparator)) (lambda (err res)
               (apply-text-edits! (shown-buffer) (json-list res))))))"#,
    );
}

fn apply_wire_text_edits_without_a_pane(ed: &mut Editor, tmp: &std::path::Path) {
    define_go_without_a_pane(ed, tmp);
    type_cmd(ed, ":go");
    ed.drain_lsp();
    ed.settle();
}

#[test]
fn apply_text_edits_without_a_pane_edits_the_buffer_and_carries_the_pane_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "ab-[c]>def\n",
        vec![wire_edit((0, 0), (0, 0), "ZZ")],
    );

    apply_wire_text_edits_without_a_pane(&mut ed, tmp.path());

    assert_eq!(ed.doc().text().to_string(), "ZZabcdef\n");
    assert_eq!(ed.current_view().primary().head().offset(), co(4));
}

#[test]
fn undo_after_an_edit_without_a_pane_restores_the_text_with_the_cursor_on_the_first_change() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "ab-[c]>def\n",
        vec![wire_edit((0, 1), (0, 2), "Y")],
    );
    apply_wire_text_edits_without_a_pane(&mut ed, tmp.path());
    assert_eq!(ed.doc().text().to_string(), "aYcdef\n");

    ed.handle_key(key('u'));

    assert_eq!(ed.doc().text().to_string(), "abcdef\n");
    assert_eq!(ed.current_view().primary().head().offset(), co(1));
}

#[test]
fn apply_text_edits_without_a_pane_is_refused_while_a_session_is_open() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![wire_edit((0, 0), (0, 0), "ZZ")],
    );
    define_go_without_a_pane(&mut ed, tmp.path());
    type_cmd(&mut ed, ":go");
    ed.handle_key(key('i'));

    ed.drain_lsp();
    ed.settle();

    assert_eq!(ed.doc().text().to_string(), "abcdef\n");
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error && e.text.contains("insert/paste session")),
        "the refusal must be reported"
    );
}

// ── edits whose reply lands after the pane switched buffers ──────────────────

/// Runs `:go`, then moves the focused pane to another buffer before the
/// server's reply is drained. Returns the buffer the pane showed when `:go`
/// ran.
fn switch_pane_before_reply(ed: &mut Editor) -> BufferId {
    type_cmd(ed, ":go");
    let requested = ed.focused_buffer_id();
    let (other, _other_path) = file_buffer("other\n");
    let other_bid = ed.open_buffer(other);
    let pid = ed.view.focused_pane();
    crate::editor::focus::switch_pane_to_buffer(&mut ed.state, &mut ed.view, pid, other_bid);
    ed.drain_lsp();
    ed.settle();
    requested
}

fn workspace_edit_of(file: &std::path::Path, new_text: &str) -> serde_json::Value {
    let canonical = AbsolutePath::canonicalize(file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();
    serde_json::json!({"changes": {uri.as_str(): [
        {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}},
         "newText": new_text},
    ]}})
}

#[test]
fn apply_workspace_edit_after_the_pane_switches_buffers_applies() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, "abcdef\n").unwrap();
    let mut ed = workspace_edit_editor(tmp.path(), workspace_edit_of(&file, "XYZ"));
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (let ((gen (buffer-generation bid)))
               (lsp-request! bid "test/workspaceEdit" (hashmap (make-default-comparator)) (lambda (err res)
                 (apply-workspace-edit! bid res #:expect-generation gen))))))"#,
    );

    switch_pane_before_reply(&mut ed);

    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let bid = ed.state.buffers.find_by_path(&canonical).unwrap();
    assert_eq!(ed.state.buffers.get(bid).text().to_string(), "XYZdef\n");
    assert_eq!(error_log(&ed), Vec::<String>::new());
}

#[test]
fn workspace_edit_to_a_file_the_pane_does_not_show_seeds_no_pane_state() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, "abcdef\n").unwrap();
    let mut ed = workspace_edit_editor(tmp.path(), workspace_edit_of(&file, "XYZ"));
    apply_wire_workspace_edit(&mut ed, tmp.path());

    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let bid = ed.state.buffers.find_by_path(&canonical).unwrap();
    let pid = ed.view.focused_pane();
    assert_eq!(ed.state.buffers.get(bid).text().to_string(), "XYZdef\n");
    assert!(
        ed.state
            .panes
            .entries
            .get(pid)
            .unwrap()
            .buffer(bid)
            .is_none(),
        "an edit to a buffer the pane does not show must not give the pane a selection entry for it"
    );
}

#[test]
fn apply_text_edits_through_a_pane_that_switched_buffers_edits_its_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = text_edits_editor(
        tmp.path(),
        "-[a]>bcdef\n",
        vec![wire_edit((0, 0), (0, 0), "ZZ")],
    );
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (bid)
             (let ((gen (buffer-generation bid)))
               (lsp-request! bid "test/textEdits" (hashmap (make-default-comparator)) (lambda (err res)
                 (apply-text-edits! bid (json-list res) #:expect-generation gen))))))"#,
    );

    let requested = switch_pane_before_reply(&mut ed);

    assert_eq!(
        ed.state.buffers.get(requested).text().to_string(),
        "ZZabcdef\n"
    );
    assert_eq!(error_log(&ed), Vec::<String>::new());
}
