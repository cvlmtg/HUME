//! `pipe` runs in the editor: waiting for a run, landing its output, and
//! running in the background. Unix-only because every test runs `sh` or
//! names a file Windows refuses.

use super::super::pipe::{pipe_line_in, press_key};
use super::*;

use std::collections::VecDeque;
use std::io;
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::editor::frame::FRAME_GAP;
use crate::editor::pipe_run::{
    Detached, PipeEnd, PipeKind, PipeProgress, PipeRuns, RunId, WaitConsole, WaitEvent,
};
use crate::editor::replay::Answer;
use hume_platform::path::test_support::write_program;
use hume_platform::process::test_support::{ShellGate, logging_command, starts_and_peak};

// ── Waiting for a pipe run ───────────────────────────────────────────────────────

/// A console that waits like a detached run, handing out `events` first
/// once the run has drawn its first frame (the wait has no timeout then),
/// and records the progress each repaint showed and when it drew. It opens
/// each of `gates` the first time the repaints so far satisfy its
/// condition, and leaves `deferred` to the run loop.
struct ScriptedConsole {
    events: VecDeque<WaitEvent>,
    deferred: Vec<TerminalEvent>,
    detached: Detached,
    repaints: Vec<Shown>,
    painted_at: Vec<Instant>,
    gates: Vec<(Repainted, ShellGate)>,
}

impl ScriptedConsole {
    /// Waits on `ed`'s waker.
    fn new(ed: &Editor, events: impl IntoIterator<Item = WaitEvent>) -> Self {
        Self {
            events: events.into_iter().collect(),
            deferred: Vec::new(),
            detached: ed
                .detached
                .clone()
                .expect("a test editor has its own waker"),
            repaints: Vec::new(),
            painted_at: Vec::new(),
            gates: Vec::new(),
        }
    }

    /// Opens `gate` once the repaints so far satisfy `when`.
    fn opening(mut self, gate: ShellGate, when: Repainted) -> Self {
        self.gates.push((when, gate));
        self
    }
}

impl WaitConsole for ScriptedConsole {
    fn next(&mut self, timeout: Option<Duration>) -> io::Result<WaitEvent> {
        match timeout.is_none().then(|| self.events.pop_front()).flatten() {
            Some(event) => Ok(event),
            None => self.detached.next(timeout),
        }
    }

    fn repaint(&mut self, ed: &mut Editor) -> io::Result<()> {
        let progress = ed
            .state
            .pipe_runs
            .progress(ed.focused_buffer_id(), ed.state.clock.now());
        self.repaints
            .push(progress.map(|p| (p.command.to_owned(), p.done, p.total)));
        self.painted_at.push(Instant::now());
        let repaints = &self.repaints;
        self.gates.retain(|(when, gate)| {
            let opens = when(repaints);
            if opens {
                gate.open();
            }
            !opens
        });
        Ok(())
    }

    fn take_deferred(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.deferred)
    }
}

fn start_run(ed: &mut Editor, command: &str, kind: PipeKind) -> RunId {
    let (pid, bid) = (ed.view.focused_pane(), ed.focused_buffer_id());
    ed.state
        .start_pipe_run(pid, bid, command.to_string(), kind, None)
}

fn progress(command: &str, done: usize, total: usize) -> Option<PipeProgress<'_>> {
    Some(PipeProgress {
        command,
        done,
        total,
    })
}

/// What one repaint showed of the run: its command, processes done, total.
type Shown = Option<(String, usize, usize)>;

/// When a gate opens, judged on the repaints so far.
type Repainted = fn(&[Shown]) -> bool;

fn shown(command: &str, done: usize, total: usize) -> Shown {
    Some((command.to_owned(), done, total))
}

fn run_with(ed: &mut Editor, run: RunId, console: &mut ScriptedConsole) {
    ed.wait_pipe_run(run, console)
        .expect("a scripted console never fails");
    assert!(!ed.doc().is_busy(), "the wait ends the run");
}

#[test]
fn the_output_lands_on_the_selections_the_run_started_from() {
    let mut ed = editor_from("-[ab]> cd\n");
    let run = start_run(&mut ed, "tr a-z A-Z", PipeKind::Replace);
    ed.execute_keymap_command("select-next-word", Count::UNTYPED, false);
    assert_ne!(state(&ed), "-[ab]> cd\n", "setup: the selection moved");
    let mut console = ScriptedConsole::new(&ed, []);
    run_with(&mut ed, run, &mut console);
    assert_eq!(state(&ed), "-[AB]> cd\n");
}

#[test]
fn a_wait_leaves_the_input_it_did_not_handle_to_the_run_loop_in_order() {
    let mut ed = editor_from("-[abc]>\n");
    let run = start_run(&mut ed, "cat", PipeKind::Replace);
    let mut console = ScriptedConsole::new(&ed, []);
    console.deferred = vec![
        TerminalEvent::Key(key('x').key()),
        TerminalEvent::Key(key('y').key()),
    ];
    run_with(&mut ed, run, &mut console);
    assert_eq!(
        ed.input_backlog,
        [
            TerminalEvent::Key(key('x').key()),
            TerminalEvent::Key(key('y').key())
        ]
    );
}

#[test]
fn a_cancelled_wait_queues_its_input_behind_the_input_already_waiting() {
    let mut ed = editor_from("-[abc]>\n");
    ed.input_backlog
        .push_back(TerminalEvent::Key(key('a').key()));
    let run = start_run(&mut ed, "sleep 5; cat", PipeKind::Replace);
    let mut console = ScriptedConsole::new(&ed, [WaitEvent::Interrupt]);
    console.deferred = vec![TerminalEvent::Key(key('x').key())];
    run_with(&mut ed, run, &mut console);
    assert_eq!(state(&ed), "-[abc]>\n", "setup: the run was cancelled");
    assert_eq!(
        ed.input_backlog,
        [
            TerminalEvent::Key(key('a').key()),
            TerminalEvent::Key(key('x').key())
        ]
    );
}

#[test]
fn a_run_replaces_the_selection_with_its_output() {
    let mut ed = editor_from("-[b\na]>\nz\n");
    let run = start_run(&mut ed, "sort", PipeKind::Replace);
    let mut console = ScriptedConsole::new(&ed, []);
    run_with(&mut ed, run, &mut console);
    assert_eq!(state(&ed), "-[a\nb]>\nz\n");
}

/// The clock is held, so the run ends within the grace however long it
/// takes.
#[test]
fn a_run_that_ends_within_the_grace_draws_no_frame() {
    let mut ed = editor_from("-[abc]>\n");
    ed.state.clock.hold();
    let run = start_run(&mut ed, "sleep 0.2; cat", PipeKind::Replace);
    let mut console = ScriptedConsole::new(&ed, []);
    run_with(&mut ed, run, &mut console);
    assert_eq!(state(&ed), "-[abc]>\n");
    assert_eq!(console.repaints, []);
}

#[test]
fn progress_repaints_as_processes_finish() {
    let mut ed = editor_from("-{fast}> -[mid]> -[slow]>\n");
    let dir = tempfile::tempdir().expect("tempdir");
    let (mid, slow) = (
        ShellGate::new(dir.path().join("mid")),
        ShellGate::new(dir.path().join("slow")),
    );
    // `mid` ends once a frame shows `fast` done, `slow` once one shows
    // `mid` done too.
    let command = &format!(
        r#"read x; case $x in mid) {};; slow) {};; esac; printf '%s' "$x""#,
        mid.wait_sh(),
        slow.wait_sh()
    );
    let run = start_run(&mut ed, command, PipeKind::Replace);
    let mut console = ScriptedConsole::new(&ed, [])
        .opening(mid, |shown| matches!(shown.last(), Some(Some((_, 1, _)))))
        .opening(slow, |shown| matches!(shown.last(), Some(Some((_, 2, _)))));
    run_with(&mut ed, run, &mut console);
    let done: Vec<usize> = console
        .repaints
        .iter()
        .map(|shown| {
            let (shown_command, done, total) = shown.as_ref().expect("a repaint shows the run");
            assert_eq!((shown_command.as_str(), *total), (command.as_str(), 3));
            *done
        })
        .collect();
    assert!(
        done.is_sorted_by(|a, b| a < b),
        "one frame per change: {done:?}"
    );
    assert_eq!(
        done.last(),
        Some(&2),
        "the last frame before the end: {done:?}"
    );
}

#[test]
fn progress_frames_are_at_least_a_frame_gap_apart() {
    let mut ed = editor_from("-{a}> -[b]> -[c]> -[d]> -[e]> -[f]>\n");
    let run = start_run(&mut ed, "sleep 0.15; cat", PipeKind::Replace);
    let mut console = ScriptedConsole::new(&ed, []);
    run_with(&mut ed, run, &mut console);
    assert_eq!(state(&ed), "-{a}> -[b]> -[c]> -[d]> -[e]> -[f]>\n");
    let gaps: Vec<Duration> = console
        .painted_at
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect();
    assert!(
        gaps.iter().all(|&gap| gap >= FRAME_GAP),
        "gaps between progress frames: {gaps:?}"
    );
}

#[test]
fn a_resize_during_the_wait_repaints() {
    let mut ed = editor_from("-[abc]>\n");
    let dir = tempfile::tempdir().expect("tempdir");
    let gate = ShellGate::new(dir.path().join("gate"));
    // The run ends once the resize has repainted.
    let command = &format!("{}; cat", gate.wait_sh());
    let run = start_run(&mut ed, command, PipeKind::Replace);
    let mut console =
        ScriptedConsole::new(&ed, [WaitEvent::Resized]).opening(gate, |shown| shown.len() == 2);
    run_with(&mut ed, run, &mut console);
    assert_eq!(
        console.repaints,
        [shown(command, 0, 1), shown(command, 0, 1)]
    );
}

#[test]
fn an_interrupt_cancels_the_run_and_changes_nothing() {
    let mut ed = editor_from("-[abc]>\n");
    let run = start_run(&mut ed, "sleep 30; echo late", PipeKind::Replace);
    let started = Instant::now();
    let mut console = ScriptedConsole::new(&ed, [WaitEvent::Interrupt]);
    run_with(&mut ed, run, &mut console);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(state(&ed), "-[abc]>\n");
    assert_eq!(status(&ed), "pipe cancelled");
}

#[test]
fn a_termination_request_cancels_the_run() {
    let mut ed = editor_from("-[abc]>\n");
    ed.state
        .terminate_exit_code
        .store(143, std::sync::atomic::Ordering::Release);
    let run = start_run(&mut ed, "sleep 30; echo late", PipeKind::Replace);
    let started = Instant::now();
    let mut console = ScriptedConsole::new(&ed, []);
    run_with(&mut ed, run, &mut console);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(state(&ed), "-[abc]>\n");
}

// ── `|` and `Ctrl-|` end to end ───────────────────────────────────────────────

#[test]
fn bar_replaces_each_selection_and_one_undo_restores_them() {
    let mut ed = editor_from("-{ab}> -[cd]>\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "tr a-z A-Z");
    assert_eq!(state(&ed), "-{AB}> -[CD]>\n");
    ed.feed_key(key('u'));
    assert_eq!(text(&ed), "ab cd\n");
}

#[test]
fn ctrl_bar_inserts_at_each_cursor_and_joins_the_insert_session() {
    let mut ed = editor_from_kitty("-{a}> -[b]>\n");
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('|'));
    type_cmd(&mut ed, "echo x");
    assert_eq!(text(&ed), "xa xb\n");
    assert_eq!(ed.state.mode(), Mode::Insert);
    ed.feed_key(key('y'));
    ed.feed_key(key_esc());
    assert_eq!(text(&ed), "xya xyb\n");
    ed.feed_key(key('u'));
    assert_eq!(text(&ed), "a b\n");
}

#[test]
fn one_failing_process_changes_nothing_and_logs_its_stderr() {
    let mut ed = editor_from("-{a}> -[b]>\n");
    ed.feed_key(key('|'));
    type_cmd(
        &mut ed,
        r#"if [ "$(cat)" = b ]; then echo broken >&2; exit 2; fi; echo ok"#,
    );
    assert_eq!(state(&ed), "-{a}> -[b]>\n");
    assert!(has_error(&ed, "broken"));
    assert!(!ed.doc().can_undo());
}

#[test]
fn output_identical_to_the_input_adds_no_undo_step() {
    let mut ed = editor_from("-[abc]>\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "cat");
    assert_eq!(state(&ed), "-[abc]>\n");
    assert!(!ed.doc().can_undo());
}

#[test]
fn stderr_of_a_successful_run_is_logged_at_trace() {
    let mut ed = editor_from("-[abc]>\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "echo note >&2; cat");
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Trace && e.text.contains("note"))
    );
    assert!(error_log(&ed).is_empty());
}

// ── `.` ───────────────────────────────────────────────────────────────────────

/// A command printing how many times it has run, counted in a file under
/// `dir`.
fn counting_command(dir: &Path) -> String {
    format!(
        r#"n=$(cat '{count}' 2>/dev/null || echo 0); n=$((n + 1)); echo $n > '{count}'; printf 'v%s' $n"#,
        count = dir.join("count").display()
    )
}

#[test]
fn dot_runs_the_command_again() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ed = editor_from("-[a]>\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, &counting_command(dir.path()));
    assert_eq!(state(&ed), "-[v1]>\n");
    ed.feed_key(key('.'));
    assert_eq!(state(&ed), "-[v2]>\n");
}

#[test]
fn dot_replays_an_insert_session_with_its_command_in_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ed = editor_from_kitty("-[z]>\n");
    ed.feed_key(key('i'));
    type_chars(&mut ed, "a");
    ed.feed_key(key_ctrl('|'));
    type_cmd(&mut ed, &counting_command(dir.path()));
    type_chars(&mut ed, "b");
    ed.feed_key(key_esc());
    assert_eq!(text(&ed), "av1bz\n");
    ed.feed_key(key('.'));
    assert_eq!(text(&ed), "av2bav1bz\n");
}

/// Interrupts the wait once the process has written its pid to `pid_file`.
struct InterruptOnceStarted {
    pid_file: std::path::PathBuf,
}

impl WaitConsole for InterruptOnceStarted {
    fn next(&mut self, _timeout: Option<Duration>) -> io::Result<WaitEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.pid_file.exists() {
            assert!(Instant::now() < deadline, "the process never started");
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(WaitEvent::Interrupt)
    }
}

#[test]
fn an_interrupt_during_dot_kills_the_run_and_changes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("slow");
    let pid_file = dir.path().join("pid");
    let command = format!(
        r#"if [ -e '{marker}' ]; then echo $$ > '{pid}.tmp'; mv '{pid}.tmp' '{pid}'; exec sleep 30; fi; tr a-z A-Z"#,
        marker = marker.display(),
        pid = pid_file.display()
    );
    let mut ed = editor_from("-[a]>\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, &command);
    assert_eq!(state(&ed), "-[A]>\n");

    std::fs::write(&marker, "").expect("marker written");
    ed.inline_wait_console = Some(Box::new(InterruptOnceStarted {
        pid_file: pid_file.clone(),
    }));
    ed.feed_key(key('.'));
    assert_eq!(state(&ed), "-[A]>\n");
    assert_eq!(status(&ed), "pipe cancelled");
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .expect("the process started")
        .trim()
        .parse()
        .expect("a pid");
    assert!(!is_alive(pid), "the cancelled process must be gone");

    ed.feed_key(key('u'));
    assert_eq!(text(&ed), "a\n");
    assert!(!ed.doc().can_undo());
}

/// Replaces the selection with `x`, the change a failed pipe must leave in
/// place.
fn replace_with_x(ed: &mut Editor) {
    ed.feed_key(key('r'));
    ed.feed_key(key('x'));
    assert_eq!(last_command(ed), Some("replace"));
}

#[test]
fn a_failed_pipe_keeps_the_previous_change() {
    let mut ed = editor_from("-[a]>\n");
    replace_with_x(&mut ed);
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "exit 3");
    assert!(has_error(&ed, "exit"));
    assert_eq!(last_command(&ed), Some("replace"));
}

#[test]
fn an_interrupted_pipe_keeps_the_previous_change() {
    let mut ed = editor_from("-[a]>\n");
    replace_with_x(&mut ed);
    ed.inline_wait_console = Some(Box::new(ScriptedConsole::new(&ed, [WaitEvent::Interrupt])));
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "sleep 30");
    assert_eq!(status(&ed), "pipe cancelled");
    assert_eq!(last_command(&ed), Some("replace"));
}

#[test]
fn a_failed_pipe_with_no_previous_change_leaves_none() {
    let mut ed = editor_from("-[a]>\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "exit 3");
    assert_eq!(last_command(&ed), None);
}

#[test]
fn a_pipe_that_ran_replaces_the_previous_change() {
    let mut ed = editor_from("-[a]>\n");
    replace_with_x(&mut ed);
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "tr a-z A-Z");
    assert_eq!(state(&ed), "-[X]>\n");
    let action = ed.state.last_action().expect("the pipe is the last change");
    assert_eq!(action.command.as_ref(), "pipe");
    assert!(
        matches!(action.answers.as_slice(), [Answer::Prompt(Some(cmd))] if cmd == "tr a-z A-Z"),
        "answers: {:?}",
        action.answers
    );
}

#[test]
fn a_failed_ctrl_bar_keeps_its_insert_session_change() {
    let mut ed = editor_from_kitty("-[z]>\n");
    ed.feed_key(key('i'));
    type_chars(&mut ed, "a");
    ed.feed_key(key_ctrl('|'));
    type_cmd(&mut ed, "exit 1");
    type_chars(&mut ed, "b");
    ed.feed_key(key_esc());
    assert_eq!(text(&ed), "abz\n");
    assert_eq!(last_command(&ed), Some("insert-at-selection-start"));
}

#[test]
fn an_interrupted_pipe_in_a_macro_stops_the_macro() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("slow");
    let command = format!(
        "if [ -e '{}' ]; then sleep 30; fi; tr a-z A-Z",
        marker.display()
    );
    let mut ed = editor_from("-[a]>\n");
    ed.feed_key(key('Q'));
    ed.feed_key(key('Q'));
    ed.feed_key(key('|'));
    type_cmd(&mut ed, &command);
    ed.feed_key(key('r'));
    ed.feed_key(key('x'));
    ed.feed_key(key('Q'));
    assert_eq!(state(&ed), "-[x]>\n");

    ed.feed_key(key('r'));
    ed.feed_key(key('b'));
    std::fs::write(&marker, "").expect("marker written");
    ed.inline_wait_console = Some(Box::new(ScriptedConsole::new(&ed, [WaitEvent::Interrupt])));
    ed.feed_key(key('q'));
    ed.feed_key(key('q'));
    assert_eq!(state(&ed), "-[b]>\n");
    assert_eq!(status(&ed), "pipe cancelled");
    assert!(!ed.state.macros.has_queued_keys());
}

#[test]
fn an_interrupted_dot_in_a_macro_stops_the_macro() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("slow");
    let command = format!(
        "if [ -e '{}' ]; then sleep 30; fi; tr a-z A-Z",
        marker.display()
    );
    let mut ed = editor_from("-[a]>\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, &command);
    ed.feed_key(key('Q'));
    ed.feed_key(key('Q'));
    ed.feed_key(key('.'));
    ed.feed_key(key('r'));
    ed.feed_key(key('x'));
    ed.feed_key(key('Q'));
    assert_eq!(state(&ed), "-[x]>\n");

    ed.feed_key(key('|'));
    type_cmd(&mut ed, &command);
    assert_eq!(state(&ed), "-[X]>\n");
    std::fs::write(&marker, "").expect("marker written");
    ed.inline_wait_console = Some(Box::new(ScriptedConsole::new(&ed, [WaitEvent::Interrupt])));
    ed.feed_key(key('q'));
    ed.feed_key(key('q'));
    assert_eq!(state(&ed), "-[X]>\n");
    assert!(!ed.state.macros.has_queued_keys());
}

#[test]
fn an_interrupt_during_dot_stops_the_rest_of_its_insert_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("slow");
    let command = format!(
        "if [ -e '{}' ]; then sleep 30; fi; printf v",
        marker.display()
    );
    let mut ed = editor_from_kitty("-[z]>\n");
    ed.feed_key(key('i'));
    type_chars(&mut ed, "a");
    ed.feed_key(key_ctrl('|'));
    type_cmd(&mut ed, &command);
    type_chars(&mut ed, "b");
    ed.feed_key(key_esc());
    assert_eq!(text(&ed), "avbz\n");

    std::fs::write(&marker, "").expect("marker written");
    ed.inline_wait_console = Some(Box::new(ScriptedConsole::new(&ed, [WaitEvent::Interrupt])));
    ed.feed_key(key('.'));
    assert_eq!(text(&ed), "aavbz\n");
    assert_eq!(ed.state.mode(), Mode::Normal);
}

#[test]
fn a_failed_pipe_in_a_macro_lets_the_macro_go_on() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("fail");
    let command = format!("if [ -e '{}' ]; then exit 1; fi; cat", marker.display());
    let mut ed = editor_from("-[a]>\n");
    ed.feed_key(key('Q'));
    ed.feed_key(key('Q'));
    ed.feed_key(key('|'));
    type_cmd(&mut ed, &command);
    ed.feed_key(key('r'));
    ed.feed_key(key('x'));
    ed.feed_key(key('Q'));

    ed.feed_key(key('r'));
    ed.feed_key(key('b'));
    std::fs::write(&marker, "").expect("marker written");
    ed.feed_key(key('q'));
    ed.feed_key(key('q'));
    assert_eq!(state(&ed), "-[x]>\n");
}

// ── Background runs ───────────────────────────────────────────────────────────

#[test]
fn bar_runs_in_the_background_and_lands() {
    let mut ed = editor_from("-[b\na]>\n");
    let bid = ed.focused_buffer_id();
    type_pipe(&mut ed, "sort");
    assert!(busy(&ed, bid), "the run is in flight after Enter");
    assert_eq!(state(&ed), "-[b\na]>\n");
    drain_until(&mut ed, |ed| !busy(ed, bid));
    assert_eq!(state(&ed), "-[a\nb]>\n");
}

#[test]
fn keys_move_selections_meanwhile_and_the_output_lands_on_the_started_ones() {
    let mut ed = editor_from("-[ab]> cd\n");
    let bid = ed.focused_buffer_id();
    type_pipe(&mut ed, "sleep 0.2; tr a-z A-Z");
    ed.handle_key(key('w'));
    assert_ne!(state(&ed), "-[ab]> cd\n", "the selection moved meanwhile");
    drain_until(&mut ed, |ed| !busy(ed, bid));
    assert_eq!(state(&ed), "-[AB]> cd\n");
}

#[test]
fn the_output_lands_in_the_buffer_the_pane_left() {
    let mut ed = editor_from("-[ab]>\n");
    let bid = ed.focused_buffer_id();
    type_pipe(&mut ed, "sleep 0.2; tr a-z A-Z");
    open_other_buffer(&mut ed, "x\n");
    drain_until(&mut ed, |ed| !busy(ed, bid));
    assert_eq!(ed.state.buffers.get(bid).text().to_string(), "AB\n");
    assert_eq!(text(&ed), "x\n");
}

#[test]
fn a_failed_background_run_reports_naming_the_buffer_and_keeps_the_previous_change() {
    let mut ed = editor_from("-[a]>\n");
    let bid = ed.focused_buffer_id();
    ed.handle_key(key('r'));
    ed.handle_key(key('x'));
    type_pipe(&mut ed, "exit 3");
    drain_until(&mut ed, |ed| !busy(ed, bid));
    let name = ed.doc().display_name();
    assert!(
        error_log(&ed)
            .iter()
            .any(|e| e.starts_with(&format!("pipe in {name}: ")) && e.contains("exit code 3")),
        "got {:?}",
        error_log(&ed)
    );
    assert_eq!(last_command(&ed), Some("replace"));
}

#[test]
fn the_indicator_shows_after_the_grace_for_the_focused_buffer_only() {
    let mut ed = editor_from("-[a]>\n");
    let bid = ed.focused_buffer_id();
    ed.state.clock.hold();
    type_pipe(&mut ed, "sleep 0.5; cat");
    assert_eq!(
        ed.state.pipe_runs.progress(bid, ed.state.clock.now()),
        None,
        "within the grace"
    );
    ed.state.clock.advance(Duration::from_millis(100));
    assert_eq!(
        ed.state.pipe_runs.progress(bid, ed.state.clock.now()),
        progress("sleep 0.5; cat", 0, 1)
    );
    let other = open_other_buffer(&mut ed, "x\n");
    assert_eq!(
        ed.state.pipe_runs.progress(other, ed.state.clock.now()),
        None
    );
}

#[test]
fn runs_in_two_buffers_share_one_process_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("log");
    let gate = ShellGate::new(dir.path().join("gate"));
    let command = logging_command(&log, &gate);
    let mut ed = editor_from("-{a}> -[b]> -[c]>\n");
    ed.state.pipe_runs = PipeRuns::with_limit(NonZeroUsize::new(2).expect("two is not zero"));
    let first = ed.focused_buffer_id();
    type_pipe(&mut ed, &command);
    let second = open_other_buffer(&mut ed, "a b c\n");
    ed.handle_key(key('%'));
    ed.handle_key(key('s'));
    ed.handle_key(key('\\'));
    ed.handle_key(key('w'));
    ed.handle_key(key_enter());
    type_pipe(&mut ed, &command);
    assert!(busy(&ed, first) && busy(&ed, second), "setup: both run");
    drain_until(&mut ed, |_| log.exists() && starts_and_peak(&log).0 == 2);
    gate.open();
    drain_until(&mut ed, |ed| !busy(ed, first) && !busy(ed, second));
    assert_eq!(starts_and_peak(&log), (6, 2));
}

#[test]
fn a_waited_run_takes_the_next_free_slot_before_an_older_background_run() {
    let mut ed = editor_from("-{a}> -[b]> -[c]> -[d]> -[e]>\n");
    ed.state.pipe_runs = PipeRuns::with_limit(NonZeroUsize::MIN);
    let background = ed.focused_buffer_id();
    type_pipe(&mut ed, "sleep 0.5; cat");
    ed.settle();
    // Past the statusline grace, with the first process still in the slot.
    std::thread::sleep(Duration::from_millis(150));
    open_other_buffer(&mut ed, "x\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "tr a-z A-Z");
    assert_eq!(text(&ed), "X\n");
    let left = ed
        .state
        .pipe_runs
        .progress(background, ed.state.clock.now())
        .expect("the background run still has processes to run");
    assert!(left.done < left.total, "{left:?}");
}

#[test]
fn a_background_landing_leaves_a_kill_for_smart_paste() {
    let mut ed = editor_from("-[b\na]>\n");
    seed_clipboard(&mut ed, "CLIP");
    let sorted = ed.focused_buffer_id();
    type_pipe(&mut ed, "sort");
    open_other_buffer(&mut ed, "xy\n");
    ed.feed_key(key('d'));
    drain_until(&mut ed, |ed| !busy(ed, sorted));
    assert_eq!(
        ed.state.buffers.get(sorted).text().to_string(),
        "a\nb\n",
        "setup: the run landed"
    );
    ed.feed_key(key('p'));
    assert_eq!(text(&ed), "yx\n");
}

#[test]
fn step_waits_only_for_the_run_its_key_started() {
    let mut ed = editor_from("-[a]>\n");
    let first = ed.focused_buffer_id();
    type_pipe(&mut ed, "sleep 1; cat");
    let second = open_other_buffer(&mut ed, "b\n");
    ed.feed_key(key('|'));
    type_cmd(&mut ed, "tr a-z A-Z");
    assert_eq!(text(&ed), "B\n");
    assert!(busy(&ed, first), "the other buffer's run goes on");
    assert!(!busy(&ed, second));
}

/// Type a `|` of a command that writes its pid to a file in `dir`, then
/// sleeps, and return that pid once the run has started its process.
fn start_sleeper(ed: &mut Editor, dir: &Path) -> u32 {
    let pid_file = dir.join("pid");
    type_pipe(
        ed,
        &format!("echo $$ > '{}'; exec sleep 30", pid_file.display()),
    );
    drain_until(ed, |_| {
        std::fs::read_to_string(&pid_file).is_ok_and(|s| s.ends_with('\n'))
    });
    std::fs::read_to_string(&pid_file)
        .expect("pid written")
        .trim()
        .parse()
        .expect("a pid")
}

#[test]
fn ctrl_c_kills_the_background_processes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ed = editor_from("-[a]>\n");
    let pid = start_sleeper(&mut ed, dir.path());
    ed.handle_key(key_ctrl('c'));
    assert!(!ed.doc().is_busy());
    assert!(!is_alive(pid), "the process is gone after Ctrl-c");
    assert_eq!(state(&ed), "-[a]>\n");
}

#[test]
fn e_bang_stops_the_run_and_reloads() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut ed, file) = editor_with_file("-[h]>ello\n", "hello\n");
    let pid = start_sleeper(&mut ed, dir.path());
    std::fs::write(&file, "HELLO!!\n").expect("file rewritten");
    type_cmd(&mut ed, ":e!");
    assert!(!ed.doc().is_busy(), "the run stopped");
    assert!(!is_alive(pid), "its process is gone");
    assert_eq!(text(&ed), "HELLO!!\n");
}

#[test]
fn close_buffer_from_script_raises_while_the_run_is_in_flight() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ed = editor_from("-[a]>\n");
    run(
        &mut ed,
        dir.path(),
        r#"(define-command! "closer" "" (lambda (pane) (close-buffer! pane)))"#,
    );
    let bid = ed.focused_buffer_id();
    let pid = start_sleeper(&mut ed, dir.path());
    ed.execute_keymap_command("closer", Count::UNTYPED, false);
    assert!(ed.state.buffers.try_get(bid).is_some(), "the buffer stays");
    assert!(is_alive(pid), "its run goes on");
    assert!(has_error(
        &ed,
        &format!(
            r#"{} is busy: a pipe is running. Stop it first with (call! "cancel-pipe" pane)"#,
            ed.doc().display_name()
        )
    ));
}

#[test]
fn calling_cancel_pipe_then_close_buffer_from_script_closes_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ed = editor_from("-[a]>\n");
    run(
        &mut ed,
        dir.path(),
        r#"(define-command! "closer" "" (lambda (pane)
             (call! "cancel-pipe" pane)
             (close-buffer! pane)))"#,
    );
    let bid = ed.focused_buffer_id();
    let pid = start_sleeper(&mut ed, dir.path());
    ed.execute_keymap_command("closer", Count::UNTYPED, false);
    assert!(ed.state.buffers.try_get(bid).is_none(), "the buffer closed");
    assert!(!is_alive(pid), "its run's process is gone");
}

#[test]
fn calling_cancel_pipe_says_whether_it_stopped_a_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ed = editor_from("-[a]>\n");
    let bid = ed.focused_buffer_id();
    let pid = start_sleeper(&mut ed, dir.path());
    run(
        &mut ed,
        dir.path(),
        r#"(define-command! "stopper" "" (lambda (pane)
             (let* ((first (call! "cancel-pipe" pane))
                    (second (call! "cancel-pipe" pane)))
               (log! 'warning (if (and first (not second)) "stopped once" "wrong")))))"#,
    );
    ed.execute_keymap_command("stopper", Count::UNTYPED, false);
    assert!(!busy(&ed, bid));
    assert!(!is_alive(pid), "its run's process is gone");
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.text == "stopped once"),
        "#t for the run it stopped, then #f"
    );
}

/// Stops `bid`'s run when it draws, as a drawer's render proc calling
/// `(call! "cancel-pipe" pane)` would.
struct CancelsOnRepaint {
    detached: Detached,
    bid: BufferId,
}

impl WaitConsole for CancelsOnRepaint {
    fn next(&mut self, timeout: Option<Duration>) -> io::Result<WaitEvent> {
        self.detached.next(timeout)
    }

    fn repaint(&mut self, ed: &mut Editor) -> io::Result<()> {
        ed.state.cancel_pipe_run(self.bid);
        Ok(())
    }
}

#[test]
fn a_wait_whose_run_is_cancelled_while_it_draws_ends_cancelled() {
    let mut ed = editor_from("-[a]>\n");
    let bid = ed.focused_buffer_id();
    let run = start_run(&mut ed, "sleep 30", PipeKind::Replace);
    let mut console = CancelsOnRepaint {
        detached: ed
            .detached
            .clone()
            .expect("a test editor has its own waker"),
        bid,
    };
    let end = ed
        .wait_pipe_run(run, &mut console)
        .expect("the console never fails");
    assert_eq!(end, PipeEnd::Cancelled);
    assert!(!busy(&ed, bid));
}

#[test]
fn an_older_run_that_landed_survives_a_newer_one_withdrawn() {
    let mut ed = editor_from("-[a]>\n");
    let first = ed.focused_buffer_id();
    for k in ['r', 'x'] {
        ed.handle_key(key(k));
    }
    type_pipe(&mut ed, "tr a-z A-Z");
    let second = open_other_buffer(&mut ed, "b\n");
    type_pipe(&mut ed, "sleep 30; cat");
    drain_until(&mut ed, |ed| !busy(ed, first));
    assert_eq!(ed.state.buffers.get(first).text().to_string(), "X\n");
    ed.handle_key(key_ctrl('c'));
    assert!(!busy(&ed, second));
    assert_eq!(
        last_command(&ed),
        Some("pipe"),
        "the landed run's change, not the replace before it"
    );
}

// ── Tab completion of path names ─────────────────────────────────────────────

#[test]
fn an_escaped_quote_at_the_end_of_a_word_is_part_of_the_name() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a\"b"), b"").unwrap();
    let mut ed = pipe_line_in(dir.path(), r#"cat a\""#);
    press_key(&mut ed, key_tab());
    assert_eq!(minibuf_input(&ed), r#"cat a\"b"#);
}

// ── Tab completion of program names ──────────────────────────────────────────

/// A `PATH` directory holding the executable `hume-probe-tool` and the
/// plain file `hume-probe-data`.
fn probe_path_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_program(dir.path(), "hume-probe-tool", 0o755);
    std::fs::write(dir.path().join("hume-probe-data"), b"").unwrap();
    dir
}

/// [`pipe_line_in`] `cwd` with `typed` on the `|` line, finding programs
/// on `search_path`.
fn program_line(cwd: &Path, search_path: impl Into<std::ffi::OsString>, typed: &str) -> Editor {
    let mut ed = pipe_line_in(cwd, typed);
    ed.state.dirs.search_path = Some(search_path.into());
    ed
}

/// Presses Tab and waits until the line's completion holds its whole
/// answer, or has closed.
fn tab_and_wait(ed: &mut Editor) {
    ed.handle_key(key_tab());
    drain_until(ed, |ed| {
        ed.state
            .input
            .minibuf_completion()
            .is_none_or(|session| !session.is_pending())
    });
}

#[test]
fn tab_completes_a_program_name_from_path() {
    let bin = probe_path_dir();
    for line in ["hume-probe", "ls | hume-probe"] {
        let mut ed = program_line(bin.path(), bin.path(), line);
        tab_and_wait(&mut ed);
        assert_eq!(minibuf_input(&ed), format!("{line}-tool"));
        assert!(ed.state.input.minibuf_completion().is_none());
    }
}

/// No async drain runs here, so the scan stays registered until something
/// cancels it.
#[test]
fn closing_the_menu_stops_its_program_scan() {
    let bin = probe_path_dir();
    let mut ed = program_line(bin.path(), bin.path(), "hume-probe");
    ed.handle_key(key_tab());
    ed.drain_pending_work();
    assert_eq!(ed.state.config.async_jobs.len(), 1);
    ed.handle_key(key_esc());
    ed.drain_pending_work();
    assert!(ed.state.config.async_jobs.is_empty());
}

#[test]
fn tab_completes_a_quoted_program_name_from_path() {
    let bin = probe_path_dir();
    let cwd = tempfile::tempdir().unwrap();
    let mut ed = program_line(cwd.path(), bin.path(), "\"hume-probe");
    tab_and_wait(&mut ed);
    assert_eq!(minibuf_input(&ed), "\"hume-probe-tool\"");
}

#[test]
fn tab_lists_the_programs_of_every_search_path_directory() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    write_program(first.path(), "hume-probe-alpine", 0o755);
    write_program(second.path(), "hume-probe-alpha", 0o755);
    let mut ed = program_line(
        first.path(),
        std::env::join_paths([first.path(), second.path()]).unwrap(),
        "hume-probe-al",
    );
    tab_and_wait(&mut ed);
    assert_eq!(minibuf_input(&ed), "hume-probe-alp");
    assert_eq!(
        minibuf_candidates(&ed),
        ["hume-probe-alpha", "hume-probe-alpine"]
    );
}

#[test]
fn an_undone_run_brings_back_the_selection_it_ran_on() {
    let mut ed = editor_from("-[b\na]>\nz\n");
    let run = start_run(&mut ed, "sort", PipeKind::Replace);
    let mut console = ScriptedConsole::new(&ed, []);
    run_with(&mut ed, run, &mut console);
    press(&mut ed, "u;mu");

    assert_eq!(state(&ed), "-[b\na]>\nz\n");
}
