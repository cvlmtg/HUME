//! The drawer, menus, pickers, completion and the minibuffer.

use hume_scripting::CanonicalKey;
use hume_scripting::host::UiWrites;

use super::{focused_pane, key_ctrl, marker, run};
use crate::editor::Editor;
use crate::editor::completion::CommandLineHelp;

/// The open drawer's rows as it lists them, before they are cut to the
/// band's width. Every drawer assertion reads through this instead of
/// reaching into the drawer by hand. A lazy drawer's rows are rendered by a
/// frame (`frame`/`render`), so read them after one.
pub(in crate::editor::tests) fn drawer_rows(ed: &Editor) -> Vec<String> {
    listed_drawer_rows(ed)
        .into_iter()
        .map(|row| row.text().to_owned())
        .collect()
}

/// [`drawer_rows`]' rows themselves.
pub(in crate::editor::tests) fn listed_drawer_rows(ed: &Editor) -> Vec<hume_ui::list_row::ListRow> {
    ed.state
        .input
        .drawer()
        .expect("drawer must be open")
        .rows
        .listed()
        .into_iter()
        .map(|row| row.expect("every row is rendered").clone())
        .collect()
}

/// A `(start, end, scope, selected_scope)` char range over a list row's text.
pub(in crate::editor::tests) type ExpectedSpan = (usize, usize, &'static str, Option<&'static str>);

/// A list row's own scope, and its spans.
pub(in crate::editor::tests) type ExpectedRow<'a> = (Option<&'static str>, &'a [ExpectedSpan]);

/// List rows with `texts` and `rows[i]`'s scope and spans, interned in
/// `registry`.
pub(in crate::editor::tests) fn expected_rows(
    registry: &mut hume_engine::theme::ScopeRegistry,
    texts: Vec<String>,
    rows: &[ExpectedRow<'_>],
) -> Vec<hume_ui::list_row::ListRow> {
    assert_eq!(texts.len(), rows.len(), "{texts:?}");
    texts
        .into_iter()
        .zip(rows)
        .map(|(text, &(scope, spans))| {
            let spans = spans
                .iter()
                .map(|&(start, end, scope, selected)| (start, end, (scope, selected)))
                .collect();
            let content = hume_rope::spanned::SpannedText::new(text, spans)
                .expect("expected spans fit their row")
                .map_payload(|(scope, selected)| hume_ui::list_row::SpanScopes {
                    scope: registry.intern(scope),
                    selected: selected.map(|selected| registry.intern(selected)),
                });
            hume_ui::list_row::ListRow::styled(content)
                .with_scope(scope.map(|scope| registry.intern(scope)))
        })
        .collect()
}

/// Asserts that the open drawer's row `i` carries `rows[i]`'s scope
/// and spans, and no other span.
pub(in crate::editor::tests) fn assert_drawer_styles(ed: &mut Editor, rows: &[ExpectedRow]) {
    let listed = listed_drawer_rows(ed);
    let texts = listed.iter().map(|row| row.text().to_owned()).collect();
    assert_eq!(listed, expected_rows(&mut ed.view.registry, texts, rows));
}

/// Asserts that the open menu's row `i` carries `rows[i]`'s scope
/// and spans, and no other span.
pub(in crate::editor::tests) fn assert_menu_styles(ed: &mut Editor, rows: &[ExpectedRow]) {
    let menu = ed.state.input.menu().expect("menu must be open");
    let shown: Vec<_> = menu.rows().iter().map(|row| row.main.clone()).collect();
    let texts = shown.iter().map(|row| row.text().to_owned()).collect();
    assert_eq!(shown, expected_rows(&mut ed.view.registry, texts, rows));
}

/// The text of the picker view's rows: `None` for a row not rendered yet.
pub(in crate::editor::tests) fn picker_view_rows(ed: &Editor) -> Vec<Option<String>> {
    let guard = ed.state.views.picker.read();
    guard
        .as_ref()
        .expect("picker must be showing")
        .rows
        .iter()
        .map(|row| row.as_ref().map(|row| row.text().to_owned()))
        .collect()
}

/// Asserts that the picker view's row `i` carries `rows[i]`'s scope
/// and spans, and no other span.
pub(in crate::editor::tests) fn assert_picker_styles(ed: &mut Editor, rows: &[ExpectedRow]) {
    let shown: Vec<_> = {
        let guard = ed.state.views.picker.read();
        let state = guard.as_ref().expect("picker must be showing");
        state
            .rows
            .iter()
            .map(|row| {
                hume_ui::list_row::ListRow::clone(row.as_ref().expect("every row is rendered"))
            })
            .collect()
    };
    let texts = shown.iter().map(|row| row.text().to_owned()).collect();
    assert_eq!(shown, expected_rows(&mut ed.view.registry, texts, rows));
}

/// The `:` line's current input, `""` when no minibuffer is open.
pub(in crate::editor::tests) fn minibuf_input(ed: &Editor) -> &str {
    ed.state.minibuf().map(|mb| mb.line().text()).unwrap_or("")
}

/// Every candidate's `insert_text` in the open minibuffer completion
/// popup, in ranked order.
pub(in crate::editor::tests) fn minibuf_candidates(ed: &Editor) -> Vec<String> {
    let session = ed.state.input.minibuf_completion().expect("popup open");
    (0..session.len())
        .map(|i| session.selected_item(i).unwrap().insert_text().to_owned())
        .collect()
}

/// Each menu row's label, then the text in its right-hand column.
pub(in crate::editor::tests) fn row_pairs(
    rows: Vec<hume_ui::menu::MenuRow>,
) -> Vec<(String, Option<String>)> {
    rows.into_iter()
        .map(|row| (row.main.text().to_owned(), row.trailing))
        .collect()
}

/// Every row of the open minibuffer completion popup, in ranked order, as
/// [`row_pairs`].
pub(in crate::editor::tests) fn minibuf_rows(ed: &Editor) -> Vec<(String, Option<String>)> {
    let session = ed.state.input.minibuf_completion().expect("popup open");
    row_pairs(session.rows_in(0..session.len()))
}

/// Menu rows as text for a snapshot, one row per line: the label, then the
/// text of its right-hand column after ` | `.
pub(in crate::editor::tests) fn rows_text(rows: Vec<(String, Option<String>)>) -> String {
    rows.into_iter()
        .map(|(label, trailing)| format!("{label} | {}", trailing.unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rows of the menu the `:` line shows as it is typed, as [`row_pairs`],
/// or `None` when it shows no menu.
pub(in crate::editor::tests) fn command_menu_rows(
    ed: &Editor,
) -> Option<Vec<(String, Option<String>)>> {
    match ed.state.command_line_help()? {
        CommandLineHelp::Menu { rows, .. } => Some(row_pairs(rows)),
        CommandLineHelp::Command { .. } => None,
    }
}

/// [`command_menu_rows`] as [`rows_text`].
pub(in crate::editor::tests) fn command_menu_text(ed: &Editor) -> String {
    rows_text(command_menu_rows(ed).expect("the line shows the command menu"))
}

/// Menu or drawer rows `items`, plain, each its own payload.
pub(in crate::editor) fn script_rows(
    items: &[&str],
) -> hume_core::NonEmpty<(hume_scripting::host::RowDisplay, hume_scripting::Rooted)> {
    let rows = items
        .iter()
        .map(|s| {
            let display = hume_scripting::host::RowDisplay {
                content: hume_rope::spanned::SpannedText::plain(s.to_string()),
                scope: None,
            };
            let payload = hume_scripting::Rooted::for_test(marker(s));
            (display, payload)
        })
        .collect();
    hume_core::NonEmpty::new(rows).expect("a test list has items")
}

/// Drawer rows `items`, already rendered, each its own payload.
pub(in crate::editor) fn drawer_items(items: &[&str]) -> hume_scripting::host::DrawerItems {
    hume_scripting::host::DrawerItems::Rows(script_rows(items))
}

/// A drawer layer over plain rows `items`, each its own payload, whose
/// `Enter` calls `on_select`.
pub(in crate::editor) fn plain_drawer(
    items: &[&str],
    on_select: hume_scripting::ScriptValue,
) -> crate::editor::input_stack::DrawerLayer {
    use crate::editor::input_stack::{DrawerLayer, DrawerRows};
    let rows = DrawerRows::script(
        drawer_items(items),
        hume_scripting::Callback::for_test(on_select),
        &mut hume_engine::theme::ScopeRegistry::new(),
    )
    .expect("an empty registry has room for every row's scopes");
    DrawerLayer::new(rows, hume_core::TruncateEnd::Tail, 0)
}

/// Opens a drawer with `items` through `EditorHostImpl`'s `UiHost` impl
/// directly (bypassing Scheme), for tests exercising the host seam's own
/// token contract. Returns the live token; panics if `drawer-show-list!` refused the
/// items or the stack read the request as stale. Neither is under test at
/// any of this helper's callers.
pub(in crate::editor::tests) fn open_drawer_via_host(
    ed: &mut Editor,
    items: &[&str],
) -> hume_core::HostToken {
    use crate::editor::host_impl::EditorHostImpl;

    let pane = focused_pane(ed);
    EditorHostImpl::new(&mut ed.state, &mut ed.view)
        .drawer_show_list(
            hume_scripting::host::FocusedHandle::for_test(pane),
            drawer_items(items),
            hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
            0,
            hume_core::TruncateEnd::Tail,
        )
        .unwrap()
        .expect("drawer-show-list! must open, not read as stale")
}

/// A picker keymap entry that runs the callback `name` marks on the selected
/// row.
pub(in crate::editor::tests) fn picker_binding(
    key: CanonicalKey,
    name: &str,
) -> hume_scripting::host::PickerBinding {
    hume_scripting::host::PickerBinding {
        spec: name.to_string(),
        key,
        binding: hume_scripting::host::PickerProc::OnItem(hume_scripting::Callback::for_test(
            marker(name),
        )),
    }
}

/// Opens a picker over `items`, each its own payload, with `keymap` and
/// `opts`, through `picker::open_picker` directly (bypassing Scheme).
pub(in crate::editor::tests) fn open_test_session(
    ed: &mut Editor,
    items: &[&str],
    keymap: Vec<hume_scripting::host::PickerBinding>,
    opts: hume_scripting::host::PickerOpts,
) {
    use crate::editor::input_stack::picker;
    let mut session =
        picker::PickerSession::new(keymap, opts, Vec::new()).expect("no key is bound twice");
    session.replace(
        items
            .iter()
            .map(|s| picker::PickerItem::line((*s).to_owned()))
            .collect(),
    );
    picker::open_picker(&mut ed.state, &ed.view, session).expect("no `.` is in progress");
}

/// [`open_test_session`] with no keymap and default options.
pub(in crate::editor::tests) fn open_test_picker(ed: &mut Editor, items: &[&str]) {
    open_test_session(ed, items, Vec::new(), Default::default());
}

/// Opens an empty live picker with no keymap, its query-change callback
/// the marker `"on-query-change"`, through `picker::open_picker` directly.
pub(in crate::editor::tests) fn open_live_test_picker(ed: &mut Editor) {
    use crate::editor::input_stack::picker;
    let session = picker::PickerSession::new_live(
        Vec::new(),
        hume_scripting::host::LivePickerOpts {
            common: hume_scripting::host::PickerCommonOpts {
                truncate: hume_core::TruncateEnd::Head,
                ..Default::default()
            },
            on_query_change: hume_scripting::Callback::for_test(marker("on-query-change")),
        },
    )
    .expect("an empty keymap binds no key twice");
    picker::open_picker(&mut ed.state, &ed.view, session).expect("no `.` is in progress");
}

/// A Scheme completion source named `name` that answers `items` (Scheme
/// item literals, e.g. the list [`completion_labels`] builds) synchronously,
/// registered with `#:target 'buffer` plus `extra` keywords. The one shape
/// every completion test's script starts from, so the registration syntax
/// is spelled once.
pub(in crate::editor::tests) fn completion_source(name: &str, items: &str, extra: &str) -> String {
    format!(
        r#"(register-completion-source! "{name}"
             (lambda (id pane prefix) (completion-emit! id {items}))
             #:target 'buffer {extra})"#
    )
}

/// A list for [`completion_source`] of one item, whose `textEdit`
/// replaces chars `start..end` of the first line with `text`, matched as
/// `filter`.
pub(in crate::editor::tests) fn text_edit_item(
    filter: &str,
    (start, end): (usize, usize),
    text: &str,
) -> String {
    format!(
        r#"(list (hash "label" "item" "filterText" "{filter}"
                 "textEdit" (hash "range" (hash "start" (hash "line" 0 "character" {start})
                                                "end" (hash "line" 0 "character" {end}))
                                  "newText" "{text}")))"#
    )
}

/// The ranked labels the open Insert-mode completion menu would show, top
/// 20.
pub(in crate::editor::tests) fn menu_labels(ed: &Editor) -> Vec<String> {
    ed.state
        .input
        .buffer_completion()
        .map(|s| {
            s.top(20, &ed.state.config.completion_sources)
                .iter()
                .map(|v| v.label.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Ctrl-Space, then settle so the queued script source answers.
pub(in crate::editor::tests) fn trigger_completion(ed: &mut Editor) {
    ed.feed_key(key_ctrl(' '));
    ed.settle();
}

/// A Scheme list of one hashmap of `"label"` per name of `labels`.
pub(in crate::editor::tests) fn completion_labels(labels: &[&str]) -> String {
    let items: Vec<String> = labels
        .iter()
        .map(|l| format!(r#"(hashmap (make-default-comparator) "label" "{l}")"#))
        .collect();
    format!("(list {})", items.join(" "))
}

/// Registers one source answering `labels` and triggers it (Ctrl-Space,
/// then settle so the queued script call answers), for a test that just
/// needs a live Insert-mode session on the focused buffer. The editor must
/// already be in Insert mode; installs a fresh scripting host.
pub(in crate::editor::tests) fn open_completion_session(ed: &mut Editor, labels: &[&str]) {
    let tmp = tempfile::tempdir().unwrap();
    run(
        ed,
        tmp.path(),
        &completion_source("test", &completion_labels(labels), ""),
    );
    ed.feed_key(key_ctrl(' '));
    ed.settle();
}

/// `n` popup lines, `line0` to `line{n-1}`, joined by a `\n` escape for a
/// Scheme string literal.
pub(in crate::editor::tests) fn popup_lines(n: usize) -> String {
    (0..n)
        .map(|i| format!("line{i}"))
        .collect::<Vec<_>>()
        .join("\\n")
}
