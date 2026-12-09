//! Guards that force a compile error when a field is added to
//! `EditorState`/`Editor` without a reset classification for it; see the
//! two tests' own doc for how.

// `Editor::reset_config_state` resets `EditorState.config: ConfigState`
// wholesale (a field added there is reset with it; see
// `ConfigState`'s own doc), but every *other* field on `EditorState` (and
// on `Editor` itself, which `reset_config_state` also reaches directly for
// `lsp`/`timers`) needs a human decision: does
// `:reload-config` reset it too (like `settings`, via
// `settings::ops::reset_globals`), or does it survive untouched (buffers,
// panes, undo history, registers, …)?
//
// The two functions below are never called: each declares a local fn taking
// the struct by value and exhaustively destructures it with no `..`, so a
// field added or removed anywhere in `EditorState`/`Editor` is a *compile
// error* right here (an unknown or unmentioned field name) instead of
// silently defaulting to "survives", correct for most fields but wrong for
// one that should have reset. The classification itself (does the reset
// reach this field, and how) lives in the comment beside each one.

use super::*;

/// See the module doc above. `config` is exempt: `ConfigState`'s own
/// wholesale rebuild classifies itself (see that type's doc).
#[test]
fn editor_state_fields_are_classified() {
    #[allow(dead_code, unused_variables)]
    fn assert_exhaustive(e: EditorState) {
        let EditorState {
            dirs: _,         // preserved: resolved once at startup, not config
            library_wait: _, // preserved: each new scripting host reconnects it
            // config: clear_languages_all/clear_overrides_all reset
            // language + overrides; content, undo history, and
            // everything else survive
            buffers: _,
            parse_worker: _,                   // preserved
            parse_worker_disconnect_logged: _, // preserved
            clock: _,                          // preserved
            buffer_positions: _,               // preserved
            // config: LspState::reset_config clears registrations and
            // in-flight deliveries; running servers and the spinner survive
            lsp: _,
            config: _, // exempt; see ConfigState's own doc
            // config: reset_config_state → reset_input (drops
            // every mode layer's minibuf/completion/prompt-callback payload
            // along with the six overlay widgets, confirm/picker/menu/
            // drawer/completion/popup, and resets Base's extend flag and
            // sticky-popup slot)
            input: _,
            pending: _,             // preserved
            count: _,               // preserved
            registers: _,           // preserved
            kill_ring: _,           // preserved
            clipboard: _,           // preserved
            register_prefix: _,     // preserved
            should_quit: _,         // preserved
            terminate_exit_code: _, // preserved
            headless: _,            // preserved
            worker_panics: _,       // preserved
            status_msg: _,          // preserved
            summary_ttl: _,         // preserved
            // accounting: typed_reload_config diffs this before/after
            // the reset to decide whether to report success;
            // resetting it would defeat that
            message_log: _,
            // preserved: describes the `[messages]` text, which survives
            messages_view: _,
            // config: settings::ops::reset_globals rebuilds
            // EditorSettings wholesale
            settings: _,
            // config: settings::ops::reset_globals reinstalls the fallback
            // theme, which empties this
            shown_theme: _,
            last_find: _,                       // preserved
            focus: _,                           // preserved
            tabs: _,                            // preserved
            panes: _,                           // preserved
            history: _,                         // preserved
            force_full_redraw: _,               // preserved
            inline_output: _,                   // preserved
            visual_move_target_display_cols: _, // preserved
            // preserved: the settled change `.` replays; a reload only
            // forgets its pick payloads (`forget_script_payloads`)
            recording: _,
            // preserved: restored by the body, binding or callback that set it
            recording_scope: _,
            selection_recipe: _,         // preserved
            selection_recipe_touched: _, // preserved
            selection_group: _,          // preserved: `None`, as no session runs a reload
            pending_repeat: _,           // preserved
            paste_awaiting_handlers: _,  // preserved: `None`, as no paste waits across a reload
            // preserved: a run holds no script value; its shell and command
            // were read when it started
            pipe_runs: _,
            sift_reuse: _, // preserved: the next sift-within takes it
            sift_scans: _, // preserved: a test-only count
            // preserved: owned by `replay_dot`, which restores it on exit
            dot_replay: _,
            // preserved: never live across a reload (a keymap dispatch
            // never re-enters `init.scm`)
            paste_session: _, // preserved: end_focus_sessions already emptied it
            macros: _,        // preserved
            message_logged_this_input: _, // preserved
            // config: resync_config_state clears this so
            // detect_buffer_enter's diff re-raises OnBufferEnter for
            // the focused buffer
            last_entered_buffer: _,
            // config: reset_config_state releases every parked write, since
            // the `done` thunks it waits on went with the outgoing engine
            pending_writes: _,
            // config: reset_config_state re-baselines this to mode() after
            // its reset_input call, so detect_mode_change's diff
            // doesn't fire a phantom OnModeChange for a mode the fresh
            // hooks never observed
            last_observed_mode: _,
            mouse_drag: _,             // preserved
            cwd: _,                    // preserved
            startup_dir: _,            // preserved: where the run started
            views: _, // preserved: Arc views, self-healing per-frame regardless of config
            tabline_view: _, // preserved: self-healing per-frame regardless of config
            last_tabline_signature: _, // preserved
            wake: _,  // preserved: cross-thread waker infra, not config
        } = e;
    }
}

/// See the module doc above. `state`/`view` are exempt: `state:
/// EditorState` is governed by `editor_state_fields_are_classified`
/// above, and `view: EngineView` is a whole rendering-state struct from
/// another crate whose own config-relevant piece (`view.theme`) is
/// already covered by `settings::ops::reset_globals`'s doc.
#[test]
fn editor_fields_are_classified() {
    #[allow(dead_code, unused_variables)]
    fn assert_exhaustive(e: Editor) {
        let Editor {
            state: _, // exempt; see editor_state_fields_are_classified
            view: _,  // exempt; see this test's own doc
            // preserved: the probe result reset_config_state itself
            // reads to rebuild ConfigState's keymap with the same
            // kitty defaults
            kitty_enabled: _,
            // config: typed_reload_config drops this to None directly
            // (not via reset_config_state) right before
            // init_scripting rebuilds it
            scripting: _,
            // preserved: :reload-config must re-evaluate the source
            // the session booted from, not the default init.scm
            config_source: _,
            // config: reset_config_state cancels only the script-thunk
            // timers; native debounce and before-save timers survive
            timers: _,
            // preserved: indexes the native ViewportDebounce timers
            // that themselves survive the reset
            viewport_debounce: _,
            // preserved: indexes the native DiagnosticPullDebounce timers
            // that themselves survive the reset
            diagnostic_pull_debounce: _,
            last_shown_lines: _, // preserved
            // preserved: staleness after a reload is forced by
            // DecorationStores::reset bumping the generation
            // counter, not by resetting this map directly
            buffer_mirrors_synced: _,
            // preserved: Editor::run sets it On on entry and Off on
            // exit, and a :reload-config can only run from inside
            // that loop
            tui: _,
            // preserved: prepare_frame reconciles it lazily against
            // state.mouse_reporting() after a reload, same as any runtime
            // :set mouse/mouse-select change
            applied_mouse_mode: _,
            // preserved: state.cwd survives a reload, and so does what the
            // terminal was last told
            applied_cwd: _,
            // preserved: drained by apply_startup_positions at the
            // first settle, long before any :reload-config could run
            startup_positions: _,
            // preserved: a reload changes neither how the run started nor
            // whether `:save-session` started its session
            keeps_session: _,
            detached: _,            // preserved: pairs with state.wake
            input_backlog: _,       // preserved: input the user typed
            inline_pipe_console: _, // preserved
        } = e;
    }
}
