//! The `Command` layer: the `:`-prompt minibuffer mode.

use hume_engine::pipeline::ScreenLayout;
use hume_engine::types::EditorMode;

use super::super::asker::Asker;
use super::super::completion::CommandLineHelp;
use super::super::dispatch::unknown_command_text;
use super::super::error::CommandError;
use super::super::minibuf::history::HistoryKind;
use super::super::minibuf::{self, MiniBuffer, MiniBufferEvent, MinibufView, PromptCompletion};
use super::super::registry::{Takes, TypedBody};
use super::super::replay::WaitingInput;
use super::super::{Editor, commands};
use super::stack::{InputEvent, Layer, LayerHandler, LayerRef, PasteHandler};

pub(in crate::editor) struct CommandLayer {
    pub(in crate::editor) minibuf: MiniBuffer,
    /// The check this line passed as it opened.
    _input: WaitingInput,
}

impl CommandLayer {
    pub(in crate::editor) fn new(input: WaitingInput) -> Self {
        Self {
            minibuf: MiniBuffer::new(
                ":",
                Some(PromptCompletion::CommandLine),
                HistoryKind::Command,
            ),
            _input: input,
        }
    }
}

impl Layer for CommandLayer {
    fn snapshot_mut(&mut self) -> Option<&mut super::PaneSnapshot> {
        None
    }

    fn handler(&self) -> LayerHandler {
        command_input
    }
    fn paste_handler(&self) -> PasteHandler {
        minibuf::paste_line
    }
    fn mode(&self) -> Option<EditorMode> {
        Some(EditorMode::Command)
    }
    fn minibuf(&self) -> Option<&MiniBuffer> {
        Some(&self.minibuf)
    }
    fn minibuf_mut(&mut self) -> Option<&mut MiniBuffer> {
        Some(&mut self.minibuf)
    }
}

impl Editor {
    /// Write what sits above the command line into its shared slots: the
    /// open minibuffer completion session's menu, or while no session shows
    /// one (none is open, or its source has not answered), the `:` line's
    /// live help ([`EditorState::command_line_help`]), either a
    /// menu or a command's help box. The menu is the same widget as
    /// [`Self::sync_menu_view`]/[`Self::sync_completion_menu_view`]
    /// (unwrapped rows, selected-row styling), but anchored at the command
    /// line in the statusline row rather than a buffer cursor, over any
    /// bottom band. A `Buffer`-target session renders through
    /// [`Self::sync_completion_menu_view`] instead, into its own slot.
    /// A session whose menu has no room ([`NoRoom`](hume_ui::popup::NoRoom)) stays open undrawn:
    /// every key it takes writes into the line, so Tab still cycles the
    /// candidates where they can be seen. Nothing is drawn while a picker
    /// buries the prompt (`minibuf` is `None`): the picker takes the keys,
    /// and opening it dismissed any session.
    ///
    /// Called from `prepare_frame`'s overlay-sync step with the frame's
    /// layout and the minibuffer view it resolved, unlike its
    /// cursor-anchored siblings, which need the current frame's scroll
    /// result.
    ///
    /// [`EditorState::command_line_help`]: super::super::EditorState::command_line_help
    pub(in crate::editor) fn sync_command_line_views(
        &self,
        screen: &ScreenLayout,
        minibuf: Option<&MinibufView>,
    ) {
        let Some(minibuf) = minibuf else {
            debug_assert!(
                self.state.input.minibuf_completion().is_none(),
                "a `:` completion session sits on the prompt the statusline shows"
            );
            self.state.views.minibuf_completion.set_view(None);
            self.state.views.command_help.set_view(None);
            return;
        };
        let area = screen.area_above_statusline();
        let border = self.state.settings.popup_border;
        // Anchoring at the statusline row, one past `area`'s bottom, is what
        // places the box above it (the room below saturates to 0 there),
        // landing it on the rows just above the command line. The -1 pulls
        // the frame left so the box's first text column sits under the
        // line's byte `anchor`.
        let placement = |anchor: usize| hume_ui::popup::PopupPlacement {
            anchor: (minibuf.x_at(anchor).saturating_sub(1), area.bottom()),
            bounds: area,
            content_width: area.width,
        };
        // The visible window of a menu of `total` rows with `selected`
        // picked, under the byte `anchor` of the line.
        let window_at = |anchor: usize, total: usize, selected: Option<usize>| {
            hume_ui::menu::menu_window(total, selected, placement(anchor))
        };
        let session_menu = self.state.input.minibuf_completion().and_then(|session| {
            let anchor = session.menu_anchor_byte()?;
            Some(
                window_at(anchor, session.len(), session.selected()).map(|window| {
                    let rows = session.rows_in(window.range.clone());
                    hume_ui::menu::resolve_menu(&rows, &window, border)
                }),
            )
        });
        let (menu_view, help_view) = match session_menu {
            Some(menu) => (menu.ok(), None),
            None => match self.state.command_line_help() {
                Some(CommandLineHelp::Menu { anchor, rows }) => {
                    let view = window_at(anchor, rows.len(), None).map(|window| {
                        hume_ui::menu::resolve_menu(&rows[window.range.clone()], &window, border)
                    });
                    (view.ok(), None)
                }
                Some(CommandLineHelp::Command {
                    usage,
                    doc,
                    aliases,
                }) => {
                    let aliases =
                        (!aliases.is_empty()).then(|| format!("Aliases: {}", aliases.join(", ")));
                    let rest: Vec<&str> = [Some(doc.as_str()), aliases.as_deref()]
                        .into_iter()
                        .flatten()
                        .filter(|line| !line.is_empty())
                        .collect();
                    let mut text = usage;
                    if !rest.is_empty() {
                        text.push_str("\n\n");
                        text.push_str(&rest.join("\n"));
                    }
                    let content = hume_ui::popup::PopupContent::plain(&text);
                    let view =
                        hume_ui::popup::resolve_popup(&content, placement(0), 0, border).ok();
                    (None, view)
                }
                None => (None, None),
            },
        };
        let views = &self.state.views;
        views.minibuf_completion.set_view(menu_view);
        views.command_help.set_view(help_view);
    }
}

pub(in crate::editor) fn command_input(ed: &mut Editor, r: LayerRef, ev: InputEvent) {
    if let Some(event) = minibuf::command_line_input(ed, r, ev) {
        handle_command_event(ed, r, event);
    }
}

fn handle_command_event(ed: &mut Editor, r: LayerRef, event: MiniBufferEvent) {
    // No completion-dismiss calls in this function, on any arm: a
    // `MinibufCompletionLayer` sits *above* `Command` whenever a popup is open, and
    // `completion_input_minibuf` (`input_stack/completion.rs`) dismisses it
    // before falling through to whatever runs here. By the time any of
    // these arms sees an event, either no popup was open, or one already
    // was and just closed. One place enforces "any non-Tab key dismisses",
    // not one check repeated at every event site here.
    match event {
        MiniBufferEvent::Cancel
        | MiniBufferEvent::ConfirmEmpty
        | MiniBufferEvent::BackspaceOnEmpty => {
            ed.state.truncate_layers(&ed.view, r);
        }
        MiniBufferEvent::Confirm(raw) => {
            // Truncate before executing: the body below runs with the mode
            // layer already back at `Base`, so a `:cmd` that enters Insert
            // stays in Insert instead of being stomped back to Normal, and a
            // body calling `(prompt-show! …)` pushes `Prompt` on a clean stack
            // with no special case needed.
            ed.state.truncate_layers(&ed.view, r);
            let _ = execute_command_line(ed, &raw);
        }
        // An edit that empties the line keeps the minibuffer open: only a
        // Backspace on an empty line dismisses it, so deleting a one-char
        // typo doesn't close the prompt.
        MiniBufferEvent::Line(_) => {}
    }
}

/// Run the `:` line `raw` (its text without the leading `:`) and report its
/// error, which is also returned. At Confirm the `Command` layer (and its
/// minibuf) is already gone by the time this runs, per
/// truncate-before-execute.
fn execute_command_line(ed: &mut Editor, raw: &str) -> Result<(), CommandError> {
    run_command_line(ed, raw).inspect_err(|e| ed.report_error(e))
}

#[cfg(test)]
impl Editor {
    /// Run the `:` line `cmd_with_arg` (e.g. `"bd"`, `"e! path"`), with
    /// `extra_arg` appended after a space when given, as Confirm on the `:`
    /// line runs it. Reports an error as `:` does, and also returns it.
    pub(in crate::editor) fn execute_typed(
        &mut self,
        cmd_with_arg: &str,
        extra_arg: Option<&str>,
    ) -> Result<(), CommandError> {
        let line = match extra_arg {
            Some(arg) => format!("{cmd_with_arg} {arg}"),
            None => cmd_with_arg.to_owned(),
        };
        execute_command_line(self, &line)
    }
}

/// Run the `:` line, returning its error unreported.
fn run_command_line(ed: &mut Editor, input: &str) -> Result<(), CommandError> {
    let (cmd, force, arg) = parse_typed_command(input);

    // Bare line number `:42`: shorthand for `:goto 42`.
    // The parser leaves `cmd = ""` for digit-only input (a name can't start
    // with a digit, so `:42` → cmd="" arg=Some("42")).
    let line_number = arg.is_some_and(|a| {
        cmd.is_empty() && !force && !a.is_empty() && a.bytes().all(|b| b.is_ascii_digit())
    });
    let cmd = if line_number { "goto" } else { cmd };

    // `:` resolves only typed commands: an editor (key-bindable) command's
    // name is unreachable here; see `registry/mod.rs`'s module doc.
    let Some(tc) = ed.state.config.registry.get_typed(cmd) else {
        // An editor command's or a script function's name can hold chars a
        // typed name stops at (`lsp/hover`), so the line's first word is
        // what the kind hint is asked about when the registry knows it.
        let word = input.split_whitespace().next().unwrap_or(cmd);
        let named = if ed.state.config.registry.contains(word) {
            word
        } else {
            cmd
        };
        return Err(ed.unknown_command(named, unknown_command_text(cmd)));
    };

    let asker = Asker::user();
    let (name, body) = match &tc.body {
        TypedBody::Native { native, jump } => {
            let name = tc.name.clone();
            let (native, jump) = (*native, *jump);
            let input = native
                .takes()
                .accept(&name, arg, force, |a| expand_command_arg(ed, a))?;
            let fp = commands::FocusedPane::current(&ed.view);
            let run = |ed: &mut Editor| native.run(&name, ed, fp, &input, &asker);
            return match jump {
                Some(rule) => ed.with_jump(fp.pane(), rule, run),
                None => run(ed),
            };
        }
        TypedBody::Script(body) => (tc.name.clone(), body.clone()),
        // Activated before the refusal, which reads the lambda's arity, and
        // looked up again as typed: the plugin may define other aliases than
        // it declared.
        TypedBody::Lazy(plugin) => {
            let plugin = plugin.clone();
            ed.resolve_lazy_typed(&plugin, cmd)?
        }
    };
    let input = Takes::of_script(&body).accept(&name, arg, force, |a| expand_command_arg(ed, a))?;
    ed.run_typed_script_command(&name, body, &input, &asker)
}

// ── Typed-command helpers ─────────────────────────────────────────────────────

/// The command name past `input`'s leading whitespace (the grammar typed
/// commands are registered against, [`hume_scripting::command_name`]), one
/// optional trailing `!` consumed as `force`, and the byte offset in
/// `input` one past both. The one name rule Enter and Tab completion both
/// read, so completion never disagrees with what `run_command_line` would
/// run.
pub(in crate::editor) fn scan_command_name(input: &str) -> (&str, bool, usize) {
    let start = input.len() - input.trim_start().len();
    let name = hume_scripting::command_name::scan(&input[start..]);
    let name_end = start + name.len();
    let force = input[name_end..].starts_with('!');
    (name, force, name_end + usize::from(force))
}

/// Parse a typed-command string into `(cmd, force, arg)`: everything past
/// [`scan_command_name`]'s own offset is the argument (whitespace-trimmed).
/// Matches Vim's ex-parser so `:b#`, `:e!/path`, `:list-buffers`, and
/// `:w foo.txt` all parse correctly.
pub(in crate::editor) fn parse_typed_command(input: &str) -> (&str, bool, Option<&str>) {
    let (cmd, force, cmd_end) = scan_command_name(input);
    let rest = input[cmd_end..].trim();
    let arg = if rest.is_empty() { None } else { Some(rest) };
    (cmd, force, arg)
}

/// Expand `%` → focused buffer's path and `#` → alternate buffer's path in a
/// typed-command argument.
///
/// Only whole tokens (separated by ASCII spaces) are substituted, so filenames
/// containing `%` or `#` as part of a longer word pass through unchanged.
/// Spacing is preserved; returns a user-facing error on the first unresolved token.
///
/// Expands to the canonical `path`, not `display_path`: the result feeds
/// straight back into path resolution, which doesn't `~`-expand.
fn expand_command_arg(ed: &Editor, arg: &str) -> Result<String, CommandError> {
    let mut out = String::with_capacity(arg.len());
    for (i, token) in arg.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        match token {
            "%" => {
                let path = ed
                    .doc()
                    .path()
                    .ok_or_else(|| CommandError::transient("No file name"))?;
                out.push_str(&path.to_string_lossy());
            }
            "#" => {
                let alt_id = ed
                    .state
                    .buffers
                    .second_most_recent()
                    .ok_or_else(|| CommandError::transient("No alternate buffer"))?;
                let alt_path =
                    ed.state.buffers.get(alt_id).path().ok_or_else(|| {
                        CommandError::transient("Alternate buffer has no file name")
                    })?;
                out.push_str(&alt_path.to_string_lossy());
            }
            other => out.push_str(other),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
