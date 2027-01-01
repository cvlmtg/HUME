//! `EditorEvent`: the editor's own vocabulary of "something happened worth
//! telling subscribers about". SSOT for which events exist, their typed Rust
//! payloads, and their script-facing names/arg shapes; `hume-scripting` never
//! compiles in this type, only the `&str` names and `ScriptValue` args
//! produced here (see `hume_scripting::host::EventHost`).

use hume_core::OptionValue;
use hume_core::{BufferId, BufferTarget, PaneRef};
use hume_editing::hunk::ChangeHunk;
use hume_platform::path::AbsolutePath;
use hume_scripting::host::{EventShape, EventSubject, RunSubject};
use hume_scripting::json::JsonHandle;
use hume_scripting::{ScriptValue, ServerRef};
use std::rc::Rc;

use super::Mode;

/// Something that happened in the editor, carrying whatever payload its
/// script handlers (and, for a growing subset, Rust-side reactions) need.
///
/// `into_script_args` is the single place a variant's fields become
/// `ScriptValue`s; see its doc for why arg construction lives there and not
/// at the raise site.
// All variants share the `On` prefix, matching the `on-buffer-open` Scheme naming
// convention. The lint wants dissimilar prefixes; we intentionally override it.
#[allow(clippy::enum_variant_names)]
#[derive(Debug)]
pub(in crate::editor) enum EditorEvent {
    OnBufferOpen {
        buffer: BufferId,
    },
    /// `language` is the one the buffer's plugins were last told of
    /// (`Buffer::plugin_view`), read before the buffer's slot is freed: it
    /// decides which plugins see the close. `folder` is the folder of the
    /// file a closed buffer held, read then too, which restricts the
    /// handlers as the buffer did. `None` for a buffer that had no file, and
    /// for one that stays open and only leaves a language.
    OnBufferClose {
        buffer: BufferId,
        language: Option<Rc<str>>,
        folder: Option<AbsolutePath>,
    },
    OnBufferSave {
        buffer: BufferId,
    },
    /// Fires when the focused pane's buffer changes: a diff taken inside
    /// `Editor::settle()`'s fixpoint against `EditorState::last_entered_buffer`,
    /// not a hook on any individual switch primitive. `focused_buffer_id()` is
    /// a derived join of `view.focused_pane()` and `pane.buffer_id`, each
    /// written by its own chokepoint (`focus`, `switch_pane_to_buffer`), but no
    /// single one of those covers both, so neither alone can host the raise.
    /// Fires once at startup (the initial buffer entering focus) and once
    /// more per subsequent switch, coalescing a pane-focus move and a buffer
    /// switch in the same `settle()` pass into a single event. `target`'s
    /// pane is the focused pane at raise time; a buffer only "enters" by
    /// way of some pane showing it.
    OnBufferEnter {
        target: PaneRef,
    },
    /// Fires when the terminal regains focus, or the editor otherwise regains
    /// control of it (return from an inline shell command): every open
    /// buffer may have changed while the editor wasn't watching, not just the
    /// focused one. Payload-free by design: contrast `OnBufferEnter`, which
    /// names the one buffer that changed focus.
    OnFocusGained,
    /// Fires when the user answers whether a folder is trusted. No payload:
    /// an answer covers every folder below it, so a handler asks
    /// `(trust-folder? …)` about the ones it works in.
    OnTrustChanged,
    OnModeChanged {
        from: Mode,
        to: Mode,
    },
    /// Fires on every language transition (including round-trips and clears).
    /// `language` is the resolved name at raise time, not a `LanguageId`, since
    /// the id is a registry index and `:reload-config` can rebuild the
    /// registry before this drains, so resolving early is the only
    /// consistent read.
    ///
    /// For a buffer whose open was dispatched, the transition reaches a
    /// plugin whose `#:languages` it leaves as that buffer's close, and one
    /// whose `#:languages` it enters, the one it activates included, as
    /// this event then the buffer's open.
    OnLanguageSet {
        buffer: BufferId,
        language: Option<Rc<str>>,
    },
    /// Fires when a server is `Running` for a buffer attached to it: for
    /// every attached buffer when the server's handshake completes, for
    /// each buffer that attaches later while it stays Running, again when
    /// the attachment's feature filter changes, and again after a
    /// `:reload-config` that keeps the attachment.
    OnLspAttach {
        buffer: BufferId,
        server: ServerRef,
    },
    /// Fires once per (buffer, server) detach: `:lsp-stop`/`:lsp-restart`,
    /// a server list or language change that drops the server. Closing the
    /// buffer fires `OnBufferClose` instead. The counterpart to
    /// `OnLspAttach`, so a plugin holding buffer-scoped state derived from
    /// that server (e.g. inlay hints) can refresh it from the servers that
    /// remain.
    OnLspDetach {
        buffer: BufferId,
        server: ServerRef,
    },
    /// Fires when the diagnostics stored for `buffer` may have changed: a
    /// drain batch that ingested a `publishDiagnostics` for it, a pull
    /// report, a server detaching or its filter changing, `:e!` dropping
    /// them, and a config reload replaying them. Payload-free by design;
    /// pull via `(buffer-diagnostics bid …)`.
    OnDiagnosticsChanged {
        buffer: BufferId,
    },
    /// Fires for each buffer `server` gives inlay hints to when it sends
    /// `workspace/inlayHint/refresh`: its hints changed in a way no edit or
    /// scroll of the buffer shows, such as after its analysis finished.
    OnInlayHintsRefresh {
        buffer: BufferId,
        server: ServerRef,
    },
    /// Fires when the lines a pane shows change (scroll, resize, an edit
    /// that moves the EOF-clamped end, a buffer switch, its scope header
    /// rows changing), debounced (`hook-viewport-debounce-ms`) so a burst
    /// fires once. `lines.visible` reaches the hook as the value
    /// `pane-viewport-range` returns, and `lines.headers` as a list of ranges in
    /// that shape, one line each, top row first.
    /// `target`'s pane is the pane whose viewport actually scrolled, not
    /// necessarily the focused one.
    OnViewportChanged {
        target: PaneRef,
        lines: super::geometry::ShownLines,
    },
    /// Fires in Insert mode after a registered trigger char (see
    /// `set-hook-triggers!`) has been inserted into the buffer, once per
    /// hook name [`EditorState::triggered_by`](super::EditorState::triggered_by)
    /// finds for that char in the buffer, so two sources sharing a char each
    /// get their own fire. `target`'s pane is the focused pane at raise time
    /// (Insert mode only ever types into it).
    OnTriggerChar {
        target: PaneRef,
        ch: char,
        source: String,
    },
    /// Fires after `completion-accept!` applies the item's main `textEdit`
    /// (or `insertText` fallback), `additionalTextEdits`, and (if needed)
    /// `completionItem/resolve`. Rust owns all three atomically, so this is
    /// a plain extension point for anything the completion store doesn't
    /// itself parse (e.g. `command`), not a place that needs to apply edits.
    /// `item` is the accepted `CompletionItem`'s raw JSON as a `JsonHandle`
    /// (built at the one queue site, `session/accept.rs`) rather than a bare
    /// `Arc<Value>`: a handle shares the same underlying `Arc` just as
    /// cheaply, and keeps the item's `WireOrigin` tag alive for a handler
    /// that reads a position back out of it. `target`'s pane is the
    /// completion session's own pane, not necessarily the focused one at
    /// fire time.
    OnCompletionAccept {
        target: PaneRef,
        item: JsonHandle,
    },
    /// Fires for a server notification HUME doesn't handle itself (it
    /// handles `window/logMessage`, `window/showMessage`, `$/progress`, and
    /// `publishDiagnostics`). `server` is the sending server. `params`
    /// crosses as a JSON handle tagged with `origin` (the server
    /// and its position encoding), so a handler can read a wire position
    /// out of it. A `register-hook!` handler sees every method; a
    /// `register-lsp-notification-hook!` one only the methods it lists.
    OnLspNotification {
        server: ServerRef,
        method: String,
        params: std::sync::Arc<serde_json::Value>,
        origin: hume_scripting::json::WireOrigin,
    },
    /// Fires when a buffer's text changes: user edits, undo, redo, `:e!`
    /// reload, and read-only view refreshes (`[messages]` following the log,
    /// `:plugin-status`) alike, all of which bump the buffer text's generation. Raised
    /// by diffing the text generation against a per-buffer `announced_generation`
    /// baseline at a drain observation point (`Editor::detect_text_changed`,
    /// `BufferStore::take_text_changed`), not from `Buffer::install` itself,
    /// since `Buffer` has no path to the event queue, the same reason
    /// `OnBufferEnter` is raised via a diff rather than a raise site.
    /// Consequently this
    /// **coalesces**: several mutations to the same buffer observed by one
    /// pass of `drain_pending_work`'s fixpoint (detection runs at the top of
    /// every pass, so at least once per `settle()`) fire exactly one event,
    /// not one per mutation.
    ///
    /// Never fires for: a no-op undo at the history root; an edit refused by
    /// the read-only guard; an edit, insert/paste session, `:e!` reload or
    /// `[messages]` rebuild whose composed `ChangeSet` is the identity
    /// transform (`Buffer::apply_edit*`, `commit_edit_group`,
    /// `replace_text_recorded` and `follow_view_change` all skip the mutation (or
    /// the revision that would make undo replay one) entirely in that case,
    /// specifically so this doesn't fire for one). Does fire, unconditionally and with no
    /// identity check, for every `:plugin-status`/`:lsp-status` refresh of an
    /// already-open view buffer, even a byte-identical one; a handler that
    /// resolves the buffer's path must handle `#f` (these buffers have none).
    /// See `Buffer::announced_generation`'s doc.
    ///
    /// `changes` is `Buffer::changes_since` the text the buffer's previous
    /// event announced: hunks with that text on the old side and the text at
    /// detection on the new side, `None` when the buffer cannot say (a view
    /// refresh, a change log that keeps no step that far back, or changed
    /// lines too large to report). A handler that edits the buffer moves it
    /// past the new side for the handlers after it, and the next event
    /// reports that edit.
    OnTextChanged {
        buffer: BufferId,
        changes: Option<Vec<ChangeHunk>>,
    },
    /// Fires when a buffer's undo history changes: a revision recorded (an
    /// edit, an Insert or paste session ending, an `:e!` reload), an undo,
    /// redo or jump to another revision, an `undo-levels` trim, or a write that
    /// moves the saved revision. Unlike `OnTextChanged` it also fires for a walk whose net change to the text
    /// is nothing, such as undoing an insert together with its later delete,
    /// and never fires for text changes that record no revision (a view
    /// buffer's refresh). Raised by diffing a per-buffer baseline at the same drain observation point as
    /// `OnTextChanged` (`Editor::detect_history_changed`,
    /// `BufferStore::take_history_changed`, over a `HistoryMark` of the
    /// `change_seq` and the saved revision), so it coalesces the same way.
    OnUndoHistoryChanged {
        buffer: BufferId,
    },
    /// Fires when a buffer's committed syntax tree changes: its first parse,
    /// each reparse, and a detach or re-attach. A handler for a buffer that
    /// has a tree can read it with `syntax-captures`. Raised by diffing
    /// `Syntax::committed_gen` against a per-buffer `announced_syntax`
    /// baseline (`Editor::detect_syntax_changed`,
    /// `BufferStore::take_syntax_changed`) after each parse install, so a
    /// parse that lands while the editor is idle fires with no further
    /// input, on the next pass of the run loop. Several installs between two
    /// observations coalesce into one event.
    OnSyntaxChanged {
        buffer: BufferId,
    },
    /// Fires after a successful `:set global`/`set-option!`/`:theme` write.
    /// `settings::ops::apply_global` is the single production path every one
    /// of those funnels through, so this is the one place to raise it.
    /// Buffer-scoped overrides (`:set`/`set-buffer-option!` without
    /// `global`) don't raise this: the payload has no `BufferId` to name,
    /// and `apply_buffer_target` has no per-key resync effects to piggyback
    /// on (see its doc). `value` is the setting's new value as
    /// `(get-option key)` reports it: a bool, integer, string, list of
    /// strings, or the statusline's sections hashmap.
    OnOptionChanged {
        key: String,
        value: OptionValue,
    },
}

/// An event whose raiser waits for its handlers. Kept out of `EditorEvent`
/// so it cannot be queued: only `SchemeHost::fire_held_hook` delivers it.
#[derive(Debug)]
pub(in crate::editor) enum HeldEvent {
    /// Fires before a write to the buffer's own file, with the write parked
    /// until every handler is done (`before_save`). A handler taking one
    /// argument is done when it returns; one that also takes `done` is done
    /// when it calls `(done)`. Not raised for a write that cannot reach the
    /// buffer's own file. `target` carries the pane that asked for the write
    /// when it still shows the buffer as the event is raised, and no pane
    /// otherwise (`:wa` on a buffer it is not showing): the handler's first
    /// argument is a pane value in the first case and a buffer value in the
    /// second.
    OnBeforeBufferSave { target: BufferTarget },
}

impl HeldEvent {
    /// The args each handler gets ahead of `done`.
    pub(in crate::editor) fn into_script_args(self) -> Vec<ScriptValue> {
        match self {
            HeldEvent::OnBeforeBufferSave { target } => vec![match target.pane_ref() {
                Some(pane) => ScriptValue::Pane(pane),
                None => ScriptValue::Buffer(target.buffer()),
            }],
        }
    }
}

impl EditorEvent {
    /// What the runs of this event's handlers are about besides the file in
    /// view: the folder of the file a close left, else the event's buffer.
    pub(in crate::editor) fn subject(&self) -> Option<RunSubject> {
        match self {
            EditorEvent::OnBufferClose {
                folder: Some(folder),
                ..
            } => Some(RunSubject::Folder(folder.clone())),
            _ => self
                .handle()
                .map(|target| RunSubject::Buffer(target.buffer())),
        }
    }

    /// The buffer (and, where the variant carries one, pane) this event
    /// concerns, if any: `None` for a buffer-less event (`OnFocusGained`,
    /// `OnModeChanged`, `OnOptionChanged`, `OnTrustChanged`). A buffer-only variant wraps its
    /// `buffer` in [`BufferTarget::buffer_only`] rather than exposing it bare,
    /// so every caller checking event staleness (`Editor::run_pending_batch`)
    /// runs the same liveness check regardless of which shape a given
    /// variant happens to carry. Exhaustive match, no `_` arm: a future
    /// variant must be added here explicitly or this fails to compile, the same
    /// discipline `Editor::react_to_event`'s own match uses, for the same
    /// reason (a forgotten variant should be a compile error, not a silent
    /// `None`).
    pub(in crate::editor) fn handle(&self) -> Option<BufferTarget> {
        match self {
            EditorEvent::OnBufferOpen { buffer }
            | EditorEvent::OnBufferClose { buffer, .. }
            | EditorEvent::OnBufferSave { buffer }
            | EditorEvent::OnLanguageSet { buffer, .. }
            | EditorEvent::OnLspAttach { buffer, .. }
            | EditorEvent::OnLspDetach { buffer, .. }
            | EditorEvent::OnDiagnosticsChanged { buffer }
            | EditorEvent::OnInlayHintsRefresh { buffer, .. }
            | EditorEvent::OnTextChanged { buffer, .. }
            | EditorEvent::OnUndoHistoryChanged { buffer }
            | EditorEvent::OnSyntaxChanged { buffer } => Some(BufferTarget::buffer_only(*buffer)),
            EditorEvent::OnBufferEnter { target }
            | EditorEvent::OnViewportChanged { target, .. }
            | EditorEvent::OnTriggerChar { target, .. }
            | EditorEvent::OnCompletionAccept { target, .. } => Some((*target).into()),
            EditorEvent::OnFocusGained
            | EditorEvent::OnModeChanged { .. }
            | EditorEvent::OnOptionChanged { .. }
            | EditorEvent::OnTrustChanged
            | EditorEvent::OnLspNotification { .. } => None,
        }
    }

    /// The key a keyed hook handler filters on: an LSP notification's
    /// method, matched against `register-lsp-notification-hook!`'s methods.
    /// `None` for every other event, which only unkeyed handlers receive.
    /// Exhaustive match for the same reason as `handle`.
    pub(in crate::editor) fn hook_key(&self) -> Option<&str> {
        match self {
            EditorEvent::OnLspNotification { method, .. } => Some(method),
            EditorEvent::OnBufferOpen { .. }
            | EditorEvent::OnBufferClose { .. }
            | EditorEvent::OnBufferSave { .. }
            | EditorEvent::OnBufferEnter { .. }
            | EditorEvent::OnFocusGained
            | EditorEvent::OnModeChanged { .. }
            | EditorEvent::OnLanguageSet { .. }
            | EditorEvent::OnLspAttach { .. }
            | EditorEvent::OnLspDetach { .. }
            | EditorEvent::OnDiagnosticsChanged { .. }
            | EditorEvent::OnInlayHintsRefresh { .. }
            | EditorEvent::OnViewportChanged { .. }
            | EditorEvent::OnTriggerChar { .. }
            | EditorEvent::OnCompletionAccept { .. }
            | EditorEvent::OnOptionChanged { .. }
            | EditorEvent::OnTrustChanged
            | EditorEvent::OnTextChanged { .. }
            | EditorEvent::OnUndoHistoryChanged { .. }
            | EditorEvent::OnSyntaxChanged { .. } => None,
        }
    }

    /// The Trace line reported when no handler takes this event, for the
    /// events where that is worth surfacing. Exhaustive match for the same
    /// reason as `handle`.
    pub(in crate::editor) fn unhandled_trace(&self) -> Option<String> {
        match self {
            EditorEvent::OnLspNotification { server, method, .. } => {
                Some(format!("{}: unhandled notification {method}", server.name))
            }
            EditorEvent::OnBufferOpen { .. }
            | EditorEvent::OnBufferClose { .. }
            | EditorEvent::OnBufferSave { .. }
            | EditorEvent::OnBufferEnter { .. }
            | EditorEvent::OnFocusGained
            | EditorEvent::OnModeChanged { .. }
            | EditorEvent::OnLanguageSet { .. }
            | EditorEvent::OnLspAttach { .. }
            | EditorEvent::OnLspDetach { .. }
            | EditorEvent::OnDiagnosticsChanged { .. }
            | EditorEvent::OnInlayHintsRefresh { .. }
            | EditorEvent::OnViewportChanged { .. }
            | EditorEvent::OnTriggerChar { .. }
            | EditorEvent::OnCompletionAccept { .. }
            | EditorEvent::OnOptionChanged { .. }
            | EditorEvent::OnTrustChanged
            | EditorEvent::OnTextChanged { .. }
            | EditorEvent::OnUndoHistoryChanged { .. }
            | EditorEvent::OnSyntaxChanged { .. } => None,
        }
    }
}

/// Pairs each `EditorEvent` and `HeldEvent` variant with its script-facing
/// name, the number of args its handlers get and its `EventSubject`, once,
/// and generates both
/// `name` matches, `EVENT_NAMES` and `EVENT_SHAPES` from those lists.
/// Still an explicit table of names (string literals, or a const for one
/// the write path asks for without an event), not a PascalCase→kebab-case
/// computation: writing each name out means a variant rename can never
/// silently rename the script-facing event too; this macro only removes
/// writing each entry twice. A held entry's count is of the args its
/// handlers get ahead of `done`.
///
/// A filtering entry names a hook with no variant: the editor calls its
/// handlers while an action runs and uses what they return, so it is never
/// queued or held.
///
/// A variant not listed here would make `name`'s match non-exhaustive and
/// fail to compile, so with every variant script-visible, this is an
/// exhaustive match written once. A future internal-only (Rust-only, no
/// script-facing name) variant is out of scope for this macro as written;
/// give `name` an `Option` return and extend it with a `$variant:ident` arm
/// (no `=> $name`) mapping to `None` if one appears.
macro_rules! editor_event_names {
    (
        queued { $($variant:ident => $name:tt ($args:literal, $subject:ident)),+ $(,)? }
        held { $($held_variant:ident => $held_name:tt ($held_args:literal, $held_subject:ident)),+ $(,)? }
        filtering { $($filter_name:tt ($filter_args:literal, $filter_subject:ident)),+ $(,)? }
    ) => {
        impl EditorEvent {
            /// The Scheme symbol name for this event. An exhaustive match
            /// (generated by `editor_event_names!`) rather than a table
            /// lookup: every variant's name is compiler-checked, not just
            /// checked by a test.
            pub(in crate::editor) fn name(&self) -> &'static str {
                match self {
                    $(EditorEvent::$variant { .. } => $name,)+
                }
            }
        }

        impl HeldEvent {
            /// The Scheme symbol name for this event.
            pub(in crate::editor) fn name(&self) -> &'static str {
                match self {
                    $(HeldEvent::$held_variant { .. } => $held_name,)+
                }
            }
        }

        /// Every script-visible event name. Backs `EventHost::known_event_names`,
        /// consulted by `register-hook!` and `declare-plugin!`'s `#:events` to
        /// validate names without `hume-scripting` compiling in `EditorEvent`.
        const EVENT_NAMES: &[&str] = &[$($name,)+ $($held_name,)+ $($filter_name,)+];

        /// What each event hands its handlers and what it is about, by
        /// name.
        const EVENT_SHAPES: &[(&str, EventShape)] = &[
            $((
                $name,
                EventShape { args: $args, held: false, subject: EventSubject::$subject },
            ),)+
            $((
                $held_name,
                EventShape { args: $held_args, held: true, subject: EventSubject::$held_subject },
            ),)+
            $((
                $filter_name,
                EventShape { args: $filter_args, held: false, subject: EventSubject::$filter_subject },
            ),)+
        ];
    };
}

/// Named so the write path can ask for handlers without an event in hand.
pub(in crate::editor) const BEFORE_BUFFER_SAVE: &str = "on-before-buffer-save";

/// Its handlers rewrite a paste's text before it lands (`paste_plan`).
pub(in crate::editor) const ON_PASTE: &str = "on-paste";

editor_event_names! {
    queued {
        OnBufferOpen => "on-buffer-open" (1, Buffer),
        OnBufferClose => "on-buffer-close" (1, Buffer),
        OnBufferSave => "on-buffer-save" (1, Buffer),
        OnBufferEnter => "on-buffer-enter" (1, Buffer),
        OnFocusGained => "on-focus-gained" (0, Editor),
        OnTrustChanged => "on-trust-changed" (0, Editor),
        OnModeChanged => "on-mode-changed" (2, Editor),
        OnLanguageSet => "on-language-set" (2, Buffer),
        OnLspAttach => "on-lsp-attach" (2, Buffer),
        OnLspDetach => "on-lsp-detach" (2, Buffer),
        OnDiagnosticsChanged => "on-diagnostics-changed" (1, Buffer),
        OnInlayHintsRefresh => "on-inlay-hints-refresh" (2, Buffer),
        OnViewportChanged => "on-viewport-changed" (3, Buffer),
        OnTriggerChar => "on-trigger-char" (3, Buffer),
        OnCompletionAccept => "on-completion-accept" (2, Buffer),
        OnLspNotification => "on-lsp-notification" (3, Editor),
        OnOptionChanged => "on-option-changed" (2, Editor),
        OnTextChanged => "on-text-changed" (2, Buffer),
        OnUndoHistoryChanged => "on-undo-history-changed" (1, Buffer),
        OnSyntaxChanged => "on-syntax-changed" (1, Buffer),
    }
    held {
        OnBeforeBufferSave => BEFORE_BUFFER_SAVE (1, Buffer),
    }
    filtering {
        ON_PASTE (3, Buffer),
    }
}

impl EditorEvent {
    /// The single definition of every event's script arg shape: the SSOT
    /// the hook tables of `user-manual/docs/reference/plugin-api/hooks.md` and
    /// `user-manual/docs/writing-plugins/hooks.md` mirror.
    /// Called at drain, after the `has_hook_handlers` early-exit, so an
    /// event nobody subscribes to never builds its args.
    pub(in crate::editor) fn into_script_args(self) -> Vec<ScriptValue> {
        match self {
            EditorEvent::OnBufferOpen { buffer }
            | EditorEvent::OnBufferClose { buffer, .. }
            | EditorEvent::OnBufferSave { buffer }
            | EditorEvent::OnDiagnosticsChanged { buffer }
            | EditorEvent::OnUndoHistoryChanged { buffer }
            | EditorEvent::OnSyntaxChanged { buffer } => {
                vec![ScriptValue::Buffer(buffer)]
            }
            EditorEvent::OnTextChanged { buffer, changes } => {
                vec![
                    ScriptValue::Buffer(buffer),
                    changes.map_or(ScriptValue::ABSENT, ScriptValue::Hunks),
                ]
            }
            EditorEvent::OnBufferEnter { target } => vec![ScriptValue::Pane(target)],
            EditorEvent::OnFocusGained | EditorEvent::OnTrustChanged => vec![],
            EditorEvent::OnModeChanged { from, to } => {
                vec![
                    ScriptValue::Symbol(mode_name(from)),
                    ScriptValue::Symbol(mode_name(to)),
                ]
            }
            EditorEvent::OnLanguageSet { buffer, language } => {
                vec![
                    ScriptValue::Buffer(buffer),
                    ScriptValue::String(language.as_deref().unwrap_or("").to_owned()),
                ]
            }
            EditorEvent::OnLspAttach { buffer, server }
            | EditorEvent::OnLspDetach { buffer, server }
            | EditorEvent::OnInlayHintsRefresh { buffer, server } => {
                vec![ScriptValue::Buffer(buffer), ScriptValue::Server(server)]
            }
            EditorEvent::OnViewportChanged { target, lines } => {
                vec![
                    ScriptValue::Pane(target),
                    ScriptValue::LineRange(lines.visible),
                    ScriptValue::List(lines.header_ranges().map(ScriptValue::LineRange).collect()),
                ]
            }
            EditorEvent::OnTriggerChar { target, ch, source } => {
                vec![
                    ScriptValue::Pane(target),
                    ScriptValue::Char(ch),
                    ScriptValue::String(source),
                ]
            }
            EditorEvent::OnCompletionAccept { target, item } => {
                vec![ScriptValue::Pane(target), ScriptValue::JsonHandle(item)]
            }
            EditorEvent::OnOptionChanged { key, value } => {
                vec![ScriptValue::String(key), ScriptValue::Setting(value)]
            }
            EditorEvent::OnLspNotification {
                server,
                method,
                params,
                origin,
            } => {
                vec![
                    ScriptValue::Server(server),
                    ScriptValue::String(method),
                    ScriptValue::Json {
                        value: params,
                        origin,
                    },
                ]
            }
        }
    }
}

pub(in crate::editor) fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Normal => "normal",
        Mode::Insert => "insert",
        Mode::Extend => "extend",
        Mode::Command => "command",
        Mode::Search => "search",
        Mode::Sift => "sift",
    }
}

pub(crate) fn known_event_names() -> &'static [&'static str] {
    EVENT_NAMES
}

pub(crate) fn event_shape(name: &str) -> Option<EventShape> {
    EVENT_SHAPES
        .iter()
        .find(|(event, _)| *event == name)
        .map(|&(_, shape)| shape)
}

mod pump;
mod queue;

pub(in crate::editor) use queue::{CallGuard, PendingWork};

#[cfg(test)]
mod tests;
