//! The widget procedures: prompts, popups, menus,
//! drawers and pickers. A script asks the host to open one and later names it
//! by the token the opener returned; a token whose widget is gone is a stale
//! one, which no procedure treats as an error.

use std::fmt;
use std::path::PathBuf;

use hume_core::{HostToken, NonEmpty, PopupLayout, TruncateEnd};
use hume_platform::path::AbsolutePath;

use crate::host::{
    DrawerItems, FocusedHandle, LivePickerOpts, PickerBinding, PickerFeedMode, PickerOpts,
    PickerSourceOpts, PickerStep, PopupKind, RowDisplay, RowSpanScopes, UiWrites,
};
use crate::procedures::label::spanned_text;
use crate::procedures::process::program_cwd;
use crate::procedures::shapes::{END_CHAR, START_CHAR};
use crate::run_state::RunState;
use crate::{Callback, Rooted};

/// The name of the `items` list of a menu, drawer or picker call, as its
/// errors give it.
pub(crate) const ITEMS: &str = "items";

/// The keys of a hashmap row display.
pub(crate) const ROW_DISPLAY_KEYS: &[&str; 4] = &["text", "spans", "scope", "selected-scope"];

/// The keys of one span of a hashmap row display.
pub(crate) const ROW_SPAN_KEYS: &[&str; 4] = &[START_CHAR, END_CHAR, "scope", "selected-scope"];

/// A row's display from its `text`, its `spans` (each a `(start, end,
/// scopes)` of char offsets into `text`) and the scopes of the row. A span
/// that does not fit `text` is an error naming it by its place in the list
/// `spans_label` labels.
pub(crate) fn row_display(
    text: String,
    spans: Vec<(usize, usize, RowSpanScopes)>,
    spans_label: &dyn fmt::Display,
    scope: Option<String>,
    selected_scope: Option<String>,
) -> Result<RowDisplay, String> {
    Ok(RowDisplay {
        content: spanned_text(text, spans, spans_label)?,
        scope,
        selected_scope,
    })
}

/// The refusal of `#f` as the payload of the row `label` names: `#f` is what
/// a menu, drawer or picker callback gets for no row, so a row holding it
/// would be indistinguishable from none.
pub(crate) fn false_payload(label: &dyn fmt::Display) -> String {
    format!("{label}: item payload must not be #f (#f is reserved for no item)")
}

/// A drawer's rows as a script gave them: each row's display and payload, or
/// one opaque key per row and the procedure that renders them.
pub(crate) enum DrawerRows {
    Rows(Vec<(RowDisplay, Rooted)>),
    Keys { keys: Vec<Rooted>, render: Callback },
}

impl DrawerRows {
    fn into_items(self) -> Result<DrawerItems, String> {
        Ok(match self {
            Self::Rows(rows) => DrawerItems::Rows(non_empty(rows)?),
            Self::Keys { keys, render } => DrawerItems::Keys {
                keys: non_empty(keys)?,
                render,
            },
        })
    }
}

/// `items` as a [`NonEmpty`]: a menu or drawer with no row has no item for
/// its selection to name.
fn non_empty<T>(items: Vec<T>) -> Result<NonEmpty<T>, String> {
    NonEmpty::new(items).ok_or_else(|| format!("{ITEMS}: must not be empty"))
}

/// The UI capability's writes, or why the run cannot make them.
fn ui<'s>(run: &'s mut RunState<'_>) -> Result<&'s mut dyn UiWrites, String> {
    run.host.live_write()?.ui()
}

/// Opens a popup over `pane`'s `text`. The token is `None` when the popup
/// was dropped.
pub(crate) fn popup_show(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    text: String,
    kind: PopupKind,
    layout: PopupLayout,
    lang: Option<String>,
) -> Result<Option<HostToken>, String> {
    ui(run)?.popup_show(pane, text, kind, layout, lang)
}

/// Dismisses the popup `token` names.
pub(crate) fn popup_close(run: &mut RunState<'_>, token: HostToken) -> Result<(), String> {
    ui(run)?.popup_close(token)
}

/// Opens a menu over `pane`. The token is `None` when the call was dropped as
/// stale.
pub(crate) fn menu_show(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    items: Vec<(RowDisplay, Rooted)>,
    on_select: Callback,
) -> Result<Option<HostToken>, String> {
    let items = non_empty(items)?;
    ui(run)?
        .menu_show(pane, items, on_select)
        .map_err(|e| e.labeled(&ITEMS))
}

/// Dismisses the menu `token` names, whose callback hears `#f`.
pub(crate) fn menu_close(run: &mut RunState<'_>, token: HostToken) -> Result<(), String> {
    ui(run)?.menu_close(token)
}

/// Opens a drawer over `pane`. The token is `None` when the request was
/// dropped as stale.
pub(crate) fn drawer_show_list(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    items: DrawerRows,
    on_select: Callback,
    selected: usize,
    truncate: TruncateEnd,
) -> Result<Option<HostToken>, String> {
    let items = items.into_items()?;
    ui(run)?
        .drawer_show_list(pane, items, on_select, selected, truncate)
        .map_err(|e| e.labeled(&ITEMS))
}

/// Dismisses the drawer `token` names, whose callback hears `#f`.
pub(crate) fn drawer_close(run: &mut RunState<'_>, token: HostToken) -> Result<(), String> {
    ui(run)?.drawer_close(token)
}

/// Replaces the open drawer's rows. Whether the update applied: `false` when
/// no drawer is open or `token` is not its own.
pub(crate) fn drawer_update_list(
    run: &mut RunState<'_>,
    token: HostToken,
    items: DrawerRows,
    on_select: Callback,
    selected: Option<usize>,
) -> Result<bool, String> {
    let items = items.into_items()?;
    ui(run)?
        .drawer_update_list(token, items, on_select, selected)
        .map_err(|e| e.labeled(&ITEMS))
}

/// The open drawer's selected row's payload and index, `None` when no drawer
/// is open or `token` is not its own.
pub(crate) fn drawer_selection(
    run: &mut RunState<'_>,
    token: HostToken,
) -> Result<Option<(Rooted, usize)>, String> {
    Ok(run.host.live()?.ui()?.drawer_selection(token))
}

/// Opens a one-shot prompt over `pane`; `on_confirm` gets the confirmed text
/// or `#f` on cancel.
pub(crate) fn prompt_show(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    label: String,
    prefill: String,
    on_confirm: Callback,
) -> Result<(), String> {
    ui(run)?.prompt_show(pane, label, prefill, on_confirm)
}

/// Hands the next key typed to `callback`.
pub(crate) fn on_next_char(run: &mut RunState<'_>, callback: Callback) -> Result<(), String> {
    ui(run)?.on_next_char(callback)
}

/// Opens a picker over `items`. The token is `None` under `.` replay.
pub(crate) fn picker_show(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    items: Vec<(String, Rooted)>,
    keymap: Vec<PickerBinding>,
    opts: PickerOpts,
) -> Result<Option<HostToken>, String> {
    ui(run)?.picker_show(pane, items, keymap, opts)
}

/// Opens a picker whose query drives a source the script feeds.
pub(crate) fn picker_show_live(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    keymap: Vec<PickerBinding>,
    opts: LivePickerOpts,
) -> Result<Option<HostToken>, String> {
    ui(run)?.picker_show_live(pane, keymap, opts)
}

/// Appends `items` to the open picker, or replaces its items with them, as
/// `mode` says. Whether `token` matched the open picker: a stale one is not
/// an error.
pub(crate) fn picker_feed(
    run: &mut RunState<'_>,
    token: HostToken,
    items: Vec<(String, Rooted)>,
    mode: PickerFeedMode,
) -> Result<bool, String> {
    Ok(ui(run)?.picker_feed(token, items, mode))
}

/// Attaches the program `cmd` with `args` as the open picker's source. `cwd`
/// is the program's working directory, the editor's own for `None`. Whether
/// `token` matched the open picker; a program that fails to start is an
/// error.
pub(crate) fn picker_source_spawn(
    run: &mut RunState<'_>,
    token: HostToken,
    cmd: String,
    args: Vec<String>,
    cwd: Option<AbsolutePath>,
    nul: bool,
    ok_exit_codes: Vec<i32>,
) -> Result<bool, String> {
    if cmd.trim().is_empty() {
        return Err("cmd must not be empty".to_owned());
    }
    let cwd: PathBuf = program_cwd(run.host.read().workspace(), cwd).to_path_buf();
    let opts = PickerSourceOpts {
        cwd,
        nul,
        ok_exit_codes,
    };
    ui(run)?.picker_source_spawn(token, &cmd, args, opts)
}

/// Stops the open picker's source. Whether `token` matched the open picker,
/// whether or not a source was attached.
pub(crate) fn picker_source_stop(run: &mut RunState<'_>, token: HostToken) -> Result<bool, String> {
    Ok(ui(run)?.picker_source_stop(token))
}

/// Closes the picker `token` names.
pub(crate) fn picker_close(run: &mut RunState<'_>, token: HostToken) -> Result<(), String> {
    ui(run)?.picker_close(token);
    Ok(())
}

/// Moves the selection of the picker `token` names by `count` steps.
pub(crate) fn picker_move(
    run: &mut RunState<'_>,
    token: HostToken,
    count: isize,
    step: PickerStep,
) -> Result<(), String> {
    ui(run)?.picker_move(token, count, step);
    Ok(())
}
