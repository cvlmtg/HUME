use hume_core::{BufferId, OnUnsaved, Severity};
use hume_engine::pipeline::Cycle;
use hume_platform::path::AbsolutePath;

use super::super::Editor;
use super::jump::goto_buffer_in_order;
use super::{FocusedPane, land_pane_at};
use crate::cli::PathPosition;
use crate::editor::buffer::{DiskCheckTrigger, ReloadError, lifecycle};
use crate::editor::error::CommandError;
use crate::editor::registry::{ArgError, ArgOrForceInput};
use crate::editor::scripting::NO_CONFIG_DIR;

// ── Multi-buffer typed commands ───────────────────────────────────────────────

/// `:e [path[:line[:col]]]`: open a file in the current window.
///
/// - No `path`: reload current file from disk (`:e!` discards unsaved changes).
///   On a new-file buffer (`:e` on a path that doesn't exist yet, not written
///   since) this is a no-op: there is nothing on disk to reload from.
/// - `path` given and already open: switch to the existing buffer.
/// - `path` given and not open: read from disk, open a new buffer, switch to it.
///   A `path` that doesn't exist on disk opens an empty buffer bound to it
///   instead of erroring: `:w` creates the file (Vim's `:e newfile` semantics).
/// - `path` may carry a trailing `:line[:col]` position, split the same way
///   as the CLI's `hume path:line:col` (`cli::split_path_position`).
///   Landing on the position centers the viewport, same as
///   `goto-location!`.
///
/// Dedup uses `find_by_path` on the file the path names (see
/// [`AbsolutePath::resolve`](hume_platform::path::AbsolutePath::resolve)), which a not-yet-existing path has too. `force` (`!`
/// suffix) belongs to the no-arg reload branch: it discards unsaved
/// changes, stops a pipe running in the buffer, and re-reads the file from
/// disk. Its shape takes no `!` with a path, since opening a file discards
/// nothing.
pub(in crate::editor) fn typed_edit(
    ed: &mut Editor,
    fp: FocusedPane,
    input: ArgOrForceInput<'_>,
) -> Result<(), CommandError> {
    match input {
        ArgOrForceInput::Arg(raw_arg) => {
            // An unsaved new-file buffer literally named `notes:12` must stay
            // reachable the same way a file on disk does, so the probe counts
            // open buffers too, on top of `cli::literal_path_on_disk`'s disk check.
            let literal_exists = |candidate: &str| {
                AbsolutePath::from_typed(candidate, &ed.state.cwd).is_ok_and(|typed| {
                    find_buffer_named(ed, &typed).is_some()
                        || crate::cli::literal_path_on_disk(&typed)
                })
            };
            let (path_str, pos) = crate::cli::split_path_position(raw_arg, literal_exists)
                .map_err(CommandError::transient)?;

            AbsolutePath::from_typed(path_str, &ed.state.cwd)
                .and_then(|typed| edit_file(ed, fp, typed, pos))
                .map_err(|e| CommandError::new(format!("{path_str}: {e}")))
        }
        ArgOrForceInput::Bare { force } => {
            // Reload current file. The history-preserving reload keeps the existing
            // Buffer: its text is swapped, and its file follows the fresh read.
            let doc = super::doc(&ed.state, &ed.view, fp.pane());
            // Nothing on disk to reload from yet: a reload here would just be a
            // no-op, so short-circuit before the dirty check rather than making
            // the user add `!` to force a reload that would discard edits for no
            // reason.
            if doc.is_new_file() {
                let name = doc.display_name();
                ed.report(
                    Severity::Info,
                    format!("{name}: new file, nothing to reload"),
                );
                return Ok(());
            }
            let on_unsaved = OnUnsaved::from_force(force);
            ed.run_stopping_pipes(force, |ed| ed.reload_from_file(fp, on_unsaved))
                .map_err(|error| match error {
                    ReloadError::NoFile => CommandError::transient("no file name"),
                    ReloadError::Unsaved(unsaved) => {
                        CommandError::transient(unsaved.message(&ed.state, ":e!"))
                    }
                    ReloadError::PipeRunning(running) => {
                        super::pipe_running_refusal(&ed.state, &ed.view, running, ":e!")
                    }
                    ReloadError::Read(e) => e,
                })
        }
    }
}

/// Shows the file `typed` names in pane `fp`, at `pos` when given, and
/// reports a file it had to open. A buffer already open for the file, one
/// whose file was deleted included, is reused without re-reading.
fn edit_file(
    ed: &mut Editor,
    fp: FocusedPane,
    typed: AbsolutePath,
    pos: Option<PathPosition>,
) -> std::io::Result<()> {
    let (bid, is_new) = lifecycle::open_or_dedup_and_notify(&mut ed.view, &mut ed.state, typed)?;
    let opened_msg = is_new.then(|| {
        let buf = ed.state.buffers.get(bid);
        Editor::new_file_open_msg(buf).unwrap_or_else(|| format!("Opened {}", buf.display_name()))
    });

    // `land_pane_at` does the only switch when a position is given, so
    // the jump the `:` dispatcher records starts in the buffer left behind.
    match pos {
        Some(pos) => {
            let target = crate::editor::pane_state::line_grapheme_to_cluster(
                ed.state.buffers.get(bid).text(),
                pos.line,
                pos.grapheme_col,
            );
            land_pane_at(&mut ed.state, &mut ed.view, fp.pane(), bid, target);
        }
        None => ed.enter_buffer(fp, bid),
    }
    if let Some(msg) = opened_msg {
        ed.report(Severity::Info, msg);
    }
    Ok(())
}

/// `:edit-config`: open the config file (see [`Editor::config_file`]) as `:e`
/// opens a path, so a missing one is an empty buffer that `:w` creates.
pub(in crate::editor) fn typed_edit_config(
    ed: &mut Editor,
    fp: FocusedPane,
) -> Result<(), CommandError> {
    let path = ed
        .config_file()
        .ok_or_else(|| CommandError::new(NO_CONFIG_DIR))?;
    AbsolutePath::from_path(&path, &ed.state.cwd)
        .and_then(|typed| edit_file(ed, fp, typed, None))
        .map_err(|e| CommandError::new(format!("{}: {e}", path.display())))
}

/// `:checktime`: check every open buffer against its backing file, right
/// now, without waiting for the next automatic trigger (terminal focus,
/// buffer-enter, return from an inline shell command). Silent when nothing
/// changed; otherwise reports/prompts like any other trigger, with one
/// exception: a buffer whose change the user already declined (`[k]eep`)
/// still gets a warning here: a direct "check now" request must never come
/// back silent just because an earlier prompt was dismissed. See
/// `DiskCheckTrigger::Explicit`. It takes no `!`: forcing a reload is what
/// the confirm's `[r]eload` choice (or `:e!`) is for.
pub(in crate::editor) fn typed_checktime(
    ed: &mut Editor,
    _fp: FocusedPane,
) -> Result<(), CommandError> {
    ed.check_all_disk_state(DiskCheckTrigger::Explicit);
    Ok(())
}

/// `:cd [path]`: change the working directory.
///
/// - No arg: change to `$HOME`.
/// - `path` given: `~` / env-var expansion applied first; relative paths
///   resolve against the editor's cwd.
pub(in crate::editor) fn typed_cd(
    ed: &mut Editor,
    _fp: FocusedPane,
    arg: Option<&str>,
) -> Result<(), CommandError> {
    let (label, target) = match arg.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => (s.to_owned(), AbsolutePath::from_typed(s, &ed.state.cwd)),
        None => {
            let home =
                hume_platform::dirs::home_dir().ok_or_else(|| CommandError::new("HOME not set"))?;
            (
                home.display().to_string(),
                AbsolutePath::from_path(&home, &ed.state.cwd),
            )
        }
    };

    let resolved = target
        .and_then(|target| ed.state.set_cwd(&target))
        .map_err(|e| CommandError::new(format!("{label}: {e}")))?;
    ed.report(
        Severity::Info,
        format!("cwd: {}", hume_platform::path::display_form(&resolved)),
    );
    Ok(())
}

/// `:pwd` / `:print-working-directory`: display the current working directory.
pub(in crate::editor) fn typed_pwd(ed: &mut Editor, _fp: FocusedPane) -> Result<(), CommandError> {
    ed.report(
        Severity::Info,
        hume_platform::path::display_form(&ed.state.cwd),
    );
    Ok(())
}

/// `:bd`: delete (close) the focused buffer.
///
/// If the buffer is dirty or a pipe runs in it and `force` is false,
/// returns an error; with `force` the run is stopped first. If it is the
/// only buffer, it is replaced with a scratch buffer.
pub(in crate::editor) fn typed_buffer_delete(
    ed: &mut Editor,
    fp: FocusedPane,
    force: bool,
) -> Result<(), CommandError> {
    let id = fp.bid(&ed.view);
    let on_unsaved = OnUnsaved::from_force(force);
    ed.run_stopping_pipes(force, |ed| {
        lifecycle::close_buffer_and_notify(&mut ed.view, &mut ed.state, id, on_unsaved)
    })
    .map_err(|refused| super::close_refusal(&ed.state, &ed.view, refused, ":bd!"))
}

/// `:b` / `:buffer`: switch to an open buffer by name, prefix, index, or full path.
///
/// Accepts four argument forms (tried in order):
/// 1. Numeric 1-based index matching `:ls` output.
/// 2. Absolute path (after `~`/env-var expansion), resolved via canonicalize
///    then looked up in the store.
/// 3. Exact display-name match (basename, `*scratch*` or `*scratch-N*`).
/// 4. Unique basename prefix.
pub(in crate::editor) fn typed_buffer(
    ed: &mut Editor,
    fp: FocusedPane,
    arg: &str,
) -> Result<(), ArgError> {
    let bid = resolve_buffer_arg(ed, arg)?;
    ed.enter_buffer(fp, bid);
    Ok(())
}

/// The open buffer for the file `typed` names.
///
/// Resolves `typed` as an open does ([`AbsolutePath::resolve`]), so a path
/// that doesn't yet exist on disk still matches an already-open new-file
/// buffer instead of opening a duplicate, and a path whose backing file has
/// since been deleted still matches the buffer that was reading it. A path
/// that cannot be resolved matches none.
fn find_buffer_named(ed: &Editor, typed: &AbsolutePath) -> Option<BufferId> {
    ed.state.buffers.find_by_path(&typed.resolve().ok()?)
}

/// Resolve a `:b` argument to a `BufferId`.  See [`typed_buffer`] for the
/// four-step resolution order.
fn resolve_buffer_arg(ed: &Editor, arg: &str) -> Result<BufferId, CommandError> {
    // Label used in ambiguity messages: full path when available, the
    // display name otherwise, which no other pathless buffer shares.
    // Unambiguous regardless of whether the collision was on basename or
    // prefix.
    let label = |id: BufferId| ed.state.buffers.get(id).display_path_or_name();

    // 0. `#`: the alternate buffer (Vim's `<C-^>` equivalent). Resolved by
    //    ID, not by path, so pathless buffers (scratch, [messages],
    //    [plugin-status]) remain reachable as the alternate.
    if arg == "#" {
        return ed
            .state
            .buffers
            .second_most_recent()
            .ok_or_else(|| CommandError::transient("no alternate buffer"));
    }

    // 1. Numeric 1-based index.
    if let Ok(n) = arg.parse::<usize>() {
        let idx = n
            .checked_sub(1)
            .ok_or_else(|| CommandError::transient(format!("no buffer at index {n}")))?;
        return ed
            .state
            .buffers
            .iter()
            .nth(idx)
            .map(|(id, _)| id)
            .ok_or_else(|| CommandError::transient(format!("no buffer at index {n}")));
    }

    // 2. Absolute path: match the open buffer for the file it names, which a
    //    buffer whose file was deleted still is.
    //    `~`/env-var expansion first, matching :e's handling (typed_edit):
    //    an ambiguity message's label can be a `~`-collapsed display_path, so
    //    retyping it verbatim must resolve the same way :e would.
    if hume_platform::path::is_absolute_typed(arg) {
        return AbsolutePath::from_typed(arg, &ed.state.cwd)
            .ok()
            .and_then(|typed| find_buffer_named(ed, &typed))
            .ok_or_else(|| CommandError::transient(format!("{arg}: not an open buffer")));
    }

    // 3. Exact display-name match.
    let exact: Vec<BufferId> = ed
        .state
        .buffers
        .iter()
        .filter(|(_, buf)| buf.display_name() == arg)
        .map(|(id, _)| id)
        .collect();
    match exact.len() {
        1 => return Ok(exact[0]),
        n if n > 1 => {
            let labels: Vec<_> = exact.iter().map(|&id| label(id)).collect();
            return Err(CommandError::transient(format!(
                "ambiguous buffer name '{arg}': {}",
                labels.join(", ")
            )));
        }
        _ => {} // fall through to prefix match
    }

    // 4. Unique basename-prefix match.
    let prefix_matches: Vec<BufferId> = ed
        .state
        .buffers
        .iter()
        .filter(|(_, buf)| buf.display_name().starts_with(arg))
        .map(|(id, _)| id)
        .collect();
    match prefix_matches.len() {
        0 => Err(CommandError::transient(format!(
            "no buffer matching '{arg}'"
        ))),
        1 => Ok(prefix_matches[0]),
        _ => {
            let labels: Vec<_> = prefix_matches.iter().map(|&id| label(id)).collect();
            Err(CommandError::transient(format!(
                "ambiguous prefix '{arg}': {}",
                labels.join(", ")
            )))
        }
    }
}

/// `:new` / `:n`: open a new empty scratch buffer in the focused pane.
pub(in crate::editor) fn typed_new(ed: &mut Editor, fp: FocusedPane) -> Result<(), CommandError> {
    lifecycle::open_scratch_on(&mut ed.state, &mut ed.view, fp.pane());
    Ok(())
}

/// `:bnext` / `:bn`: switch to the next buffer in open-order.
pub(in crate::editor) fn typed_bnext(ed: &mut Editor, fp: FocusedPane) -> Result<(), CommandError> {
    goto_buffer_in_order(&mut ed.state, &mut ed.view, fp.pane(), Cycle::Next);
    Ok(())
}

/// `:bprev` / `:bp`: switch to the previous buffer in open-order.
pub(in crate::editor) fn typed_bprev(ed: &mut Editor, fp: FocusedPane) -> Result<(), CommandError> {
    goto_buffer_in_order(&mut ed.state, &mut ed.view, fp.pane(), Cycle::Prev);
    Ok(())
}
