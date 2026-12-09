//! BufferText-edit application and cursor navigation primitives fed by LSP
//! responses (code actions, rename, go-to-definition); `insert-key!`,
//! `paste-text!` and `edit-text!` too, which aren't LSP-driven but share
//! `EditHost`'s capability gate (see that trait's own doc).

use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::host::{CharTextEdit, FocusedHandle, ShownHandle};
use crate::procedures::edits::{self as procedure, GotoTarget};
use hume_core::PaneHandle;

use super::SteelResult;
use super::args::{
    ABSENT, CHAR_OFFSET, END_CHAR, START_CHAR, hash_entry, hash_list, list_items, list_of,
    optional_buffer_generation_arg, optional_string_arg, optional_text_ref_arg, single_key_arg,
    string_arg, string_list, strings_arg,
};
use super::errors::generic_err;
use super::ids::{ScriptPane, pane_or_false};
use super::wire::{tagged_json_arg, wire_text_edit_arg};

/// `(%apply-text-edits! pane edits expect-gen)`. `edits` is a list of
/// `JsonHandle`s onto wire `TextEdit`s (unconverted response elements, e.g.
/// from `textDocument/formatting`); see `wire_text_edit_arg`.
///
/// `edits` decodes manually via `wire_text_edit_arg` per entry rather than a
/// typed `Vec<WireTextEdit>` param: steel-core's blanket
/// `FromSteelVal for Vec<T>` impl discards the inner per-element error on
/// failure, replacing it with a generic message; decoding manually keeps
/// `wire_text_edit_arg`'s specific shape-error text.
pub(crate) fn apply_text_edits(
    ctx: &mut SteelCtx,
    pane: PaneHandle,
    edits: SteelVal,
    expect_gen: SteelVal,
) -> SteelResult {
    let parsed = list_items(edits, "edits")?
        .into_iter()
        .map(wire_text_edit_arg)
        .collect::<Result<Vec<_>, SteelErr>>()?;
    let expect_gen = optional_buffer_generation_arg(expect_gen, "#:expect-generation")?;
    procedure::apply_text_edits(ctx, pane, parsed, expect_gen).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(%apply-workspace-edit! pane wsedit expect-gen)`. `wsedit` is a JSON
/// handle onto a `WorkspaceEdit` from a server response. Its positions
/// decode using the handle's own tagged encoding (the server that produced
/// it; see `JsonHandle::position_encoding`), so unlike `goto-location!`'s
/// char-indexed shape a hand-built value raises: there is no server to have
/// negotiated an encoding with. Returns the number of buffers modified.
pub(crate) fn apply_workspace_edit(
    ctx: &mut SteelCtx,
    pane: PaneHandle,
    wsedit: SteelVal,
    expect_gen: SteelVal,
) -> SteelResult {
    let (handle, encoding) = tagged_json_arg(&wsedit, "wsedit")?;
    let expect_gen = optional_buffer_generation_arg(expect_gen, "#:expect-generation")?;
    let count = procedure::apply_workspace_edit(ctx, pane, handle.value(), encoding, expect_gen)
        .map_err(generic_err)?;
    Ok(SteelVal::IntV(count as isize))
}

/// `(goto-location! pane loc)` → the pane, now showing the buffer it jumped
/// into, or `#f` when the place `loc` names no longer exists. `loc` is one
/// of three shapes, dispatched here (not in Scheme):
///
/// - a JSON handle onto a raw `Location`/`LocationLink` from a server
///   response: wire position, decoded and converted using the handle's own
///   tagged encoding. The server that produced the response negotiated it
///   for the request that's being answered, regardless of which file the
///   location points into (an LSP round-trip is async; the user is free to
///   switch panes while a request is in flight, which is exactly why the
///   jump lands in `pane`, not necessarily the focused one). Errors on a
///   hand-built value, same as `apply-workspace-edit!`; `#f` when the
///   location's line is past its file's last line.
/// - `(hash 'target path 'line l 'char-col c)`, already char-indexed: `path`
///   is a path string, never a URI, and the file is opened if it is not
///   already. `#f` when `l` is past the file's last line.
/// - `(hash 'target pane 'char-offset o)`, a char offset in `pane`'s buffer.
///   Raises when `o` is past the end of the buffer.
///
/// A hashmap is one of the char-indexed shapes and a handle is the wire one.
/// Keys that belong to the other char-indexed shape raise.
pub(crate) fn goto_location(ctx: &mut SteelCtx, pane: ShownHandle, loc: SteelVal) -> SteelResult {
    match &loc {
        SteelVal::HashMapV(map)
            if map.iter().any(
                |(k, _)| matches!(k, SteelVal::SymbolV(name) if name.as_str() == "target"),
            ) =>
        {
            let fields = hash_entry(
                loc.clone(),
                "loc",
                &["target", "line", "char-col", CHAR_OFFSET],
            )?;
            let target = fields.required("target")?;
            let buffer_target = super::ids::downcast_pane(&target);
            procedure::check_place_keys(buffer_target.is_some(), |key| {
                fields.optional(key).is_some()
            })
            .map_err(generic_err)?;
            let target = match buffer_target {
                Some(handle) => GotoTarget::Buffer {
                    buffer: handle.buffer(),
                    char_offset: fields.usize(CHAR_OFFSET)?,
                },
                None => GotoTarget::Path {
                    path: string_arg(target, "target")?,
                    line: fields.usize("line")?,
                    char_col: fields.usize("char-col")?,
                },
            };
            procedure::goto_location(ctx, pane, target)
        }
        SteelVal::Custom(_) => {
            let (handle, encoding) = tagged_json_arg(&loc, "loc")?;
            let target = GotoTarget::Wire {
                value: handle.value(),
                encoding,
            };
            procedure::goto_location(ctx, pane, target)
        }
        _ => steel::stop!(TypeMismatch =>
            "expected a Location handle from a server response or (hash 'target t 'line l 'char-col c) or (hash 'target pane 'char-offset o)"),
    }
    .map(pane_or_false)
    .map_err(generic_err)
}

/// `(insert-key! pane key)`: `key` is a `bind-key!`-syntax spec naming
/// exactly one chord (see [`single_key_arg`]), decoded here rather than
/// left to the host: the host trait takes an already-parsed `KeyEvent`,
/// same as every other typed `EditHost` param.
pub(crate) fn insert_key(ctx: &mut SteelCtx, pane: FocusedHandle, key: SteelVal) -> SteelResult {
    let key = single_key_arg(key, "key")?;
    procedure::insert_key(ctx, pane, key).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(paste-text! pane text)`: paste `text`, a string or a list of strings,
/// into whatever has focus.
pub(crate) fn paste_text(ctx: &mut SteelCtx, pane: FocusedHandle, text: SteelVal) -> SteelResult {
    let values = strings_arg(text, "text")?;
    procedure::paste_text(ctx, pane, values).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(%edit-text! pane edits expect-gen)`: replace char ranges of `pane`'s
/// buffer, each entry a `(hash 'start-char s 'end-char e 'text t)`, as one
/// edit; `bootstrap.scm`'s `edit-text!` supplies `#:expect-generation`'s `#f`
/// default.
pub(crate) fn edit_text(
    ctx: &mut SteelCtx,
    pane: PaneHandle,
    edits: SteelVal,
    expect_gen: SteelVal,
) -> SteelResult {
    let edits = hash_list(edits, "edits", &[START_CHAR, END_CHAR, "text"], |entry| {
        let (start, end) = entry.char_range()?;
        Ok(CharTextEdit {
            start,
            end,
            text: entry.string("text")?,
        })
    })?;
    let expect_gen = optional_buffer_generation_arg(expect_gen, "#:expect-generation")?;
    procedure::edit_text(ctx, pane, edits, expect_gen).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(goto-revision! pane id)`: move `pane`'s buffer to revision `id` of its
/// undo history (a number from `(buffer-undo-tree pane)`), across branches.
/// Raises when the buffer has no such revision or is read-only.
pub(crate) fn goto_revision(ctx: &mut SteelCtx, pane: ShownHandle, revision: usize) -> SteelResult {
    procedure::goto_revision(ctx, pane, revision).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;

// ── on-paste ──────────────────────────────────────────────────────────────────

/// `(%paste-handler-failed! message)`: reports `message` about the
/// on-paste handler whose frame is open, as an error naming the code that
/// registered it.
pub(crate) fn paste_handler_failed(ctx: &mut SteelCtx, message: String) -> SteelResult {
    procedure::paste_handler_failed(ctx, &message);
    Ok(SteelVal::Void)
}

/// `(%start-paste-finish!)`: starts finishing the paste the last call
/// parked; `#f` when none is parked, and for a host with no `EditHost`.
pub(crate) fn start_paste_finish(ctx: &mut SteelCtx) -> SteelResult {
    Ok(SteelVal::BoolV(procedure::start_paste_finish(ctx)))
}

/// `(%paste-event-plugins)`: `(plugin file)` for every plugin entry waiting
/// to activate on the hook the waiting paste's handlers register on.
pub(crate) fn paste_event_plugins(ctx: &mut SteelCtx) -> SteelResult {
    let entries = procedure::paste_event_plugins(ctx).map_err(generic_err)?;
    Ok(list_of(
        entries
            .into_iter()
            .map(|(plugin, file)| string_list([plugin, file])),
    ))
}

/// `(%paste-plan)`: `(pane requests handlers)` for the waiting paste: the
/// pane it lands in, `(text replaced)` per selection (`replaced` is `#f`
/// at a cursor), and how many handlers it reaches.
pub(crate) fn paste_plan(ctx: &mut SteelCtx) -> SteelResult {
    let plan = procedure::paste_plan(ctx).map_err(generic_err)?;
    let requests = plan.requests.into_iter().map(|(text, replaced)| {
        let replaced = replaced.map_or(ABSENT, |r| SteelVal::StringV(r.into()));
        list_of([SteelVal::StringV(text.into()), replaced])
    });
    Ok(list_of([
        ScriptPane(plan.pane).into_steel_val(),
        list_of(requests),
        SteelVal::IntV(plan.handlers as isize),
    ]))
}

/// `(%enter-paste-handler! i)`: enters the frame that runs the `i`th
/// handler `%paste-plan` found as the code that registered it, read-only until
/// `%leave-command!` leaves it, and returns `(proc depth)` as
/// `%enter-command!` does.
pub(crate) fn enter_paste_handler(ctx: &mut SteelCtx, i: usize) -> SteelResult {
    let (proc, depth) = procedure::enter_paste_handler(ctx, i).map_err(generic_err)?;
    Ok(list_of([
        proc.value().clone(),
        SteelVal::IntV(depth as isize),
    ]))
}

/// `(%paste-result value)`: `value`, what the handler whose frame is open
/// returned, when it is text or `#f` and the handler made no write the
/// frame refused; otherwise reports why and returns `#f`.
pub(crate) fn paste_result(ctx: &mut SteelCtx, value: SteelVal) -> SteelResult {
    let answer = optional_text_ref_arg(&value, "on-paste")
        .map(|text| text.map(str::to_owned))
        .map_err(|_| value.to_string());
    Ok(procedure::paste_result(ctx, answer).map_or(ABSENT, |text| SteelVal::StringV(text.into())))
}

/// `(%apply-paste! answers)`: lands the waiting paste with `answers`, the
/// handlers' text per selection (`#f`: its own).
pub(crate) fn apply_paste(ctx: &mut SteelCtx, answers: SteelVal) -> SteelResult {
    let answers = list_items(answers, "answers")?
        .into_iter()
        .map(|answer| optional_string_arg(answer, "answer"))
        .collect::<Result<Vec<_>, _>>()?;
    procedure::apply_paste(ctx, answers).map_err(generic_err)?;
    Ok(SteelVal::Void)
}
