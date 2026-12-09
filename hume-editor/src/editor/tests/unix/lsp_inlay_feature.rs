// Inlay hints: debounced textDocument/inlayHint on viewport change and on a
// server's refresh request, composing `lsp-request!`, `lsp-capabilities`,
// debounce, `set-inlay-hints!`, `on-viewport-change`, `on-inlay-hints-refresh`,
// and rendering (not tested here, its own pinned snapshots cover that).
// Named lsp_inlay_feature.rs because lsp_inlay_hints.rs already covers rendering
// of the decoration store directly; this file drives the same store through
// the real shipped plugin and a real LSP round trip. Loads the real shipped
// `core:lsp` plugin in place (`RealRuntimeDirs`).
//
// Not on Windows: Scheme require strings embed OS paths; backslashes are not
// escaped in Scheme string literals (same constraint as tests/plugins.rs).

use std::path::Path;

use super::*;
use hume_core::{BufferId, PaneId};
use hume_engine::pipeline::RenderContext;
use hume_lsp::test_util::{RecordingLspBackend, RequestLog};

/// Raises the refresh `bid`'s first server asks for with
/// `workspace/inlayHint/refresh`.
fn refresh_from_the_server(ed: &mut Editor, bid: BufferId) {
    let sid = ed
        .state
        .buffer_positions
        .lsp
        .servers(bid)
        .next()
        .expect("buffer must be attached");
    ed.state.lsp_refresh_inlay_hints(sid);
}

/// The rig's file, "let x = 1;\n", with the cursor at its start.
const MARKED_FIXTURE: &str = "-[l]>et x = 1;\n";

/// `core:lsp`'s `#:config` turning inlay hints on for every buffer.
const HINTS_ON: Option<&str> = Some(r#"(hashmap (make-default-comparator) 'inlay-hints #t)"#);

/// A rig with inlay hints on for every buffer.
fn setup(
    tmp: &Path,
    configure: impl FnOnce(&mut RecordingLspBackend, ServerId),
) -> (Editor, RealRuntimeDirs, RequestLog) {
    setup_configured(tmp, HINTS_ON, configure)
}

/// A [`core_lsp_rig_configured`] over [`MARKED_FIXTURE`] with an
/// inlay-hint provider, `config` passed to `core:lsp` as its `#:config`.
fn setup_configured(
    tmp: &Path,
    config: Option<&str>,
    configure: impl FnOnce(&mut RecordingLspBackend, ServerId),
) -> (Editor, RealRuntimeDirs, RequestLog) {
    let (rig, guard) = core_lsp_rig_configured(
        tmp,
        MARKED_FIXTURE,
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        config,
        configure,
    );
    (rig.ed, guard, rig.requests)
}

/// Everything [`setup_two_servers`] builds: the rig's `src/main.rs` (on
/// `rust-analyzer`) focused, and `main.py` (on `pylsp`) shown in `pane_b`
/// beside it.
struct TwoServers {
    ed: Editor,
    _guard: RealRuntimeDirs,
    requests: RequestLog,
    sid_a: ServerId,
    sid_b: ServerId,
    pane_b: PaneId,
}

/// Two buffers, each attached to its own server: `rust-analyzer` answers
/// `initialize` with `initialize_a`, `pylsp` with `initialize_b`, and the
/// shared FIFO holds `inlay_answers` empty `textDocument/inlayHint` results.
fn setup_two_servers(
    tmp: &Path,
    initialize_a: serde_json::Value,
    initialize_b: serde_json::Value,
    inlay_answers: usize,
) -> TwoServers {
    let guard = RealRuntimeDirs::new();
    let (mut backend, _notifications, _requests) = RecordingLspBackend::new();
    backend.respond_to_server(ServerId(0), "initialize", initialize_a);
    backend.respond_to_server(ServerId(1), "initialize", initialize_b);
    for _ in 0..inlay_answers {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    }
    let init = format!(
        "{}\n{}",
        core_lsp_init(HINTS_ON),
        r#"(register-lsp-server! "pylsp" #:command "pylsp")
(set-language-servers! "python" '("pylsp"))"#
    );
    let mut rig = LspRig::drained(
        tmp,
        RigSpec::rust(MARKED_FIXTURE)
            .with_init(&init)
            .with_dirs(guard.dirs()),
        backend,
    );
    rig.ed
        .state
        .config
        .languages
        .register_identity("python", &["py"], &[], &[])
        .unwrap();
    let file_b = rig.root.join("main.py");
    std::fs::write(&file_b, "x = 1\n").unwrap();
    let bid_b = rig
        .ed
        .open_extra_file(&hume_platform::path::AbsolutePath::rooted(&file_b))
        .expect("main.py opens as a buffer");
    // Both buffers must be *shown*: `lsp/request-hints` skips a hidden bid.
    let pane_b = rig
        .ed
        .split_onto(bid_b, hume_engine::pipeline::Direction::Horizontal);
    rig.ed.drain_lsp();
    rig.ed.settle();

    let sid_a = rig.sid("rust-analyzer");
    let sid_b = rig.sid("pylsp");
    assert_eq!(
        rig.attached(),
        vec![sid_a],
        "sanity: main.rs is on rust-analyzer"
    );
    assert_eq!(
        rig.ed
            .state
            .buffer_positions
            .lsp
            .servers(bid_b)
            .collect::<Vec<_>>(),
        vec![sid_b],
        "sanity: main.py is on pylsp"
    );
    TwoServers {
        requests: rig.requests,
        ed: rig.ed,
        _guard: guard,
        sid_a,
        sid_b,
        pane_b,
    }
}

fn fire_viewport_change(ed: &mut Editor) {
    // The frame's own viewport change fires at the next drain, ahead of the
    // one queued below, so the plugin's debounce collapses the two.
    ed.state.settings.hook_viewport_debounce_ms = 0;
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let pid = ed.view.focused_pane();
    ed.queue_viewport_change(pid);
}

fn inlay_hint_response(entries: &[(u32, u32, serde_json::Value)]) -> serde_json::Value {
    serde_json::Value::Array(
        entries
            .iter()
            .map(|(line, character, label)| {
                serde_json::json!({
                    "position": {"line": line, "character": character},
                    "label": label,
                })
            })
            .collect(),
    )
}

#[test]
fn viewport_change_triggers_one_debounced_request() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);

    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 1);
}

/// A buffer whose viewport was shown while its server was starting gets its
/// hints once the server attaches, with no scroll or edit after.
#[test]
fn hints_are_requested_once_a_server_attaches() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });

    settle_until_idle(&mut ed);

    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 1);
}

/// `lsp/inlay-hint-params` builds its wire `range` straight from
/// `viewport-range`, already 0-based end-exclusive, so no `+ 1` needed.
/// Nothing else in this file inspects the request's `params`, so a stray
/// `+ 1` (re-adding the pre-exclusive-range LSP-end-conversion) would ask
/// for one line past the pane's actual viewport with no test failing.
///
/// With `"line"` at `(+ end 1)` in `inlay.scm`'s `"end"`,
/// `range.end.line` below would be 2.
#[test]
fn inlay_hint_request_range_matches_the_viewport() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);

    let log = requests.borrow();
    let (_, _, params) = log
        .iter()
        .find(|(_, method, _)| method == "textDocument/inlayHint")
        .expect("one textDocument/inlayHint request must have fired");
    // Fixture buffer ("let x = 1;\n") has exactly one content line, so
    // `viewport-range` clamps to it regardless of the pane's exact height.
    assert_eq!(params["range"]["start"]["line"], 0);
    assert_eq!(params["range"]["end"]["line"], 1);
}

#[test]
fn hints_off_by_default_send_no_request() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup_configured(tmp.path(), None, |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);

    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 0);
}

#[test]
fn hints_land_in_the_store_at_the_correct_char_offset() {
    let tmp = tempfile::tempdir().unwrap();
    // "let x = 1;\n": wire {line:0, character:4} is 'x' (char offset 4,
    // ASCII text, UTF-16 code units == char offsets).
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
    });
    let bid = ed.focused_buffer_id();

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);

    let hints: Vec<_> = ed
        .state
        .config
        .decorations
        .inlay_hints_for_buffer(bid)
        .collect();
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].pos, co(4));
    assert_eq!(&*hints[0].text, ": i32");
    assert_eq!(hints[0].side, hume_core::Side::Before);
}

fn hint_count(ed: &Editor, bid: BufferId) -> usize {
    ed.state
        .config
        .decorations
        .inlay_hints_for_buffer(bid)
        .count()
}

/// The render bridge (`update_inlay_hint_providers`) renders whatever the
/// store holds, so turning hints off must clear the plugin's own source.
#[test]
fn toggle_off_clears_the_buffers_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
    });
    let bid = ed.focused_buffer_id();
    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    assert_eq!(hint_count(&ed, bid), 1, "sanity: the hint lands while on");

    type_cmd(&mut ed, ":toggle-inlay-hints");
    settle_until_idle(&mut ed);

    assert_eq!(hint_count(&ed, bid), 0);
}

/// A response to a request sent before the toggle lands after it, and must
/// not bring the hints back.
#[test]
fn toggle_off_drops_a_response_already_in_flight() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
    });
    let bid = ed.focused_buffer_id();
    fire_viewport_change(&mut ed);
    poll_until(&mut ed, Editor::settle, |_| {
        request_count(&requests, "textDocument/inlayHint") == 1
    });
    assert_eq!(
        hint_count(&ed, bid),
        0,
        "sanity: its response is not yet delivered"
    );

    type_cmd(&mut ed, ":toggle-inlay-hints");
    settle_until_idle(&mut ed);

    assert_eq!(hint_count(&ed, bid), 0);
}

#[test]
fn toggle_on_requests_hints_for_the_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup_configured(tmp.path(), None, |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
    });
    let bid = ed.focused_buffer_id();
    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    assert_eq!(hint_count(&ed, bid), 0, "sanity: off by default");

    type_cmd(&mut ed, ":toggle-inlay-hints");
    settle_until_idle(&mut ed);

    assert_eq!(hint_count(&ed, bid), 1);
}

/// The toggle is per buffer: turning the focused buffer's hints off leaves
/// another shown buffer's refreshes alone.
#[test]
fn toggle_leaves_other_buffers_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let caps = || serde_json::json!({"capabilities": {"inlayHintProvider": true}});
    let mut t = setup_two_servers(tmp.path(), caps(), caps(), 1);
    let pane_a = t.ed.view.focused_pane();

    type_cmd(&mut t.ed, ":toggle-inlay-hints");
    settle_until_idle(&mut t.ed);
    let baseline = request_count(&t.requests, "textDocument/inlayHint");

    t.ed.queue_viewport_change(pane_a);
    settle_until_idle(&mut t.ed);
    assert_eq!(
        request_count(&t.requests, "textDocument/inlayHint"),
        baseline,
        "the toggled buffer must not refresh"
    );

    t.ed.queue_viewport_change(t.pane_b);
    settle_until_idle(&mut t.ed);
    assert_eq!(
        request_count(&t.requests, "textDocument/inlayHint"),
        baseline + 1,
        "the other buffer must still refresh"
    );
}

#[test]
fn label_parts_concatenate_and_padding_becomes_literal_spaces() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            serde_json::json!([{
                "position": {"line": 0, "character": 4},
                "label": [{"value": "fn"}, {"value": " main"}],
                "paddingLeft": true,
                "paddingRight": true
            }]),
        );
    });
    let bid = ed.focused_buffer_id();

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);

    let hints: Vec<_> = ed
        .state
        .config
        .decorations
        .inlay_hints_for_buffer(bid)
        .collect();
    assert_eq!(hints.len(), 1);
    assert_eq!(
        &*hints[0].text, " fn main ",
        "label parts must concatenate in order, then get padding spaces on both sides"
    );
}

#[test]
fn a_colon_led_label_gets_no_left_padding() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            serde_json::json!([{
                "position": {"line": 0, "character": 4},
                "label": [{"value": ":"}, {"value": " i32"}],
                "paddingLeft": true,
                "paddingRight": true
            }]),
        );
    });
    let bid = ed.focused_buffer_id();

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);

    let hints: Vec<_> = ed
        .state
        .config
        .decorations
        .inlay_hints_for_buffer(bid)
        .collect();
    assert_eq!(hints.len(), 1);
    assert_eq!(&*hints[0].text, ": i32 ");
}

/// A server's `workspace/inlayHint/refresh` is answered and re-requests the
/// hints of the buffers it serves.
#[test]
fn a_refresh_request_is_answered_and_refreshes_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut rig, _guard) = core_lsp_rig_configured(
        tmp.path(),
        MARKED_FIXTURE,
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        HINTS_ON,
        |backend, _sid| {
            backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
            backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
        },
    );
    let sid = rig.sid("rust-analyzer");
    fire_viewport_change(&mut rig.ed);
    settle_until_idle(&mut rig.ed);
    assert_eq!(request_count(&rig.requests, "textDocument/inlayHint"), 1);

    rig.push(
        sid,
        hume_lsp::codec::Message::Request {
            id: hume_lsp::codec::RequestId::Int(7),
            method: "workspace/inlayHint/refresh".to_string(),
            params: serde_json::Value::Null,
        },
    );
    settle_until_idle(&mut rig.ed);

    assert_eq!(
        rig.responses.borrow().as_slice(),
        [(
            sid,
            hume_lsp::codec::RequestId::Int(7),
            Ok(serde_json::Value::Null)
        )]
    );
    assert_eq!(request_count(&rig.requests, "textDocument/inlayHint"), 2);
}

#[test]
fn diagnostics_changed_does_not_refresh_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });
    let sid = ed
        .state
        .buffer_positions
        .lsp
        .servers(ed.focused_buffer_id())
        .next()
        .expect("buffer must be attached");

    // Fire a real viewport-change first: the request count assertions
    // below need a known baseline (1 request from this fire, not 0 or 2).
    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 1);

    let bid = ed.focused_buffer_id();
    ed.ingest_typed_publish_for_test(
        sid,
        serde_json::from_value(
            serde_json::json!({"uri": rust_rig_uri(tmp.path()), "diagnostics": []}),
        )
        .unwrap(),
    );
    ed.state
        .queue_event(crate::editor::event::EditorEvent::OnDiagnosticsChanged { buffer: bid });
    settle_until_idle(&mut ed);

    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 1);
}

#[test]
fn hidden_buffer_skips_a_server_triggered_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });
    let bid = ed.focused_buffer_id();
    let hidden_uri = rust_rig_uri(tmp.path());
    let requests_for_hidden = || {
        requests
            .borrow()
            .iter()
            .filter(|(_, method, params)| {
                method == "textDocument/inlayHint" && params["textDocument"]["uri"] == hidden_uri
            })
            .count()
    };
    settle_until_idle(&mut ed);

    // Switch the (only) pane to a second file. `bid` stays open in the
    // buffer list (and stays attached to `sid`) but is no longer shown in
    // any pane, so `(viewport-range bid)` must be `#f`. The second file
    // attaches to `sid` too and asks for its own hints.
    let other_file = rig_root(tmp.path()).join("other.rs");
    std::fs::write(&other_file, "let y = 2;\n").unwrap();
    ed.execute_typed("e", Some(other_file.to_str().unwrap()))
        .unwrap();
    assert_ne!(
        ed.focused_buffer_id(),
        bid,
        "test setup: pane must have switched"
    );
    settle_until_idle(&mut ed);
    let before = requests_for_hidden();

    refresh_from_the_server(&mut ed, bid);
    settle_until_idle(&mut ed);

    assert_eq!(
        requests_for_hidden(),
        before,
        "a buffer not shown in any pane must skip the refresh, viewport-range being #f"
    );
}

#[test]
fn an_empty_response_clears_previously_stored_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
        // Second refresh (below) gets this canned response: an empty
        // result must still clear the hint the first response stored.
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });
    let bid = ed.focused_buffer_id();

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        1,
        "first response must land the hint"
    );

    // Viewport is already known; the server's refresh alone re-triggers
    // the debounced refresh without moving anything.
    refresh_from_the_server(&mut ed, bid);
    settle_until_idle(&mut ed);

    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        0,
        "an empty/null inlayHint response must clear stale hints from a previous, larger response"
    );
}

/// Detaching the only server that gives hints clears them: with no server
/// left to ask, the refresh the detach triggers empties the store.
#[test]
fn stopping_the_only_server_clears_its_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
    });
    let bid = ed.focused_buffer_id();
    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        1,
        "sanity: the hint landed"
    );

    super::super::lsp_rig::stop_server(&mut ed, "rust-analyzer");
    settle_until_idle(&mut ed);

    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        0
    );
}

/// A buffer no pane shows still loses its hints when its server stops.
#[test]
fn stopping_the_server_clears_the_hints_of_a_hidden_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
    });
    let bid = ed.focused_buffer_id();
    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    let other_file = rig_root(tmp.path()).join("other.rs");
    std::fs::write(&other_file, "let y = 2;\n").unwrap();
    ed.execute_typed("e", Some(other_file.to_str().unwrap()))
        .unwrap();
    assert_ne!(ed.focused_buffer_id(), bid, "test setup: the pane switched");
    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        1,
        "sanity: the hint survives the switch"
    );

    super::super::lsp_rig::stop_server(&mut ed, "rust-analyzer");
    settle_until_idle(&mut ed);

    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        0
    );
}

/// A refresh every server fails keeps the hints already shown and reports
/// the error, where an empty answer clears them.
#[test]
fn a_failed_response_keeps_the_stored_hints_and_reports_the_error() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, _requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
        backend.fail_with("textDocument/inlayHint", -32603, "hints exploded");
    });
    let bid = ed.focused_buffer_id();

    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    refresh_from_the_server(&mut ed, bid);
    settle_until_idle(&mut ed);

    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        1
    );
    let log = ed.state.message_log.format_for_display();
    assert!(log.contains("lsp inlay hints: hints exploded"), "{log:?}");
}

/// Two attached, visible
/// buffers each get an `on-inlay-hints-refresh` fire within the same
/// debounce window. A plain `debounce` shares one pending timer across
/// every call regardless of args, so buffer B's call would cancel buffer A's
/// still-pending call, and only B would ever refresh. `debounce-by` keys
/// per buffer, so both must refresh.
#[test]
fn refreshes_for_two_buffers_in_the_same_window_both_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let TwoServers {
        mut ed,
        _guard,
        requests,
        sid_a,
        sid_b,
        ..
    } = setup_two_servers(
        tmp.path(),
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        2,
    );

    // The frame's own viewport change fires at the next drain, ahead of the
    // two below, so it never refreshes buffer A a second time.
    ed.state.settings.hook_viewport_debounce_ms = 0;
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    // Both fires land inside the same 200ms debounce window, with no settle in
    // between.
    ed.state.lsp_refresh_inlay_hints(sid_a);
    ed.state.lsp_refresh_inlay_hints(sid_b);
    settle_until_idle(&mut ed);

    let sent_to = |sid: ServerId| {
        requests
            .borrow()
            .iter()
            .any(|(s, m, _)| *s == sid && m == "textDocument/inlayHint")
    };
    assert!(
        sent_to(sid_a),
        "buffer A's refresh must not be cancelled by buffer B's fire in the same window"
    );
    assert!(sent_to(sid_b), "buffer B must also refresh");
}

/// Two buffers, each attached to its own server with different
/// capabilities: buffer A ("rust", no inlayHintProvider) stays focused;
/// buffer B ("python", inlayHintProvider: true) sits in a background pane.
/// `on-viewport-change` fires per-pane, so a viewport event for the
/// background pane must resolve capabilities and the request target
/// against buffer B's own server, never the focused buffer's.
#[test]
fn refresh_hints_resolves_against_the_buffers_own_server_not_the_focused_buffers() {
    let tmp = tempfile::tempdir().unwrap();
    let TwoServers {
        mut ed,
        _guard,
        requests,
        sid_b,
        pane_b,
        ..
    } = setup_two_servers(
        tmp.path(),
        serde_json::json!({"capabilities": {}}),
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        1,
    );

    // Buffer A (focused, server A, no inlayHintProvider) never changes
    // focus. The viewport event below is for the background pane only.
    ed.queue_viewport_change(pane_b);
    settle_until_idle(&mut ed);

    let sent_to_b = requests
        .borrow()
        .iter()
        .any(|(sid, m, _)| *sid == sid_b && m == "textDocument/inlayHint");
    assert!(
        sent_to_b,
        "a viewport event for buffer B's pane must query buffer B's own server's \
         capabilities and send the request there, not the focused buffer's server"
    );
}

/// Reproduces the "hint doesn't come back after undo" bug: a hint dropped by
/// `remap_points`'s deletion-anchor fix (`hume-decorations`'s `decorations.rs`) must be
/// re-requested once the deleting edit is undone. `on-text-changed` fires
/// for undo exactly like any other edit (`event.rs`'s doc comment), so
/// `inlay.scm` hooking it must pick this up without any viewport scroll or
/// diagnostics republish.
#[test]
fn undo_also_refreshes_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });

    // Insert a character and settle. Its own on-text-changed fire is the
    // baseline (1). No `fire_viewport_change`/`prepare_frame` call in the
    // mix: that helper arms Rust's own viewport-debounce timer as a side
    // effect (`frame.rs`'s `debounce_viewport_change`), which would cascade
    // into a second, unrelated `on-viewport-change` fire during the next
    // `settle_after_debounce`'s sleep: noise this test doesn't want.
    ed.feed_key(key('i'));
    ed.feed_key(key('a'));
    ed.feed_key(key_esc());
    settle_until_idle(&mut ed);
    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 1);

    ed.feed_key(key('u')); // undo
    settle_until_idle(&mut ed);

    assert_eq!(
        request_count(&requests, "textDocument/inlayHint"),
        2,
        "undo must also trigger a refresh via on-text-changed: it bumps \
         generation exactly like the insert above did"
    );
}

/// A refresh while the buffer's previous inlay request is still unanswered
/// cancels the old one on the wire, so a server busy loading a project is
/// not left with a queue of stale requests.
#[test]
fn a_new_refresh_cancels_the_buffers_unanswered_request() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut rig, _guard) = core_lsp_rig_configured(
        tmp.path(),
        MARKED_FIXTURE,
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        HINTS_ON,
        |_, _| {},
    );
    let sid = rig.sid("rust-analyzer");

    rig.ed.feed_key(key('i'));
    rig.ed.feed_key(key('a'));
    rig.ed.feed_key(key_esc());
    settle_until_idle(&mut rig.ed);
    assert_eq!(request_count(&rig.requests, "textDocument/inlayHint"), 1);
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 1);

    rig.ed.feed_key(key('u'));
    settle_until_idle(&mut rig.ed);

    assert_eq!(request_count(&rig.requests, "textDocument/inlayHint"), 2);
    assert_eq!(rig.sent(sid, "$/cancelRequest").len(), 1);
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 1);
}

/// Buffers refresh independently: a refresh of one buffer leaves another
/// buffer's unanswered request in flight.
#[test]
fn a_refresh_leaves_another_buffers_request_in_flight() {
    let tmp = tempfile::tempdir().unwrap();
    let caps = || serde_json::json!({"capabilities": {"inlayHintProvider": true}});
    let mut t = setup_two_servers(tmp.path(), caps(), caps(), 0);
    settle_until_idle(&mut t.ed);
    assert_eq!(
        request_count(&t.requests, "textDocument/inlayHint"),
        2,
        "sanity: each buffer asks once its server attaches"
    );

    t.ed.feed_key(key('i'));
    t.ed.feed_key(key('a'));
    t.ed.feed_key(key_esc());
    settle_until_idle(&mut t.ed);

    assert_eq!(request_count(&t.requests, "textDocument/inlayHint"), 3);
    assert_eq!(t.ed.state.lsp.delivery_count_for_test(), 2);
}

/// Queues a viewport-change refresh for the focused pane's buffer and runs
/// the hook, leaving the 200 ms debounce pending on a held clock until
/// [`refresh_window_passes`]. The focused pane's change runs last, so the
/// pending call carries that pane even when the frame also changed another
/// pane's viewport.
fn queue_refresh_for_focused_buffer(ed: &mut Editor) {
    ed.state.clock.hold();
    fire_viewport_change(ed);
    ed.settle();
    let pid = ed.view.focused_pane();
    ed.queue_viewport_change(pid);
    ed.settle();
    assert!(!ed.timers.is_empty(), "test setup: the refresh is pending");
}

/// Moves the clock past the refresh's 200 ms debounce and settles.
fn refresh_window_passes(ed: &mut Editor) {
    ed.state
        .clock
        .advance(std::time::Duration::from_millis(200));
    settle_until_idle(ed);
}

/// Switches the focused pane to a new `other.txt`, a file no server serves.
fn show_other_file(ed: &mut Editor, tmp: &Path) {
    let other_file = rig_root(tmp).join("other.txt");
    std::fs::write(&other_file, "plain text\n").unwrap();
    ed.execute_typed("e", Some(other_file.to_str().unwrap()))
        .unwrap();
}

/// A pane that stops showing its buffer before the refresh fires leaves the
/// buffer hidden, so the refresh sends nothing and reports nothing.
#[test]
fn a_refresh_for_a_buffer_hidden_before_it_fires_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });
    let bid = ed.focused_buffer_id();
    let (errors, _) = ed.state.message_log.totals();

    queue_refresh_for_focused_buffer(&mut ed);
    show_other_file(&mut ed, tmp.path());
    assert_ne!(ed.focused_buffer_id(), bid, "test setup: the pane switched");
    refresh_window_passes(&mut ed);

    assert_eq!(
        ed.state.message_log.totals().0,
        errors,
        "{}",
        ed.state.message_log.format_for_display()
    );
    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 0);
}

/// When the pane that asked stops showing the buffer but another pane still
/// shows it, the refresh goes through that pane.
#[test]
fn a_refresh_goes_through_another_pane_still_showing_the_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to(
            "textDocument/inlayHint",
            inlay_hint_response(&[(0, 4, serde_json::json!(": i32"))]),
        );
    });
    let bid = ed.focused_buffer_id();
    let (errors, _) = ed.state.message_log.totals();
    ed.split_onto(bid, hume_engine::pipeline::Direction::Horizontal);

    queue_refresh_for_focused_buffer(&mut ed);
    show_other_file(&mut ed, tmp.path());
    assert_ne!(ed.focused_buffer_id(), bid, "test setup: the pane switched");
    refresh_window_passes(&mut ed);

    assert_eq!(
        ed.state.message_log.totals().0,
        errors,
        "{}",
        ed.state.message_log.format_for_display()
    );
    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 1);
    assert_eq!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count(),
        1
    );
}

/// A buffer closed before its refresh fires gets no request and no error.
#[test]
fn a_refresh_for_a_buffer_closed_before_it_fires_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard, requests) = setup(tmp.path(), |backend, _sid| {
        backend.respond_to("textDocument/inlayHint", inlay_hint_response(&[]));
    });
    let bid = ed.focused_buffer_id();
    let (errors, _) = ed.state.message_log.totals();

    queue_refresh_for_focused_buffer(&mut ed);
    ed.execute_typed("bd", None).unwrap();
    assert!(
        ed.state.buffers.try_get(bid).is_none(),
        "test setup: the buffer closed"
    );
    refresh_window_passes(&mut ed);

    assert_eq!(
        ed.state.message_log.totals().0,
        errors,
        "{}",
        ed.state.message_log.format_for_display()
    );
    assert_eq!(request_count(&requests, "textDocument/inlayHint"), 0);
}

/// A buffer leaving the languages `core:lsp` is declared for keeps none of
/// its inlay hints: the plugin clears them, as the buffer's close would.
#[test]
fn a_buffer_leaving_core_lsps_languages_loses_its_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let (rig, _guard) = rust_only_core_lsp_rig(
        tmp.path(),
        MARKED_FIXTURE,
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        HINTS_ON,
        |backend, _sid| {
            backend.respond_to(
                "textDocument/inlayHint",
                inlay_hint_response(&[(0, 5, serde_json::json!(": i32"))]),
            );
        },
    );
    let (mut ed, bid) = (rig.ed, rig.bid);
    fire_viewport_change(&mut ed);
    settle_until_idle(&mut ed);
    let hints = |ed: &Editor| {
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .count()
    };
    assert_eq!(hints(&ed), 1, "sanity: the hint is drawn");

    let markdown = ed.state.config.languages.intern("markdown");
    ed.set_buffer_language(bid, Some(markdown)).expect_open();
    pump_lsp(&mut ed);

    assert_eq!(hints(&ed), 0);
}

/// 100 lines of `let x = 1;`, 11 chars each, the cursor at the start.
fn long_fixture() -> String {
    format!("-[l]>et x = 1;\n{}", "let x = 1;\n".repeat(99))
}

/// The char offset of column 4 on `line` of [`long_fixture`].
fn long_fixture_offset(line: usize) -> usize {
    line * 11 + 4
}

/// A rig over [`long_fixture`] with hints off, its pane split in two side by
/// side, the second pane at `line`, a frame drawn. Each `answers` entry is
/// one queued `textDocument/inlayHint` result. Returns the two panes.
fn split_long_fixture(
    tmp: &Path,
    line: usize,
    answers: &[&[(u32, u32, serde_json::Value)]],
) -> (LspRig, RealRuntimeDirs, PaneId, PaneId) {
    let (mut rig, guard) = core_lsp_rig_configured(
        tmp,
        &long_fixture(),
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        None,
        |backend, _sid| {
            for answer in answers {
                backend.respond_to("textDocument/inlayHint", inlay_hint_response(answer));
            }
        },
    );
    let first = rig.ed.view.focused_pane();
    rig.ed.execute_typed("vsplit", None).unwrap();
    let second = rig.ed.view.focused_pane();
    seek_to_line(&mut rig.ed, line);
    fire_viewport_change(&mut rig.ed);
    settle_until_idle(&mut rig.ed);
    (rig, guard, first, second)
}

/// The lines pane `pid` showed on the last frame.
fn visible(ed: &Editor, pid: PaneId) -> (usize, usize) {
    let range = ed.last_shown_lines[&pid].1.visible;
    (range.start.index(), range.end.index())
}

/// The `(start, end)` line range of each `textDocument/inlayHint` request, in
/// the order they were sent.
fn requested_ranges(requests: &RequestLog) -> Vec<(usize, usize)> {
    requests
        .borrow()
        .iter()
        .filter(|(_, method, _)| method == "textDocument/inlayHint")
        .map(|(_, _, params)| {
            let line = |end: &str| params["range"][end]["line"].as_u64().unwrap() as usize;
            (line("start"), line("end"))
        })
        .collect()
}

fn hint_positions(ed: &Editor, bid: BufferId) -> Vec<usize> {
    let mut positions: Vec<_> = ed
        .state
        .config
        .decorations
        .inlay_hints_for_buffer(bid)
        .map(|hint| hint.pos.index())
        .collect();
    positions.sort_unstable();
    positions
}

#[test]
fn two_panes_far_apart_each_request_their_own_lines() {
    let tmp = tempfile::tempdir().unwrap();
    // Every answer holds a hint on the first line and one on the last: each
    // request keeps the one on its own lines.
    let both: &[(u32, u32, serde_json::Value)] = &[
        (0, 4, serde_json::json!(": i32")),
        (99, 4, serde_json::json!(": i32")),
    ];
    let (mut rig, _guard, first, second) = split_long_fixture(tmp.path(), 99, &[both, both]);
    let bid = rig.ed.focused_buffer_id();
    let (first, second) = (visible(&rig.ed, first), visible(&rig.ed, second));
    assert!(
        first.1 < second.0 && second.1 == 100,
        "premise: {first:?} and {second:?} are apart, the second at the end"
    );

    type_cmd(&mut rig.ed, ":toggle-inlay-hints");
    settle_until_idle(&mut rig.ed);

    assert_eq!(requested_ranges(&rig.requests), [first, second]);
    assert_eq!(
        hint_positions(&rig.ed, bid),
        [long_fixture_offset(0), long_fixture_offset(99)]
    );
}

#[test]
fn overlapping_panes_send_one_request() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut rig, _guard, first, second) = split_long_fixture(tmp.path(), 0, &[&[]]);
    let (first, second) = (visible(&rig.ed, first), visible(&rig.ed, second));
    assert_eq!(first, second, "premise: both panes show the top");

    type_cmd(&mut rig.ed, ":toggle-inlay-hints");
    settle_until_idle(&mut rig.ed);

    assert_eq!(requested_ranges(&rig.requests), [first]);
}

#[test]
fn hints_wait_for_every_range_to_answer() {
    let tmp = tempfile::tempdir().unwrap();
    // One answer: the first pane's request gets it, the second's stays in
    // flight.
    let answer: &[(u32, u32, serde_json::Value)] = &[(0, 4, serde_json::json!(": i32"))];
    let (mut rig, _guard, _first, _second) = split_long_fixture(tmp.path(), 99, &[answer]);
    let bid = rig.ed.focused_buffer_id();

    type_cmd(&mut rig.ed, ":toggle-inlay-hints");
    settle_until_idle(&mut rig.ed);

    assert_eq!(requested_ranges(&rig.requests).len(), 2, "premise");
    assert_eq!(hint_positions(&rig.ed, bid), Vec::<usize>::new());
}

/// A round with fewer ranges than the unanswered one before it cancels every
/// request of that round, not only those it files under the same keys.
#[test]
fn a_shorter_round_cancels_every_request_of_the_one_before() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut rig, _guard, _first, _second) = split_long_fixture(tmp.path(), 99, &[]);
    let sid = rig.sid("rust-analyzer");
    type_cmd(&mut rig.ed, ":toggle-inlay-hints");
    settle_until_idle(&mut rig.ed);
    assert_eq!(requested_ranges(&rig.requests).len(), 2, "premise");

    seek_to_line(&mut rig.ed, 0);
    fire_viewport_change(&mut rig.ed);
    settle_until_idle(&mut rig.ed);

    assert_eq!(requested_ranges(&rig.requests).len(), 3);
    assert_eq!(rig.sent(sid, "$/cancelRequest").len(), 2);
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 1);
}

#[test]
fn a_hint_outside_its_requested_lines_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut rig, _guard) = core_lsp_rig_configured(
        tmp.path(),
        &long_fixture(),
        serde_json::json!({"capabilities": {"inlayHintProvider": true}}),
        None,
        |backend, _sid| {
            backend.respond_to(
                "textDocument/inlayHint",
                inlay_hint_response(&[
                    (0, 4, serde_json::json!(": i32")),
                    (99, 4, serde_json::json!(": i32")),
                ]),
            );
        },
    );
    let bid = rig.ed.focused_buffer_id();
    fire_viewport_change(&mut rig.ed);
    settle_until_idle(&mut rig.ed);
    let shown = visible(&rig.ed, rig.ed.view.focused_pane());
    assert!(
        shown.1 <= 99,
        "premise: {shown:?} stops above the last line"
    );

    type_cmd(&mut rig.ed, ":toggle-inlay-hints");
    settle_until_idle(&mut rig.ed);

    assert_eq!(hint_positions(&rig.ed, bid), [long_fixture_offset(0)]);
}
