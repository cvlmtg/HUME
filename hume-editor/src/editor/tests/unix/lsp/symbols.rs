// Document and workspace symbol pickers: `lsp/document-symbols` and
// `lsp/workspace-symbols`. Loads the real shipped `core:lsp` plugin in place
// (`RealRuntimeDirs`).
//
// Not on Windows: Scheme require strings embed OS paths; backslashes are not
// escaped in Scheme string literals (same constraint as tests/plugins.rs).

use std::path::Path;

use super::*;
use crate::editor::tests::before_save::warnings;
use hume_lsp::test_util::RequestLog;

/// Char offsets of the positions the tests jump to: (line 1, col 4) and
/// (line 2, col 0).
const FOO_CALL: usize = 12 + 4;
const CLOSING_BRACE: usize = 12 + 11;

const SOURCE: &str = "fn main() {\n    foo();\n}\n";

fn document_setup(tmp: &Path, reply: serde_json::Value) -> (Editor, RealRuntimeDirs, RequestLog) {
    setup_cursor_at_start(
        tmp,
        SOURCE,
        serde_json::json!({"documentSymbolProvider": true}),
        |b, _| {
            b.respond_to("textDocument/documentSymbol", reply);
        },
    )
}

fn workspace_setup(tmp: &Path, reply: serde_json::Value) -> (Editor, RealRuntimeDirs, RequestLog) {
    setup_cursor_at_start(
        tmp,
        SOURCE,
        serde_json::json!({"workspaceSymbolProvider": true}),
        |b, _| {
            b.respond_to("workspace/symbol", reply);
        },
    )
}

fn call_and_pump(ed: &mut Editor, command: &'static str) {
    call_counted(ed, command, Count::typed(1));
    pump_lsp(ed);
}

fn picker_rows(ed: &Editor) -> Vec<String> {
    ed.state
        .input
        .picker()
        .expect("a picker must be open")
        .window(20)
        .map(str::to_string)
        .collect()
}

fn head(ed: &Editor) -> usize {
    ed.current_view().primary().head().offset().index()
}

fn nested_reply() -> serde_json::Value {
    serde_json::json!([
        {
            "name": "main", "kind": 12,
            "range": range(0, 0, 11), "selectionRange": range(0, 3, 7),
            "children": [
                {
                    "name": "foo", "kind": 12,
                    "range": range(1, 4, 9), "selectionRange": range(1, 4, 7)
                }
            ]
        },
        {
            "name": "Bar", "kind": 23,
            "range": range(2, 0, 1), "selectionRange": range(2, 0, 1)
        }
    ])
}

#[test]
fn nested_document_symbols_list_flattened_with_their_container() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = document_setup(tmp.path(), nested_reply());

    call_and_pump(&mut ed, "lsp/document-symbols");

    insta::assert_snapshot!(picker_rows(&ed).join("\n"), @r"
    main  function
    foo  function  main
    Bar  struct
    ");
}

#[test]
fn symbol_rows_style_the_kind_and_dim_the_detail() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = document_setup(tmp.path(), nested_reply());

    call_and_pump(&mut ed, "lsp/document-symbols");
    frame(&mut ed, 60, 20);

    assert_picker_styles(
        &mut ed,
        &[
            (NO_ROW_SCOPES, &[(6, 14, "type", Some("ui.text.focus"))][..]),
            (
                NO_ROW_SCOPES,
                &[
                    (5, 13, "type", Some("ui.text.focus")),
                    (15, 19, "comment", Some("ui.text.focus")),
                ][..],
            ),
            (NO_ROW_SCOPES, &[(5, 11, "type", Some("ui.text.focus"))][..]),
        ],
    );
}

/// A name with a combining mark takes more bytes than characters: the kind
/// span starts after the name's characters.
#[test]
fn symbol_rows_place_their_spans_by_character() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = document_setup(
        tmp.path(),
        serde_json::json!([
            {
                "name": "cafe\u{301}", "kind": 12,
                "range": range(0, 0, 11), "selectionRange": range(0, 3, 7)
            }
        ]),
    );

    call_and_pump(&mut ed, "lsp/document-symbols");
    frame(&mut ed, 60, 20);

    assert_picker_styles(
        &mut ed,
        &[(NO_ROW_SCOPES, &[(7, 15, "type", Some("ui.text.focus"))][..])],
    );
}

#[test]
fn accepting_a_nested_symbol_jumps_to_its_selection_range() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = document_setup(tmp.path(), nested_reply());

    call_and_pump(&mut ed, "lsp/document-symbols");
    ed.feed_key(key_down());
    ed.settle();
    ed.feed_key(key_enter());
    pump_lsp(&mut ed);

    assert_eq!(head(&ed), FOO_CALL);
}

#[test]
fn flat_symbol_information_lists_and_jumps_by_its_own_location() {
    let tmp = tempfile::tempdir().unwrap();
    let uri = rust_rig_uri(tmp.path());
    let (mut ed, _guard, _requests) = document_setup(
        tmp.path(),
        serde_json::json!([
            {"name": "Bar", "kind": 23, "location": loc(&uri, 2, 0)},
            {"name": "main", "kind": 12, "containerName": "crate",
             "location": loc(&uri, 0, 3)}
        ]),
    );

    call_and_pump(&mut ed, "lsp/document-symbols");

    insta::assert_snapshot!(picker_rows(&ed).join("\n"), @r"
    Bar  struct
    main  function  crate
    ");

    ed.feed_key(key_enter());
    pump_lsp(&mut ed);
    assert_eq!(head(&ed), CLOSING_BRACE);
}

#[test]
fn null_optional_fields_read_as_absent() {
    let tmp = tempfile::tempdir().unwrap();
    let uri = rust_rig_uri(tmp.path());
    let (mut ed, _guard, _requests) = document_setup(
        tmp.path(),
        serde_json::json!([
            {"name": "Bar", "kind": 23, "containerName": null,
             "location": loc(&uri, 2, 0)},
            {"name": "main", "kind": 12, "children": null,
             "range": range(0, 0, 11), "selectionRange": range(0, 3, 7)}
        ]),
    );

    call_and_pump(&mut ed, "lsp/document-symbols");

    insta::assert_snapshot!(picker_rows(&ed).join("\n"), @r"
    Bar  struct
    main  function
    ");
}

#[test]
fn a_file_with_no_symbols_reports_it_and_opens_no_picker() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = document_setup(tmp.path(), serde_json::json!([]));

    call_and_pump(&mut ed, "lsp/document-symbols");

    assert!(ed.state.input.picker().is_none());
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(msg.to_lowercase().contains("no symbols"), "got {msg:?}");
}

#[test]
fn document_symbols_without_a_provider_report_unsupported() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) =
        setup_cursor_at_start(tmp.path(), SOURCE, serde_json::json!({}), |_, _| {});

    call_and_pump(&mut ed, "lsp/document-symbols");

    assert!(ed.state.input.picker().is_none());
    assert_eq!(request_count(&requests, "textDocument/documentSymbol"), 0);
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(msg.contains("not supported"), "got {msg:?}");
}

fn foo_and_main_reply(uri: &str) -> serde_json::Value {
    serde_json::json!([
        {"name": "foo", "kind": 12, "location": loc(uri, 1, 4)},
        {"name": "main", "kind": 12, "containerName": "crate",
         "location": loc(uri, 0, 3)}
    ])
}

fn type_query(ed: &mut Editor, query: &str) {
    type_chars(ed, query);
    poll_until(ed, pump_lsp, |ed| {
        ed.state.input.picker().is_some_and(|p| p.total_len() == 2)
    });
}

#[test]
fn typing_queries_the_server_and_lists_rows_with_their_position() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) =
        workspace_setup(tmp.path(), foo_and_main_reply(&rust_rig_uri(tmp.path())));

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    assert_eq!(picker_rows(&ed), Vec::<String>::new());
    type_query(&mut ed, "fo");

    let queries: Vec<_> = requests
        .borrow()
        .iter()
        .filter(|(_, method, _)| method == "workspace/symbol")
        .map(|(_, _, params)| params["query"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(queries.last().map(String::as_str), Some("fo"));

    let root = rig_root(tmp.path()).display().to_string();
    insta::assert_snapshot!(picker_rows(&ed).join("\n").replace(&root, "[root]"), @r"
    foo  function  [root]/src/main.rs:2:5
    main  function  [root]/src/main.rs:1:4
    ");
}

#[test]
fn a_symbol_inside_the_working_directory_shows_its_path_relative_to_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) =
        workspace_setup(tmp.path(), foo_and_main_reply(&rust_rig_uri(tmp.path())));
    ed.state.cwd = AbsolutePath::canonicalize(tmp.path()).unwrap();

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    type_query(&mut ed, "fo");

    insta::assert_snapshot!(picker_rows(&ed).join("\n"), @r"
    foo  function  src/main.rs:2:5
    main  function  src/main.rs:1:4
    ");
}

#[test]
fn a_failed_workspace_query_settles_the_picker_with_no_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup_cursor_at_start(
        tmp.path(),
        SOURCE,
        serde_json::json!({"workspaceSymbolProvider": true}),
        |b, _| b.fail_with("workspace/symbol", -32603, "boom"),
    );

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    ed.feed_key(key('f'));
    poll_until(&mut ed, Editor::settle, |_| {
        request_count(&requests, "workspace/symbol") == 1
    });
    poll_until(&mut ed, pump_lsp, |ed| {
        !ed.state.input.picker().unwrap().is_pending()
    });

    assert_eq!(ed.state.input.picker().unwrap().total_len(), 0);
}

#[test]
fn an_answer_for_a_deleted_query_does_not_fill_the_picker() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) =
        workspace_setup(tmp.path(), foo_and_main_reply(&rust_rig_uri(tmp.path())));

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    ed.feed_key(key('f'));
    poll_until(&mut ed, Editor::settle, |_| {
        request_count(&requests, "workspace/symbol") == 1
    });
    ed.feed_key(key_backspace());
    poll_until(&mut ed, Editor::settle, |ed| {
        !ed.state.input.picker().unwrap().is_pending()
    });
    pump_lsp(&mut ed);

    let picker = ed.state.input.picker().unwrap();
    assert_eq!(picker.total_len(), 0);
    assert!(!picker.is_pending());
}

#[test]
fn workspace_symbols_outside_the_filesystem_are_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let uri = rust_rig_uri(tmp.path());
    let (mut ed, _guard, _requests) = workspace_setup(
        tmp.path(),
        serde_json::json!([
            {"name": "String", "kind": 5,
             "location": loc("jdt://contents/String.class", 0, 0)},
            {"name": "foo", "kind": 12, "location": loc(&uri, 1, 4)}
        ]),
    );

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    ed.feed_key(key('f'));
    poll_until(&mut ed, pump_lsp, |ed| {
        ed.state.input.picker().is_some_and(|p| p.total_len() == 1)
    });

    assert!(picker_rows(&ed)[0].starts_with("foo"));
    assert_eq!(warnings(&ed), 0);
}

#[test]
fn a_workspace_symbol_without_a_range_is_left_out_and_the_picker_settles() {
    let tmp = tempfile::tempdir().unwrap();
    let uri = rust_rig_uri(tmp.path());
    let (mut ed, _guard, _requests) = workspace_setup(
        tmp.path(),
        serde_json::json!([
            {"name": "unplaced", "kind": 12, "location": {"uri": uri}},
            {"name": "foo", "kind": 12, "location": loc(&uri, 1, 4)}
        ]),
    );

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    ed.feed_key(key('f'));
    poll_until(&mut ed, pump_lsp, |ed| {
        ed.state.input.picker().is_some_and(|p| p.total_len() == 1)
    });

    assert!(picker_rows(&ed)[0].starts_with("foo"));
    assert!(!ed.state.input.picker().unwrap().is_pending());
}

#[test]
fn accepting_a_workspace_symbol_jumps_to_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) =
        workspace_setup(tmp.path(), foo_and_main_reply(&rust_rig_uri(tmp.path())));

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    type_query(&mut ed, "fo");
    ed.feed_key(key_enter());
    pump_lsp(&mut ed);

    assert_eq!(head(&ed), FOO_CALL);
}

/// The text of `src/lib.rs`, a file of the rig no buffer has open, and the
/// char offset of `foo` (line 1, col 3) in it.
const LIB: &str = "fn bar() {}\nfn foo() {}\n";
const LIB_FOO: usize = 12 + 3;

/// Workspace symbols `foo`, in `src/lib.rs`, and `main`.
fn lib_reply(tmp: &Path) -> serde_json::Value {
    serde_json::json!([
        {"name": "foo", "kind": 12,
         "location": loc(&file_uri(&rig_root(tmp).join("src/lib.rs")), 1, 3)},
        {"name": "main", "kind": 12, "location": loc(&rust_rig_uri(tmp), 0, 3)}
    ])
}

/// Accepts `foo` in the workspace symbol picker, in `src/lib.rs`.
fn accept_lib_foo(tmp: &Path) -> (Editor, RealRuntimeDirs, BufferId) {
    let (mut ed, guard, _requests) = workspace_setup(tmp, lib_reply(tmp));
    std::fs::write(rig_root(tmp).join("src/lib.rs"), LIB).unwrap();
    let main = ed.focused_buffer_id();

    call_and_pump(&mut ed, "lsp/workspace-symbols");
    type_query(&mut ed, "fo");
    ed.feed_key(key_enter());
    pump_lsp(&mut ed);
    (ed, guard, main)
}

#[test]
fn accepting_a_workspace_symbol_opens_its_file_when_no_buffer_has_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (ed, _guard, _main) = accept_lib_foo(tmp.path());

    let path = ed
        .state
        .buffers
        .get(ed.focused_buffer_id())
        .path()
        .expect("a file buffer");
    assert!(path.ends_with("src/lib.rs"), "{path:?}");
    assert_eq!(head(&ed), LIB_FOO);
}

/// The jump into another file is one jump: going back once returns to
/// where the picker opened.
#[test]
fn accepting_a_symbol_in_another_file_records_one_jump() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, main) = accept_lib_foo(tmp.path());

    call_counted(&mut ed, "jump-backward", Count::typed(1));

    assert_eq!(ed.focused_buffer_id(), main);
    assert_eq!(head(&ed), 0);
}

/// `Ctrl-s` opens the symbol in a new stacked split, at the symbol.
#[test]
fn ctrl_s_on_a_symbol_opens_a_split_at_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = document_setup(tmp.path(), nested_reply());
    frame(&mut ed, 80, 24);

    call_and_pump(&mut ed, "lsp/document-symbols");
    ed.feed_key(key_down());
    ed.settle();
    ed.feed_key(key_ctrl('s'));
    pump_lsp(&mut ed);

    assert_eq!(ed.view.shown_pane_ids().len(), 2);
    assert_eq!(head(&ed), FOO_CALL);
}

#[test]
fn workspace_symbols_without_a_provider_name_the_server_that_lacks_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) =
        setup_cursor_at_start(tmp.path(), SOURCE, serde_json::json!({}), |_, _| {});

    call_and_pump(&mut ed, "lsp/workspace-symbols");

    assert!(ed.state.input.picker().is_none());
    assert_eq!(
        ed.state.status_msg.text(),
        Some("lsp workspace symbols: workspace-symbols is not supported by rust-analyzer")
    );
}
