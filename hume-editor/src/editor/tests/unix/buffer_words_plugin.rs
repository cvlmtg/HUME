//! `core:buffer-words`: end-to-end plugin tests. Loads the real, shipped
//! `runtime/plugins/core/buffer-words/plugin.scm` (`RuntimeDirs` +
//! `write_core_plugin`, the pattern `pickers_plugin.rs` documents), except
//! the last test, which needs the multi-file `core:lsp` too and so uses
//! `RealRuntimeDirs` instead (`git_diff_plugin.rs`'s reason for the same
//! choice, see its module doc).
//!
//! Every expected word set below is written
//! by hand from the fixture's own text, never produced by the plugin's own
//! scan.

use super::*;

use std::path::Path;
use std::time::{Duration, Instant};

use crate::editor::tests::lsp_rig::{LspRig, RUST_ANALYZER, RigSpec};

const BUFFER_WORDS_PLUGIN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../runtime/plugins/core/buffer-words/plugin.scm"
));

/// Stages the real `core:buffer-words` (and its `core:stdlib` dependency)
/// into `guard`'s isolated runtime and loads them. No buffer is open yet:
/// every test opens its own fixture afterward, via [`open`], so
/// `on-buffer-open` fires with the plugin's hook already registered
/// (`Editor::open`'s own startup buffer opens *before* any plugin loads).
fn setup(guard: &RuntimeDirs, tmp: &Path, config_expr: Option<&str>) -> Editor {
    write_core_plugin(guard, "buffer-words", BUFFER_WORDS_PLUGIN);
    write_core_plugin(guard, "stdlib", STDLIB_PLUGIN);
    let mut ed = Editor::open(
        None,
        crate::editor::run::HEADLESS_TERMINAL,
        no_op_wake(),
        guard.dirs(),
        test_cwd(),
    )
    .unwrap();
    let mut host = new_host(&ed);
    let load_bw = match config_expr {
        Some(cfg) => format!("(load-plugin! \"core:buffer-words\" #:config {cfg})"),
        None => "(load-plugin! \"core:buffer-words\")".to_string(),
    };
    let source = format!("(load-plugin! \"core:stdlib\")\n{load_bw}");
    eval_with_real_host(&mut ed, &mut host, &source, tmp);
    ed.scripting = Some(host);
    ed
}

/// Opens `path` as a real, file-backed buffer and returns its id.
fn open(ed: &mut Editor, path: &Path) -> BufferId {
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    ed.settle();
    ed.focused_buffer_id()
}

/// `src/main.rs` holding `marked`'s text, opened with `core:stdlib`,
/// `core:buffer-words` and `core:lsp` loaded and one `rust-analyzer`
/// attached over `backend`: handshake done, `on-lsp-attach` processed. The
/// caller holds a `RealRuntimeDirs`.
fn open_with_lsp(
    guard: &RealRuntimeDirs,
    tmp: &Path,
    marked: &str,
    backend: hume_lsp::test_util::RecordingLspBackend,
) -> Editor {
    let init = format!(
        "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:buffer-words\")\n(load-plugin! \"core:lsp\") (activate-after-init! \"core:lsp\" #f)\n{RUST_ANALYZER}"
    );
    let spec = RigSpec::rust(marked)
        .with_init(&init)
        .with_dirs(guard.dirs());
    let mut rig = LspRig::drained(tmp, spec, backend);
    rig.ed.settle();
    rig.ed
}

/// Types `text` char by char without entering or leaving Insert mode,
/// unlike `tests/mod.rs`'s `type_text`, which brackets its typing with its
/// own `i`/Escape and so always ends back in Normal mode. Every test here
/// needs to stay in Insert for `trigger_completion`'s Ctrl-Space (gated on Insert mode)
/// to do anything at all, so the caller enters Insert itself first.
fn type_in_insert(ed: &mut Editor, text: &str) {
    for ch in text.chars() {
        ed.feed_key(key(ch));
    }
}

/// Waits (bounded, 2s) for `target` to appear among the ranked labels,
/// re-triggering completion each attempt. The background index's own state
/// lives entirely in Scheme with no clean seam to observe directly from
/// Rust (the same constraint `git_diff_plugin.rs`'s module doc describes
/// for that plugin's fetch state), so this drives the same observable
/// behaviour a user would: press Ctrl-Space, see what's offered, and if the
/// word being waited on isn't there yet, let the background walk advance
/// (`trigger_completion`'s own `settle()`) and try again.
fn wait_for_word(ed: &mut Editor, target: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        trigger_completion(ed);
        if menu_labels(ed).iter().any(|l| l == target) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{target:?} never appeared in the candidate list"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Queues the global `word-chars` change that restarts every open
/// buffer's walk from its cursor, and settles once, so the restarted walk's
/// first tick has run.
fn queue_word_chars_reindex(ed: &mut Editor) {
    ed.state.settings.word_chars = "-".into();
    ed.state
        .queue_event(crate::editor::event::EditorEvent::OnOptionChange {
            key: "word-chars".into(),
            value: hume_core::OptionValue::Str("-".into()),
        });
    ed.settle();
}

/// Jumps to 1-based `line` and restarts the walk from there. An edit doesn't
/// restart a walk, so a restart is how a test pins a walk to a line.
fn goto_line_and_reindex(ed: &mut Editor, line: usize) {
    type_cmd(ed, &format!(":{line}"));
    queue_word_chars_reindex(ed);
}

/// A text of `count` lines, line `n` (1-based) reading `line(n)`, each ending
/// in `\n`.
fn numbered_text(count: usize, line: impl Fn(usize) -> String) -> String {
    (1..=count).map(|n| line(n) + "\n").collect()
}

/// [`wait_for_word`]'s negation, for the "an edit removed this word" half of
/// the refresh test.
fn wait_for_word_gone(ed: &mut Editor, target: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        trigger_completion(ed);
        if !menu_labels(ed).iter().any(|l| l == target) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{target:?} never dropped out of the candidate list"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ctrl_space_offers_identifiers_from_the_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "alpha beta\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    let got = menu_labels(&ed);
    assert!(got.contains(&"alpha".to_string()), "{got:?}");
    assert!(got.contains(&"beta".to_string()), "{got:?}");
}

/// A word far from the cursor, on a buffer many times longer than one
/// tick's `'chars` budget, is still found: the actual case a background
/// walk exists for. The word lies about 15 windows past the cursor, so the
/// walk has to keep rescheduling itself until the forward side reaches the
/// buffer's end.
#[test]
fn a_word_many_lines_past_the_cursor_is_offered() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    // 20 `filler` lines per tick.
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 140)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let mut content = "filler\n".repeat(300);
    content.push_str("target_word\n");
    std::fs::write(&path, &content).unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "target_word");
}

/// A budget smaller than one line still advances one whole line per tick on
/// each side, so a walk from the middle reaches the words on the first and
/// last lines.
#[test]
fn lines_longer_than_the_budget_are_still_walked_to_both_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 10)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let filler = "longfiller ".repeat(4);
    let text = numbered_text(40, |n| match n {
        1 => format!("first_word {filler}"),
        40 => format!("last_word {filler}"),
        _ => filler.clone(),
    });
    std::fs::write(&path, text).unwrap();
    open(&mut ed, &path);
    goto_line_and_reindex(&mut ed, 20);
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "first_word");
    wait_for_word(&mut ed, "last_word");
}

#[test]
fn the_partially_typed_token_is_not_offered_back() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "hello helloworld\n\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "hello");
    trigger_completion(&mut ed);
    let got = menu_labels(&ed);
    assert!(!got.contains(&"hello".to_string()), "{got:?}");
    // An empty menu would vacuously satisfy the assertion above without
    // proving anything. "helloworld"
    // also starts with the live prefix "hello" (so Rust's own re-ranking
    // doesn't filter it out the way it would something unrelated), but
    // isn't *equal* to it, pinning that the exclusion is specifically
    // "equals the prefix", not an accident of the prefix filter itself.
    assert!(got.contains(&"helloworld".to_string()), "{got:?}");
}

/// Emit-all's reason for existing: a script-side prefix filter pinned at
/// trigger time could never widen back out on Backspace, since the source
/// answers once and isn't re-invoked. This only passes if the *whole*
/// cached set was emitted up front and Rust's own re-ranking (`session.rs`'s
/// `rank`) is what narrows/widens it per keystroke.
#[test]
fn backspace_widens_the_candidate_list_again() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "cat catalog\n\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "catal");
    trigger_completion(&mut ed);
    let narrow = menu_labels(&ed);
    assert!(narrow.contains(&"catalog".to_string()), "{narrow:?}");
    assert!(!narrow.contains(&"cat".to_string()), "{narrow:?}");

    // Backspace to "ca", not all the way to "cat": "cat" is itself a whole
    // word in the buffer, and the exact-token exclusion now correctly tracks
    // the live token as it's re-invoked (see
    // `the_exact_token_exclusion_tracks_further_typing`), so a live token
    // that exactly equals "cat" would exclude it, and accepting it right then
    // really would be a no-op. "ca" isn't a whole word, so both survive.
    ed.feed_key(key_backspace());
    ed.feed_key(key_backspace());
    ed.feed_key(key_backspace());
    ed.settle();
    let widened = menu_labels(&ed);
    assert!(widened.contains(&"cat".to_string()), "{widened:?}");
    assert!(widened.contains(&"catalog".to_string()), "{widened:?}");
}

#[test]
fn an_edit_refreshes_the_index() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    // A trailing space keeps "newword" out of the live token, so it isn't
    // excluded as the in-progress prefix (see `the_partially_typed_token_…`
    // above). This test is about the refresh, not the exclusion.
    let typed = "newword ";
    type_in_insert(&mut ed, typed);
    wait_for_word(&mut ed, "newword");

    for _ in 0..typed.chars().count() {
        ed.feed_key(key_backspace());
    }
    wait_for_word_gone(&mut ed, "newword");
}

/// Replaces chars `start..end` of the focused buffer with `text` through
/// `edit-text!`, from a typed command named after the range, then settles.
/// The cursor stays where it was, so the edit names no live token.
fn edit_range(ed: &mut Editor, tmp: &Path, start: usize, end: usize, text: &str) {
    let name = format!("edit-{start}-{end}");
    run(
        ed,
        tmp,
        &format!(
            r#"(define-typed-command! "{name}" "" (lambda (pane)
                 (edit-text! pane (list (hashmap (make-default-comparator) 'start-char {start} 'end-char {end} 'text {text:?})))))"#
        ),
    );
    type_cmd(ed, &format!(":{name}"));
    ed.settle();
}

/// Closes the completion menu, then leaves Insert mode.
fn leave_insert(ed: &mut Editor) {
    ed.feed_key(key_esc());
    ed.feed_key(key_esc());
    assert_eq!(ed.state.mode(), Mode::Normal);
}

/// A word deleted in one place stays offered while it occurs elsewhere, and
/// goes once its last occurrence does.
#[test]
fn a_deleted_word_stays_while_it_occurs_elsewhere() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "x alpha\nalpha\n").unwrap();
    open(&mut ed, &path);

    edit_range(&mut ed, tmp.path(), 2, 7, "beta");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "beta");
    assert!(
        menu_labels(&ed).contains(&"alpha".to_string()),
        "{:?}",
        menu_labels(&ed)
    );
    leave_insert(&mut ed);

    edit_range(&mut ed, tmp.path(), 7, 12, "gamma");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "gamma");
    wait_for_word_gone(&mut ed, "alpha");
}

/// Deleting a capitalized word keeps it and its lowercase twin while the
/// lowercase form remains, and deleting that too drops both.
#[test]
fn a_deleted_word_stays_while_its_case_twin_occurs() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "x Apply\napply\n").unwrap();
    open(&mut ed, &path);

    edit_range(&mut ed, tmp.path(), 2, 7, "zeta");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "zeta");
    let got = menu_labels(&ed);
    assert!(got.contains(&"Apply".to_string()), "{got:?}");
    assert!(got.contains(&"apply".to_string()), "{got:?}");
    leave_insert(&mut ed);

    edit_range(&mut ed, tmp.path(), 7, 12, "eta");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "eta");
    wait_for_word_gone(&mut ed, "apply");
    assert!(
        !menu_labels(&ed).contains(&"Apply".to_string()),
        "{:?}",
        menu_labels(&ed)
    );
}

/// Removing words removes only twins the index holds. Dotless `ı`
/// uppercases to `I`, which lowercases to `i`, so `ıx`'s twin is `Ix` while
/// `Ix`'s own twin `ix`, never written, stays out of the index. The word
/// the edit kept, `x`, stays with its twin `X`, and the new `zeta` joins
/// with `Zeta`.
#[test]
fn a_removed_word_does_not_add_a_twin_the_index_never_held() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "x \u{131}x Ix\n").unwrap();
    open(&mut ed, &path);

    edit_range(&mut ed, tmp.path(), 2, 7, "zeta");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "zeta");
    let got = menu_labels(&ed);
    assert!(!got.contains(&"\u{131}x".to_string()), "{got:?}");
    assert!(!got.contains(&"Ix".to_string()), "{got:?}");
    assert!(!got.contains(&"ix".to_string()), "{got:?}");
    assert!(got.contains(&"x".to_string()), "{got:?}");
    assert!(got.contains(&"X".to_string()), "{got:?}");
    assert!(got.contains(&"Zeta".to_string()), "{got:?}");
}

/// An edit re-reads only the lines it changed. A buffer-scoped `word-chars`
/// change reindexes nothing, so `foo-bar` on a line no edit touches keeps
/// the split the first index made, while the edited line is read under the
/// new `word-chars`.
#[test]
fn an_edit_rereads_only_the_lines_it_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "x foo-bar\nzzz\n").unwrap();
    open(&mut ed, &path);
    type_cmd(&mut ed, ":set buffer word-chars=-");

    edit_range(&mut ed, tmp.path(), 13, 13, " new-word");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "new-word");
    let got = menu_labels(&ed);
    assert!(got.contains(&"foo".to_string()), "{got:?}");
    assert!(got.contains(&"bar".to_string()), "{got:?}");
    assert!(!got.contains(&"foo-bar".to_string()), "{got:?}");
}

/// An edit during a walk doesn't restart it: the words the walk has read
/// stay offered while it goes on. Each tick reads 5 lines, so a restart
/// would need three ticks to reach line 12 again.
#[test]
fn an_edit_during_a_walk_keeps_the_words_already_read() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 35)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let text = numbered_text(400, |n| {
        if n == 13 { "earlyw" } else { "filler" }.to_string()
    });
    std::fs::write(&path, text).unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "earlyw");
    leave_insert(&mut ed);

    edit_range(&mut ed, tmp.path(), 300 * 7, 300 * 7, "late ");
    std::thread::sleep(Duration::from_millis(200));
    ed.settle();
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    assert!(
        menu_labels(&ed).contains(&"earlyw".to_string()),
        "{:?}",
        menu_labels(&ed)
    );
}

/// 200 lines of `filler`, with `marker` on 0-based line `marker_line`, every
/// line 7 chars, so a tick at `'chars 35` reads 5 lines per side.
/// The walk is restarted at line 100; its first tick has read lines 95..105.
fn walk_from_line_100(
    guard: &RuntimeDirs,
    tmp: &Path,
    file_dir: &Path,
    marker_line: usize,
    marker: &str,
) -> Editor {
    let mut ed = setup(
        guard,
        tmp,
        Some(r#"(hashmap (make-default-comparator) 'chars 35)"#),
    );
    let path = file_dir.join("f.txt");
    let text = numbered_text(200, |n| {
        if n == marker_line + 1 {
            marker
        } else {
            "filler"
        }
        .to_string()
    });
    std::fs::write(&path, text).unwrap();
    open(&mut ed, &path);
    goto_line_and_reindex(&mut ed, 101);
    ed
}

/// Deleting lines above the walk's forward side moves the unread lines
/// after it up; the walk follows them instead of skipping the first few.
#[test]
fn a_deletion_above_the_forward_side_skips_no_line() {
    let tmp = tempfile::tempdir().unwrap();
    let file_dir = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = walk_from_line_100(&guard, tmp.path(), file_dir.path(), 105, "fwdmkr");
    edit_range(&mut ed, tmp.path(), 10 * 7, 15 * 7, "");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "fwdmkr");
}

/// Inserting lines above the walk's backward side moves the unread lines
/// before it down; the walk follows them instead of skipping the last few.
#[test]
fn an_insertion_above_the_backward_side_skips_no_line() {
    let tmp = tempfile::tempdir().unwrap();
    let file_dir = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = walk_from_line_100(&guard, tmp.path(), file_dir.path(), 94, "bwdmkr");
    edit_range(&mut ed, tmp.path(), 10 * 7, 10 * 7, &"filler\n".repeat(5));
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "bwdmkr");
}

/// A request the walk had already finished for is answered in full, so a
/// reindex finishing while its menu is open leaves the menu alone. The
/// global `word-chars` option change is the trigger: `'on-option-change`
/// reindexes every open buffer without touching this buffer's own text or
/// cursor, so it can't also disturb the session's tokens.
#[test]
fn a_reindex_after_a_complete_answer_leaves_the_selection_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "alpha beta gamma\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "gamma");
    assert!(
        menu_labels(&ed).len() >= 2,
        "sanity: enough candidates to move off row 0: {:?}",
        menu_labels(&ed)
    );

    ed.feed_key(key_down());
    let moved = ed.state.input.completion_selected();
    assert_ne!(moved, Some(0), "sanity: selection moved off row 0");

    reindex_via_option_change(&mut ed);
    assert_eq!(ed.state.input.completion_selected(), moved);
}

/// Fires `'on-option-change` for `"word-chars"` (reindexing every open
/// buffer without touching this buffer's own text or cursor; see this
/// file's own test doc for why that matters) and waits, bounded, for the
/// walk it restarts to finish.
fn reindex_via_option_change(ed: &mut Editor) {
    queue_word_chars_reindex(ed);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        ed.settle();
        if ed
            .state
            .input
            .buffer_completion()
            .is_none_or(|s| s.is_pending())
        {
            std::thread::sleep(Duration::from_millis(10));
            assert!(Instant::now() < deadline, "the walk never finished");
            continue;
        }
        break;
    }
}

/// A walk cancelled mid-way through a large buffer must not leave its
/// partial `"building"` set to survive into the fresh walk that replaces
/// it: `bw/reindex!` empties `"building"` in the same install that restarts
/// the walk, so a word deleted just before the reindex can't resurface from
/// a partial scan the cancelled walk already folded it into. The restart
/// comes in the same settle that observes the deletion.
#[test]
fn a_reindex_that_interrupts_a_running_walk_does_not_resurrect_a_removed_word() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    // A small per-tick budget (5 `filler` lines) over many lines: the first
    // tick (anchored at line 0, where "targetword" lives) picks the word up
    // almost immediately, while the walk as a whole takes many further
    // ticks, wide enough a window to land the edit below before it finishes.
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 35)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let mut content = "targetword\n".to_string();
    content.push_str(&"filler\n".repeat(400));
    std::fs::write(&path, &content).unwrap();
    open(&mut ed, &path);

    // Give the `on-buffer-open`-triggered walk a few ticks to fold
    // "targetword" into "building" before interrupting it.
    ed.settle();
    std::thread::sleep(Duration::from_millis(80));
    ed.settle();

    // Delete "targetword" from line 1, then restart the walk.
    type_cmd(&mut ed, ":1");
    ed.feed_key(key('d'));
    ed.feed_key(key('w'));
    queue_word_chars_reindex(&mut ed);

    ed.feed_key(key('i'));
    wait_for_word_gone(&mut ed, "targetword");
}

#[test]
fn fuzzy_match_is_opt_in() {
    let tmp = tempfile::tempdir().unwrap();
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "roundtrip\n\n").unwrap();

    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "rtp");
    trigger_completion(&mut ed);
    assert!(
        !menu_labels(&ed).contains(&"roundtrip".to_string()),
        "default 'string match must reject a subsequence-only candidate"
    );
    drop(ed);
    drop(guard);

    let tmp2 = tempfile::tempdir().unwrap();
    let guard2 = RuntimeDirs::new();
    let mut ed2 = setup(
        &guard2,
        tmp2.path(),
        Some(r#"(hashmap (make-default-comparator) 'match 'fuzzy)"#),
    );
    open(&mut ed2, &path);
    ed2.feed_key(key_down());
    ed2.feed_key(key('i'));
    type_in_insert(&mut ed2, "rtp");
    trigger_completion(&mut ed2);
    assert!(
        menu_labels(&ed2).contains(&"roundtrip".to_string()),
        "#:config (hashmap (make-default-comparator) 'match 'fuzzy) must accept a subsequence match"
    );
}

#[test]
fn word_chars_extends_what_counts_as_a_word() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    // Set the *global* default before opening the fixture, rather than a
    // buffer-scoped override after: the buffer this plugin cares about
    // doesn't exist yet, and setting it first means the very first index
    // (built synchronously by `on-buffer-open`) already sees it, with no
    // need to force a second reindex.
    type_cmd(&mut ed, ":set global word-chars=-");
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "foo-bar\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    let got = menu_labels(&ed);
    assert!(got.contains(&"foo-bar".to_string()), "{got:?}");
    // Negative control: without this, "foo-bar" being present would just as
    // well be explained by "foo" and "bar" each separately matching the
    // (empty) prefix and Rust's own re-ranking coincidentally listing
    // "foo-bar" too, so it wouldn't prove the tokenizer actually joined them
    // into one word. Since "foo-bar" is the *only* text in the buffer, "foo"
    // and "bar" can only appear as their own labels if the scan split on
    // `-` instead of treating it as a word char.
    assert!(!got.contains(&"foo".to_string()), "{got:?}");
    assert!(!got.contains(&"bar".to_string()), "{got:?}");
}

/// Non-ASCII *punctuation* is a word boundary. An em dash between two words
/// must not merge them into one unreachable candidate. `split-words`
/// classifies exactly, so both halves are offered separately.
#[test]
fn non_ascii_punctuation_does_not_merge_the_words_around_it() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "foo\u{2014}bar\n").unwrap(); // em dash
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    let got = menu_labels(&ed);
    assert!(got.contains(&"foo".to_string()), "{got:?}");
    assert!(got.contains(&"bar".to_string()), "{got:?}");
    assert!(!got.contains(&"foo\u{2014}bar".to_string()), "{got:?}");
}

/// Same rule for a different character: a curly apostrophe (U+2019) must split the
/// word around it rather than being absorbed into it.
#[test]
fn a_curly_apostrophe_splits_the_word_around_it() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "l\u{2019}\u{e9}l\u{e9}ment\n").unwrap(); // l'élément
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    let got = menu_labels(&ed);
    assert!(got.contains(&"\u{e9}l\u{e9}ment".to_string()), "{got:?}");
}

/// A combining-mark accent must stay attached
/// to its word, not read as a boundary: `café` spelled as `e` + U+0301
/// (combining acute), not the precomposed codepoint, is the case that
/// actually exercises grapheme-cluster handling rather than a single-char
/// classification.
#[test]
fn a_combining_mark_stays_attached_to_its_word() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "cafe\u{0301} latte\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    let got = menu_labels(&ed);
    assert!(got.contains(&"cafe\u{0301}".to_string()), "{got:?}");
    assert!(got.contains(&"latte".to_string()), "{got:?}");
}

#[test]
fn an_invalid_match_config_fails_the_load() {
    let guard = RuntimeDirs::new();
    write_core_plugin(&guard, "buffer-words", BUFFER_WORDS_PLUGIN);
    write_core_plugin(&guard, "stdlib", STDLIB_PLUGIN);
    assert_core_plugin_load_fails(
        guard.dirs(),
        r#"(load-plugin! "core:stdlib") (load-plugin! "core:buffer-words" #:config (hashmap (make-default-comparator) 'match 'regex))"#,
        "buffer-words",
        &["must be one of"],
    );
}

#[test]
fn a_chars_budget_below_one_fails_the_load() {
    let guard = RuntimeDirs::new();
    write_core_plugin(&guard, "buffer-words", BUFFER_WORDS_PLUGIN);
    write_core_plugin(&guard, "stdlib", STDLIB_PLUGIN);
    assert_core_plugin_load_fails(
        guard.dirs(),
        r#"(load-plugin! "core:stdlib") (load-plugin! "core:buffer-words" #:config (hashmap (make-default-comparator) 'chars 0))"#,
        "buffer-words",
        &["must be an integer >= 1"],
    );
}

/// Closing a buffer mid-walk must cancel its timer chain rather than leave
/// an orphaned continuation running against a since-replaced (or absent)
/// entry. There's no clean seam to assert the entry is actually gone from
/// Scheme state, so this observes the property that matters from Rust: the
/// orphaned continuation, if the cancel didn't happen, would eventually
/// fire and either panic or write into whatever the same buffer id's entry
/// becomes next. Draining well past when the walk would have finished, with
/// no panic, is the achievable proxy for "no leak."
#[test]
fn closing_a_buffer_drops_its_index() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 1)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let content = "filler\n".repeat(20);
    std::fs::write(&path, &content).unwrap();
    open(&mut ed, &path);
    ed.execute_typed("bd", None).unwrap();
    for _ in 0..20 {
        ed.settle();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A word past the point where the forward scan exhausts the buffer must
/// still be found by the backward scan: the common case once the cursor
/// is near the end.
///
/// `a_word_many_lines_past_the_cursor_is_offered` doesn't exercise this: it
/// anchors at line 0, where the forward side never empties out. This test
/// anchors at the buffer's *last* line instead (the forward side exhausts
/// on tick 1) and places the target word inside a backward tick's window
/// (`'chars 70`), at a fixed, predictable offset.
#[test]
fn a_word_before_the_cursor_survives_the_forward_side_emptying_out() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 70)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    // 60 lines, 1-based. The first tick's backward window, anchored at line
    // 60, is lines 51..59; line 57 sits at offset 6 into it.
    let text = numbered_text(60, |n| {
        if n == 57 { "buried_word" } else { "filler" }.to_string()
    });
    std::fs::write(&path, text).unwrap();
    open(&mut ed, &path);
    goto_line_and_reindex(&mut ed, 60);
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "buried_word");
}

/// Closing the *last* open buffer frees its slot and opens a fresh scratch
/// buffer under a brand new `BufferId`: a genuine open, so `bw/reindex!`
/// picks it up via the plugin's own `on-buffer-open` handler like any other
/// freshly opened buffer (see README.md's "Cursor-outward, line-windowed
/// indexing").
#[test]
fn typing_in_the_replacement_scratch_after_closing_the_last_buffer_is_indexed() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "alpha\n").unwrap();
    let bid = open(&mut ed, &path);
    // `Editor::open` always seeds a startup scratch buffer alongside `bid`
    // (`Editor::open`'s own doc), so `bid` isn't the *only* open buffer yet.
    // Closing it now would just switch focus to that scratch, not hit
    // the last-buffer path. Switch to it and close it first, so `bid` really
    // is the last buffer standing when it's closed next.
    type_cmd(&mut ed, ":bprev");
    ed.execute_typed("bd", None).unwrap();
    assert_eq!(
        ed.focused_buffer_id(),
        bid,
        "closing the startup scratch must fall back to the only other buffer"
    );

    ed.execute_typed("bd", None).unwrap();
    assert!(
        ed.state.buffers.try_get(bid).is_none(),
        "the closed buffer's own slot must be freed, not reused"
    );
    assert_ne!(
        ed.focused_buffer_id(),
        bid,
        "the fresh scratch buffer must have its own, different BufferId"
    );
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "resurrected_word ");
    wait_for_word(&mut ed, "resurrected_word");
}

/// Restarting the walk while an earlier walk is still mid-flight doesn't
/// lose coverage at either end: the restarted walk starts from an empty word
/// set and still covers the whole buffer, and the cancelled walk's ticks
/// never run (README.md's "Staleness"). A tick already due when the restart
/// cancels it is `cancel_timer_drops_a_thunk_already_queued`'s case
/// (`timers.rs`).
#[test]
fn restarting_the_walk_mid_flight_still_reaches_both_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 35)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let text = numbered_text(160, |n| {
        match n {
            10 => "far_back",
            150 => "far_fwd",
            _ => "filler",
        }
        .to_string()
    });
    std::fs::write(&path, text).unwrap();
    open(&mut ed, &path);
    goto_line_and_reindex(&mut ed, 80);
    // The walk goes outward from line 80. Each tick covers 5 `filler` lines
    // in both directions, so the walk is about 16 ticks, and the words reach
    // the candidate list only once all of them have run.
    // Ticks run only when the editor settles, so none run during the sleep.
    std::thread::sleep(Duration::from_millis(200));
    ed.settle();
    // A second restart while the first walk is still mid-flight.
    queue_word_chars_reindex(&mut ed);
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "far_back");
    wait_for_word(&mut ed, "far_fwd");
}

/// `bw/reindex!` clamps the backward window's upper bound against the
/// buffer's *live* line count on every tick, the same way the forward
/// window's is already clamped (see README.md's "Cursor-outward,
/// line-windowed indexing"). Without it, a walk started on a large buffer
/// whose backward anchor is still well above 0 raises once the buffer
/// shrinks out from under it (`:e!` onto a shorter file, a big delete, an
/// LSP `applyEdit`) instead of adapting: `buffer-lines` raises on an
/// out-of-bounds range rather than clamping it.
#[test]
fn the_index_recovers_when_the_buffer_shrinks_mid_walk() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 35)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let big_content = "filler\n".repeat(500);
    std::fs::write(&path, &big_content).unwrap();
    open(&mut ed, &path);
    goto_line_and_reindex(&mut ed, 250);
    // The walk makes real progress outward from line 250 in both
    // directions, but 500 lines at 5 per tick is far from done.
    std::thread::sleep(Duration::from_millis(200));
    ed.settle();

    std::fs::write(&path, "tiny\n").unwrap();
    ed.execute_typed("e!", None).unwrap();

    for _ in 0..15 {
        ed.settle();
        if let Some(msg) = ed.state.status_msg.text() {
            assert!(
                !msg.contains("buffer-lines"),
                "the stale walk's backward window must clamp instead of raising: {msg}"
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "tiny");
}

/// The exact-token exclusion (README.md's "Matching") filters against the
/// *live* token, not the prefix at the moment `Ctrl-Space` was first
/// pressed. This needs no re-invocation: `CompletionSession::rerank_
/// open_session` re-ranks the session's already-answered items against the
/// live token after every edit regardless, and `CompletionItem::
/// is_noop_for` is what that re-rank consults.
#[test]
fn the_exact_token_exclusion_tracks_further_typing() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "cat catalog\n\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "ca");
    trigger_completion(&mut ed);
    let got = menu_labels(&ed);
    assert!(got.contains(&"cat".to_string()), "{got:?}");

    ed.feed_key(key('t'));
    ed.settle();
    let got = menu_labels(&ed);
    assert!(
        !got.contains(&"cat".to_string()),
        "typing to an exact word match must exclude it once re-invoked: {got:?}"
    );
    assert!(got.contains(&"catalog".to_string()), "{got:?}");
}

/// A trigger fired while the background walk is still partial does not
/// freeze that partial answer: once the walk finishes, it pushes its own
/// completed word list straight to the still-open invocation
/// (`bw/push-finished-answer!`, README.md's "Pushing a finished index to
/// an open menu"), with no further keystroke and no fresh `Ctrl-Space` required.
#[test]
fn a_menu_opened_before_the_walk_finishes_catches_up_once_it_does() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(
        &guard,
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'chars 140)"#),
    );
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    let mut content = "filler\n".repeat(300);
    content.push_str("late_word\n");
    std::fs::write(&path, &content).unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    // One trigger, up front, before the background walk can possibly have
    // reached `late_word` (300 lines at 20 per tick needs multiple ticks).
    ed.feed_key(key_ctrl(' '));
    ed.settle();
    assert!(!menu_labels(&ed).contains(&"late_word".to_string()));
    assert!(
        ed.state
            .input
            .buffer_completion()
            .is_some_and(|session| session.is_pending()),
        "a partial answer leaves the request open"
    );

    // No further keystroke: the walk's own push is what has to surface
    // `late_word`, once it finishes on its own timer chain.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        ed.settle();
        if menu_labels(&ed).contains(&"late_word".to_string()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the walk's finished-answer push never arrived"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A *global* `word-chars` change reindexes every open buffer
/// (`on-option-change`, README.md's "`word-chars` invalidation"), unlike
/// `word_chars_extends_what_counts_as_a_word` above, which sets the option
/// before the buffer is even opened (so the very first index already sees
/// it), this sets it on an *already-indexed* buffer with no intervening
/// edit, which only the new hook can catch.
#[test]
fn a_global_word_chars_change_reindexes_an_already_open_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "foo-bar\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    assert!(
        !menu_labels(&ed).contains(&"foo-bar".to_string()),
        "sanity: default word-chars must not join foo-bar yet: {:?}",
        menu_labels(&ed)
    );

    // Two Escapes, not one: the first closes the still-open completion
    // popup from `trigger_completion` above, the second leaves Insert mode. A single
    // Escape here would leave the editor in Insert mode, and the ":set..."
    // below would be typed as literal buffer text instead of run as a
    // command.
    ed.feed_key(key_esc());
    ed.feed_key(key_esc());
    type_cmd(&mut ed, ":set global word-chars=-");
    ed.feed_key(key('i'));
    wait_for_word(&mut ed, "foo-bar");
}

/// The plan's reason for existing: `core:buffer-words` and `core:lsp`
/// sharing one buffer, exercising multi-source ranking (`#:priority`) with
/// two real, independently-motivated sources. Nothing else in the
/// codebase does this today. `RealRuntimeDirs` rather than
/// `RuntimeDirs`: `core:lsp` is multi-file (see `git_diff_plugin.rs`'s
/// module doc for the same reasoning), and it picks up this plugin's own
/// real, just-shipped `runtime/plugins/core/buffer-words/plugin.scm` too,
/// no separate staging needed.
#[test]
fn buffer_words_and_lsp_rank_together_lsp_first() {
    use hume_lsp::test_util::RecordingLspBackend;

    let tmp = tempfile::tempdir().unwrap();
    let guard = RealRuntimeDirs::new();

    let (mut backend, _notifications, requests) = RecordingLspBackend::new();
    backend.respond_to(
        "initialize",
        serde_json::json!({ "capabilities": { "completionProvider": {} } }),
    );
    backend.respond_to(
        "textDocument/completion",
        serde_json::json!([{"label": "lsp_item"}]),
    );

    let mut ed = open_with_lsp(&guard, tmp.path(), "-[b]>uffer_word\n", backend);

    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    ed.drain_lsp();
    ed.settle();

    let got = menu_labels(&ed);
    assert!(
        got.iter().any(|l| l == "buffer_word"),
        "buffer-words' own candidate missing: {got:?}"
    );
    assert!(
        got.iter().any(|l| l == "lsp_item"),
        "core:lsp's candidate missing: {got:?}"
    );
    assert_eq!(
        got.iter().position(|l| l == "lsp_item"),
        Some(0),
        "core:lsp's higher #:priority must rank it first: {got:?}"
    );
    assert!(request_count(&requests, "textDocument/completion") >= 1);
}

/// `core:buffer-words` never passes `#:resolve #t`, so accepting one of its
/// items must send no `completionItem/resolve` request, even in a buffer
/// whose attached server advertises `resolveProvider`. Before the
/// `#:resolve` gate, `accept`'s only condition was "no additionalTextEdits
/// and the buffer has a server with resolveProvider", true of any item in
/// this buffer, buffer-words' own `{"label": …}` items included, so the
/// server would have been sent an item it never produced.
#[test]
fn accepting_a_buffer_words_item_never_sends_completion_item_resolve() {
    use hume_lsp::test_util::RecordingLspBackend;

    let tmp = tempfile::tempdir().unwrap();
    let guard = RealRuntimeDirs::new();

    let (mut backend, _notifications, requests) = RecordingLspBackend::new();
    backend.respond_to(
        "initialize",
        serde_json::json!({
            "capabilities": {
                "completionProvider": {"resolveProvider": true}
            }
        }),
    );
    backend.respond_to("textDocument/completion", serde_json::json!([]));

    // Mixed-case identifier, not `bw/case-twin`-eligible (an inner capital
    // means its tail isn't already all-lowercase). This test's exact-list
    // assertion needs buffer-words to answer with exactly one item.
    let mut ed = open_with_lsp(&guard, tmp.path(), "-[b]>ufferWord\n", backend);

    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    ed.drain_lsp();
    ed.settle();

    let got = menu_labels(&ed);
    assert_eq!(
        got,
        vec!["bufferWord"],
        "core:lsp answered empty; only buffer-words' item is on offer: {got:?}"
    );
    ed.feed_key(key_enter());
    ed.settle();

    assert_eq!(
        request_count(&requests, "completionItem/resolve"),
        0,
        "a buffer-words item must never trigger resolve, regardless of the buffer's server capabilities"
    );
}

/// The same identifier from `core:lsp` and `core:buffer-words` must show
/// once, not twice: `core:lsp`'s own plain (no textEdit, no
/// additionalTextEdits) item is a duplicate of buffer-words' own, and
/// `core:lsp`'s higher `#:priority` decides which one survives.
#[test]
fn a_plain_item_lsp_and_buffer_words_both_answer_is_shown_once_as_the_higher_priority_ones() {
    use hume_lsp::test_util::RecordingLspBackend;

    let tmp = tempfile::tempdir().unwrap();
    let guard = RealRuntimeDirs::new();

    let (mut backend, _notifications, _requests) = RecordingLspBackend::new();
    backend.respond_to(
        "initialize",
        serde_json::json!({ "capabilities": { "completionProvider": {} } }),
    );
    backend.respond_to(
        "textDocument/completion",
        serde_json::json!([{"label": "bufferWord", "insertText": "bufferWord"}]),
    );

    // Mixed-case identifier, not `bw/case-twin`-eligible: see the sibling
    // test above's identical comment; this test needs LSP's and
    // buffer-words' items to carry the exact same one label for the dedup
    // check below to mean anything.
    let mut ed = open_with_lsp(&guard, tmp.path(), "-[b]>ufferWord\n", backend);

    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    ed.drain_lsp();
    ed.settle();

    let got = menu_labels(&ed);
    assert_eq!(
        got,
        vec!["bufferWord"],
        "the same label from two sources must be deduplicated to one row: {got:?}"
    );

    let top = ed
        .state
        .input
        .buffer_completion()
        .expect("session open")
        .top(20, &ed.state.config.completion_sources);
    assert_eq!(
        top[0]["source"], "lsp",
        "core:lsp's #:priority 10 beats buffer-words' default 0, so its own \
         (surviving) item is the one shown: {top:?}"
    );
}

/// Once anything is typed, `core:lsp`'s `'fuzzy` match (a real score above
/// `0`) always outranks `core:buffer-words`' own `'string` match (tied at
/// `0`), not merely "can", the way an earlier draft of this doc described
/// it. This is policy (`MatchKind::String`'s own doc,
/// `hume-editor/src/editor/completion/session.rs`), not a gap: in an
/// LSP-attached buffer, LSP should win once the user narrows by typing.
/// `#:priority` only ever decides a *tied* score, which this typed-prefix
/// case never reaches. Different labels here (unlike the dedup test
/// above) so nothing gets hidden as a duplicate and this pins ranking
/// alone.
#[test]
fn once_something_is_typed_lsp_always_outranks_buffer_words() {
    use hume_lsp::test_util::RecordingLspBackend;

    let tmp = tempfile::tempdir().unwrap();
    let guard = RealRuntimeDirs::new();

    let (mut backend, _notifications, _requests) = RecordingLspBackend::new();
    backend.respond_to(
        "initialize",
        serde_json::json!({ "capabilities": { "completionProvider": {} } }),
    );
    backend.respond_to(
        "textDocument/completion",
        serde_json::json!([{"label": "buffer_analog", "insertText": "buffer_analog"}]),
    );

    let mut ed = open_with_lsp(&guard, tmp.path(), "-[b]>uffer_word_target\n\n", backend);

    // Second (blank) line, so buffer-words' own index (built from the
    // whole buffer, "buffer_word_target" included) has a real candidate
    // to offer for the "buf" typed here, distinct from the typed text
    // itself (which `is_noop_for` would otherwise drop as an exact match).
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "buf");
    trigger_completion(&mut ed);
    ed.drain_lsp();
    ed.settle();

    let got = menu_labels(&ed);
    assert!(
        got.iter().any(|l| l == "buffer_word_target"),
        "buffer-words' own candidate missing: {got:?}"
    );
    assert!(
        got.iter().any(|l| l == "buffer_analog"),
        "core:lsp's candidate missing: {got:?}"
    );
    assert_eq!(
        got.iter().position(|l| l == "buffer_analog"),
        Some(0),
        "core:lsp's real fuzzy score must beat buffer-words' flat 0, regardless of priority: {got:?}"
    );
}

/// A capitalized word (Titlecase: first letter up, rest down) also indexes
/// as its all-lowercase twin, so typing it mid-sentence (never capitalized
/// there) still finds it. See `plugin.scm`'s `bw/case-twin`. Covers a
/// non-ASCII first letter too: `Élan`'s twin is `élan`, not merely `Apply`'s
/// ASCII `apply`.
#[test]
fn a_capitalized_word_is_offered_lowercase_after_a_lowercase_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "Apply the patch. Élan vital.\n\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "ap");
    wait_for_word(&mut ed, "apply");
    let got = menu_labels(&ed);
    assert!(!got.contains(&"Apply".to_string()), "{got:?}");

    for _ in 0..2 {
        ed.feed_key(key_backspace());
    }
    type_in_insert(&mut ed, "él");
    wait_for_word(&mut ed, "élan");
    let got = menu_labels(&ed);
    assert!(!got.contains(&"Élan".to_string()), "{got:?}");
}

/// The reverse of the above: an all-lowercase word's Titlecase twin is
/// offered after an uppercase-led prefix, and only the twin (not the
/// as-written lowercase form), since that wouldn't match the case-sensitive
/// prefix gate at all.
#[test]
fn a_lowercase_word_is_offered_capitalized_after_an_uppercase_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "we apply it\n\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));
    type_in_insert(&mut ed, "Ap");
    wait_for_word(&mut ed, "Apply");
    let got = menu_labels(&ed);
    assert!(!got.contains(&"apply".to_string()), "{got:?}");
}

/// A word with an inner capital (`HashMap`, `iPhone`) or in ALL-CAPS
/// (`MAX_LEN`) gets no twin at all: `bw/case-twin` only flips a *plain*
/// word's first letter, never one whose tail already carries case
/// information that flipping the head would destroy.
#[test]
fn mixed_case_and_all_caps_words_get_no_twin() {
    let tmp = tempfile::tempdir().unwrap();
    let guard = RuntimeDirs::new();
    let mut ed = setup(&guard, tmp.path(), None);
    let file_dir = tempfile::tempdir().unwrap();
    let path = file_dir.path().join("f.txt");
    std::fs::write(&path, "HashMap MAX_LEN iPhone\n\n").unwrap();
    open(&mut ed, &path);
    ed.feed_key(key_down());
    ed.feed_key(key('i'));

    type_in_insert(&mut ed, "Hash");
    wait_for_word(&mut ed, "HashMap");
    let got = menu_labels(&ed);
    assert!(!got.contains(&"hashMap".to_string()), "{got:?}");

    for _ in 0..4 {
        ed.feed_key(key_backspace());
    }
    type_in_insert(&mut ed, "MAX");
    wait_for_word(&mut ed, "MAX_LEN");
    let got = menu_labels(&ed);
    assert!(!got.contains(&"mAX_LEN".to_string()), "{got:?}");

    for _ in 0..3 {
        ed.feed_key(key_backspace());
    }
    type_in_insert(&mut ed, "iPho");
    wait_for_word(&mut ed, "iPhone");
    let got = menu_labels(&ed);
    assert!(!got.contains(&"IPhone".to_string()), "{got:?}");
}
