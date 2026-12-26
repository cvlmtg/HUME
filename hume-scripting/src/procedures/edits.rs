//! The edit procedures: applying text edits and
//! workspace edits, jumping to a location, inserting a key, pasting, and
//! finishing a paste through its `on-paste` handlers.

use std::rc::Rc;

use crate::keys::CanonicalKey;
use hume_core::{BufferId, BufferTarget, PaneRef, Severity};
use hume_rope::position_encoding::PositionEncoding;

use crate::Rooted;
use crate::host::{CharTextEdit, FocusedHandle, PasteAudience, ShownHandle, WireTextEdit};
use crate::ids::BufferGeneration;
use crate::procedures::fs::under_cwd;
use crate::procedures::shapes::{CHAR_OFFSET, END_CHAR, START_CHAR};
use crate::run_state::RunState;
use crate::visibility::Audience;

/// The name `apply-text-edits!` and `edit-text!` give their list of edits in
/// an error text.
pub(crate) const EDITS: &str = "edits";

/// The keys of one `edit-text!` entry.
pub(crate) const EDIT_TEXT_KEYS: &[&str; 3] = &[START_CHAR, END_CHAR, "text"];

/// The keys of a `goto-location!` location that is a hashmap.
pub(crate) const LOCATION_KEYS: &[&str; 4] = &["target", "line", "char-col", CHAR_OFFSET];

/// What a `goto-location!` location is, for the refusal of anything else.
pub(crate) const LOCATION_SHAPES: &str = "a Location handle from a server response or \
     a hashmap with the keys 'target 'line 'char-col or 'target 'char-offset";

/// What a `goto-location!` call names.
pub(crate) enum GotoTarget<'a> {
    /// A raw `Location`/`LocationLink` from a server response, its
    /// positions counted in `encoding`, the encoding of the server that
    /// produced it.
    Wire {
        value: &'a serde_json::Value,
        encoding: PositionEncoding,
    },
    /// A file, as the path a script wrote, and a char-indexed position in
    /// it.
    Path {
        path: String,
        line: usize,
        char_col: usize,
    },
    /// A char offset in `buffer`.
    Buffer {
        buffer: BufferId,
        char_offset: usize,
    },
}

/// The paste a script's last call parked, as its `on-paste` handlers are
/// asked about it.
pub(crate) struct PastePlan {
    /// The pane the paste lands in.
    pub(crate) pane: PaneRef,
    /// The text to paste and the text it replaces (`None` at a cursor), per
    /// selection.
    pub(crate) requests: Vec<(String, Option<String>)>,
    /// How many handlers the paste reaches.
    pub(crate) handlers: usize,
}

/// Reads the wire `{"range" {"start" ... "end" ...} "newText" ...}`
/// `TextEdit` `value`, one element of a `textDocument/formatting`-shaped
/// response, as a [`WireTextEdit`]. `encoding` is the tag of the handle the
/// value came from.
pub(crate) fn wire_text_edit(
    value: &serde_json::Value,
    encoding: PositionEncoding,
) -> Result<WireTextEdit, String> {
    let range = value
        .get("range")
        .ok_or_else(|| format!("{EDITS}: text edit handle has no 'range' field"))
        .and_then(hume_lsp::position::decode_wire_range)?;
    let new_text = value
        .get("newText")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("{EDITS}: text edit handle has no string 'newText' field"))?
        .to_owned();
    Ok(WireTextEdit {
        range,
        new_text,
        encoding,
    })
}

/// `generation` as the generation of `buffer` the host checks an edit
/// against. `Err` names `#:expect-generation` for a generation of another
/// buffer.
fn expected_generation(
    generation: Option<BufferGeneration>,
    buffer: BufferId,
) -> Result<Option<u64>, String> {
    generation
        .map(|generation| generation.for_buffer(buffer, "#:expect-generation"))
        .transpose()
}

/// Applies wire range edits to `target`'s buffer as one undo step. `Err` for
/// a generation of another buffer and for what the host refuses.
pub(crate) fn apply_text_edits(
    run: &mut RunState<'_>,
    target: BufferTarget,
    edits: Vec<WireTextEdit>,
    expect_generation: Option<BufferGeneration>,
) -> Result<(), String> {
    let expect_gen = expected_generation(expect_generation, target.buffer())?;
    run.host
        .live_write()?
        .edits()?
        .apply_text_edits(target, edits, expect_gen)
}

/// Applies the `WorkspaceEdit` `edit`, a server's response whose positions
/// are counted in `encoding`, through `target`, and returns the number of
/// buffers modified.
pub(crate) fn apply_workspace_edit(
    run: &mut RunState<'_>,
    target: BufferTarget,
    edit: &serde_json::Value,
    encoding: PositionEncoding,
    expect_generation: Option<BufferGeneration>,
) -> Result<usize, String> {
    let expect_gen = expected_generation(expect_generation, target.buffer())?;
    run.host
        .live_write()?
        .edits()?
        .apply_workspace_edit(target, edit, encoding, expect_gen)
}

/// Replaces char ranges of `target`'s buffer as one edit.
pub(crate) fn edit_text(
    run: &mut RunState<'_>,
    target: BufferTarget,
    edits: Vec<CharTextEdit>,
    expect_generation: Option<BufferGeneration>,
) -> Result<(), String> {
    let expect_gen = expected_generation(expect_generation, target.buffer())?;
    run.host
        .live_write()?
        .edits()?
        .edit_text(target, edits, expect_gen)
}

/// Which of the keys of the two char-indexed shapes a hashmap location
/// holds.
pub(crate) struct PlaceKeys {
    pub(crate) line: bool,
    pub(crate) char_col: bool,
    pub(crate) char_offset: bool,
}

/// `Err` when a hashmap location holds a key of the other char-indexed
/// shape. `buffer_target` says which shape its target names.
pub(crate) fn check_place_keys(buffer_target: bool, keys: &PlaceKeys) -> Result<(), String> {
    if buffer_target {
        let other = [("line", keys.line), ("char-col", keys.char_col)]
            .into_iter()
            .find_map(|(key, held)| held.then_some(key));
        if let Some(key) = other {
            return Err(format!("a buffer target takes '{CHAR_OFFSET}, not '{key}"));
        }
    } else if keys.char_offset {
        return Err(format!(
            "a path target takes 'line and 'char-col, not '{CHAR_OFFSET}"
        ));
    }
    Ok(())
}

/// Moves `pane` to `target`, opening the file when it is not open. Returns
/// the pane that now shows the place, or `None` when the place's line is
/// past its file's last line. `Err` for a path that is a URI or leaves the
/// working directory, and for what the host refuses.
pub(crate) fn goto_location(
    run: &mut RunState<'_>,
    pane: ShownHandle,
    target: GotoTarget<'_>,
) -> Result<Option<PaneRef>, String> {
    match target {
        GotoTarget::Wire { value, encoding } => run
            .host
            .live_write()?
            .edits()?
            .goto_location_value(pane, value, encoding),
        GotoTarget::Path {
            path,
            line,
            char_col,
        } => {
            if has_uri_scheme(&path) {
                return Err(format!(
                    "target must be a buffer, a pane or a path, not the URI {path}"
                ));
            }
            let cwd = run.host.read().workspace().cwd();
            let path = under_cwd(std::path::Path::new(&path), &cwd, "target")?;
            run.host
                .live_write()?
                .edits()?
                .goto_location_path(pane, path, line, char_col)
        }
        GotoTarget::Buffer {
            buffer,
            char_offset,
        } => run
            .host
            .live_write()?
            .edits()?
            .goto_location_buffer(pane, buffer, char_offset)
            .map(Some),
    }
}

/// Whether `s` starts with an RFC 3986 scheme and its `:`: an ASCII letter,
/// then letters, digits, `+`, `-` or `.`. A one-letter scheme is a Windows
/// drive (`C:\…`), so it does not count. A relative path whose first segment
/// holds a colon (`foo:bar/x`) reads as a URI too; `./foo:bar/x` does not.
fn has_uri_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    scheme.len() >= 2
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Moves `pane`'s buffer to revision `revision` of its undo history, across
/// branches. `Err` when the buffer has no such revision or is read-only.
pub(crate) fn goto_revision(
    run: &mut RunState<'_>,
    pane: ShownHandle,
    revision: usize,
) -> Result<(), String> {
    run.host
        .live_write()?
        .edits()?
        .goto_revision(pane, revision)
}

/// Runs `key`'s Insert-mode default behaviour on the focused `pane`.
pub(crate) fn insert_key(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    key: CanonicalKey,
) -> Result<(), String> {
    run.host.live_write()?.edits()?.insert_key(pane, key)
}

/// Pastes `values` into whatever has focus, as a terminal paste does.
pub(crate) fn paste_text(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    values: Vec<String>,
) -> Result<(), String> {
    run.host.live_write()?.edits()?.paste_text(pane, values)
}

/// The error for an on-paste call made with no paste waiting.
const NO_PASTE: &str = "no paste is waiting for its on-paste handlers";

/// Who handles the waiting paste, or the error for a call made with none.
fn waiting_paste(run: &mut RunState<'_>) -> Result<PasteAudience, String> {
    run.host
        .live()?
        .edits()?
        .paste_audience()
        .ok_or_else(|| NO_PASTE.to_owned())
}

/// Starts finishing the paste the last call parked. `false` when none is
/// parked, for a host with no `EditHost`, and where the session may not
/// make a live write, whose refusal the session records without raising.
pub(crate) fn start_paste_finish(run: &mut RunState<'_>) -> bool {
    run.host
        .live_write()
        .and_then(|writes| writes.edits())
        .is_ok_and(|edits| edits.start_paste_finish())
}

/// `(plugin file)` for every plugin entry waiting to activate on the hook
/// the waiting paste's handlers register on.
pub(crate) fn paste_event_plugins(run: &mut RunState<'_>) -> Result<Vec<(String, String)>, String> {
    let audience = waiting_paste(run)?;
    let entries = run.registries.lazy_registry.event_plugins(audience.event);
    Ok(entries
        .into_iter()
        .map(|id| (id.plugin.to_string(), id.file.as_str().to_owned()))
        .collect())
}

/// What the waiting paste asks its handlers. It keeps the handlers the
/// paste reaches, in registration order, for [`enter_paste_handler`].
pub(crate) fn paste_plan(run: &mut RunState<'_>) -> Result<PastePlan, String> {
    let audience = waiting_paste(run)?;
    let question = run
        .host
        .live()?
        .edits()?
        .paste_question()
        .ok_or_else(|| NO_PASTE.to_owned())?;
    run.paste_handlers = run
        .registries
        .hooks
        .matching(
            audience.event,
            None,
            Audience::Seeing(audience.language.as_deref()),
        )
        .map(|entry| entry.handler.clone())
        .collect();
    Ok(PastePlan {
        pane: question.pane,
        requests: question.requests,
        handlers: run.paste_handlers.len(),
    })
}

/// Enters the frame that runs the `i`th handler [`paste_plan`] found as the
/// code that registered it, read-only until the frame is left. Returns the
/// handler's procedure and the frame's depth.
pub(crate) fn enter_paste_handler(
    run: &mut RunState<'_>,
    i: usize,
) -> Result<(Rooted, usize), String> {
    let (proc, owner) = run
        .paste_handlers
        .get(i)
        .map(|h| (h.proc().clone(), Rc::clone(&h.provenance().owner)))
        .ok_or_else(|| format!("the waiting paste has no on-paste handler {i}"))?;
    let depth = run.host.enter_paste_handler_call(owner);
    Ok((proc, depth))
}

/// Reports `message` about the on-paste handler whose frame is open, as an
/// error naming the code that registered it.
pub(crate) fn paste_handler_failed(run: &mut RunState<'_>, message: &str) {
    let owner = run.owner().to_string();
    run.log(
        Severity::Error,
        format!("on-paste handler from {owner}: {message}"),
    );
}

/// Whether the answer of the handler whose frame is open stands: true when
/// the handler made no write the frame refused and `answer` is `Ok`. `Err`
/// carries the text of an answer that is neither a string nor `#f`. A
/// refused write or a bad answer is reported and does not stand, the text
/// left as it is.
pub(crate) fn paste_result(run: &mut RunState<'_>, answer: Result<(), String>) -> bool {
    if let Some(refused) = run.host.take_refusal() {
        paste_handler_failed(run, &refused);
        return false;
    }
    match answer {
        Ok(()) => true,
        Err(shown) => {
            paste_handler_failed(run, &format!("returned {shown}, not a string or #f"));
            false
        }
    }
}

/// Lands the waiting paste with `answers`, the handlers' text per
/// selection (`None`: its own).
pub(crate) fn apply_paste(
    run: &mut RunState<'_>,
    answers: Vec<Option<String>>,
) -> Result<(), String> {
    let landed = run.host.live_write()?.edits()?.apply_paste(answers);
    run.paste_handlers.clear();
    landed.ok_or_else(|| NO_PASTE.to_owned())?
}
