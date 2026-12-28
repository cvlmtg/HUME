use hume_core::Count;
use std::sync::Arc;

use super::super::search::SearchPattern;
use hume_editing::selection::{Facing, Selection, SelectionSet};
use hume_editing::state::EditState;
use hume_editing::word::{CharClass, WordChars, is_word_boundary};
use hume_engine::pipeline::EngineView;
use hume_engine::types::EditorMode;
use hume_ops::MotionMode;
use hume_ops::search::{
    MatchScan, MatchSeed, PatternError, SearchDirection, SearchFlags, find_all_matches,
    render_search_input, word_search_pattern,
};
use hume_ops::selection_cmd::{SiftFailure, sift};
use hume_ops::text_object::inner_word_impl;

use super::super::input_stack::{
    PaneSnapshot, SearchLayer, SearchOrigin, SiftLayer, commit_search, preview_search,
};
use super::super::minibuf::history::HistoryKind;
use super::super::replay::WaitingInput;
use super::super::{EditorState, MiniBuffer};
use super::{
    CommandPane, FocusedPane, PendingDispatch, apply_pane_motion, doc, effective_word_chars,
    pane_selections, pane_view, set_pane_selections,
};
use crate::editor::error::CommandError;

// ── Search ────────────────────────────────────────────────────────────────────

/// Open the search prompt in `fp` for `then`, a `search-forward`/`-backward`
/// dispatched without its pattern, labelled `/` or `?` by `direction`.
/// `SearchLayer::setup` snapshots the current selections for cancel-restore
/// once the layer lands (see its own doc for why that capture happens there
/// rather than here).
pub(super) fn open_search_prompt(
    state: &mut EditorState,
    view: &mut EngineView,
    fp: FocusedPane,
    direction: SearchDirection,
    then: PendingDispatch,
    input: WaitingInput,
) {
    let (prompt, history) = match direction {
        SearchDirection::Forward => ("/", HistoryKind::SearchForward),
        SearchDirection::Backward => ("?", HistoryKind::SearchBackward),
    };
    let resume_extend = state.input.mode() == EditorMode::Extend;
    state.push_mode_layer(
        view,
        SearchLayer::new(
            input,
            MiniBuffer::new(prompt, None, history),
            PaneSnapshot::new(fp.pid()),
            direction,
            then,
            resume_extend,
        ),
    );
}

/// Search `t` for `raw` from its current selections: the preview the prompt
/// runs per keystroke, then the commit. An empty or invalid pattern touches
/// nothing; a pattern with no match is still recorded and reported as "no
/// match".
fn search_with_pattern(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    direction: SearchDirection,
    mode: MotionMode,
    raw: &str,
) -> Result<(), CommandError> {
    let bid = t.bid(view);
    let sels = pane_selections(state, view, t).clone();
    let origin = |sels| SearchOrigin {
        pane: t.pid(),
        bid,
        sels,
    };
    let matched = preview_search(state, origin(sels.clone()), direction, mode, raw)
        .map_err(|e| pattern_error(raw, e))?;
    commit_search(state, view, raw.to_string(), origin(sels));
    if matched {
        Ok(())
    } else {
        Err(CommandError::transient("no match"))
    }
}

/// What a search or sift command reports when `raw` gives no regex.
fn pattern_error(raw: &str, e: PatternError) -> CommandError {
    match e {
        PatternError::Empty => CommandError::new("empty pattern"),
        PatternError::Invalid => CommandError::new(format!("invalid pattern: {raw}")),
    }
}

/// Search forward for `pattern`.
pub(in crate::editor) fn cmd_search_forward(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    mode: MotionMode,
    pattern: &str,
) -> Result<(), CommandError> {
    search_with_pattern(state, view, t, SearchDirection::Forward, mode, pattern)
}

/// Search backward for `pattern`.
pub(in crate::editor) fn cmd_search_backward(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    mode: MotionMode,
    pattern: &str,
) -> Result<(), CommandError> {
    search_with_pattern(state, view, t, SearchDirection::Backward, mode, pattern)
}

/// `t`'s buffer's active search pattern, compiled from the `'s'` register
/// when the buffer has none. `Err` when neither yields a usable pattern.
fn ensure_search_pattern<'a>(
    state: &'a mut EditorState,
    view: &EngineView,
    t: CommandPane,
) -> Result<&'a SearchPattern, CommandError> {
    let slot = &mut state.buffers.get_mut(t.bid(view)).search_pattern;
    let sp = match slot.take() {
        Some(sp) => sp,
        None => {
            let pattern = state.registers.search_register().unwrap_or("");
            SearchPattern::compile(pattern).map_err(|e| match e {
                PatternError::Empty => CommandError::transient("no search pattern"),
                PatternError::Invalid => CommandError::transient("invalid search pattern"),
            })?
        }
    };
    Ok(slot.insert(sp))
}

/// Shared body for `search-next` / `search-prev` / extend variants.
///
/// Reads the cached `search_regex` (compiled during the search session), or
/// recompiles from the `'s'` register if the cache is empty. Repeats `count`
/// times (e.g. `3n` jumps 3 matches forward). Moves or extends the primary
/// selection depending on `extend` (or, when the pattern's `m` flag is set,
/// every selection independently). Both are `MatchScan::advance`/`advance_all`,
/// which also back live search's preview (`update_live_search` in
/// `input_stack/search.rs`); this is the `PastSelection` seed, that one is
/// `AtSelection`.
fn search_jump(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    count: usize,
    direction: SearchDirection,
    mode: MotionMode,
) -> Result<(), CommandError> {
    let sp = ensure_search_pattern(state, view, t)?;
    let regex = Arc::clone(&sp.regex);
    let multi = sp.multi();
    let bid = t.bid(view);
    let text = doc(state, view, t).text();
    let matches = state.buffers.get(bid).search_matches.matches(text);
    let scan = MatchScan {
        text,
        regex: &regex,
        cached: (!matches.is_empty()).then_some(matches),
        direction,
        mode,
        seed: MatchSeed::PastSelection,
    };

    let current = EditState::bind(scan.text.clone(), pane_selections(state, view, t).clone());
    if multi {
        let Some((new_state, primary_wrapped)) = scan.advance_all(current, count) else {
            return Err(CommandError::transient("no match"));
        };
        t.state_mut(&mut state.panes.entries, view)
            .search_cursor
            .wrapped = primary_wrapped;
        set_pane_selections(state, view, t, new_state.into_selections());
        return Ok(());
    }

    match scan.advance(current.view().primary(), count) {
        Some((new_sel, wrapped)) => {
            t.state_mut(&mut state.panes.entries, view)
                .search_cursor
                .wrapped = wrapped;
            let moved = current.replace_primary(new_sel);
            set_pane_selections(state, view, t, moved.into_selections());
            Ok(())
        }
        None => Err(CommandError::transient("no match")),
    }
}

/// Clear the active search regex and dismiss all match highlights.
pub(in crate::editor) fn cmd_clear_search(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    _mode: MotionMode,
) -> Result<(), CommandError> {
    let bid = t.bid(view);
    super::super::search::ops::clear_buffer_search(
        &mut state.buffers,
        &mut state.panes.entries,
        bid,
    );
    Ok(())
}

pub(in crate::editor) fn cmd_search_next(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    count: Count,
    mode: MotionMode,
) -> Result<(), CommandError> {
    search_jump(state, view, t, count.get(), SearchDirection::Forward, mode)
}
pub(in crate::editor) fn cmd_search_prev(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    count: Count,
    mode: MotionMode,
) -> Result<(), CommandError> {
    search_jump(state, view, t, count.get(), SearchDirection::Backward, mode)
}

// ── Select all matches ────────────────────────────────────────────────────────

pub(in crate::editor) fn cmd_select_all_matches(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    _mode: MotionMode,
) -> Result<(), CommandError> {
    let regex = Arc::clone(&ensure_search_pattern(state, view, t)?.regex);

    let text = doc(state, view, t).text();
    let matches = find_all_matches(text, &regex);
    if matches.is_empty() {
        return Err(CommandError::transient("no matches"));
    }

    let sels: Vec<Selection> = matches
        .into_iter()
        .map(|span| Selection::covering(span, Facing::Forward))
        .collect();
    let selected = SelectionSet::new(text, sels, 0);
    set_pane_selections(state, view, t, selected);
    Ok(())
}

// ── Sift within (s) ──────────────────────────────────────────────────────────

/// Sift the selections in `t` by `pattern` ([`sift`]).
pub(in crate::editor) fn cmd_sift_within(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    _mode: MotionMode,
    pattern: &str,
) -> Result<(), CommandError> {
    let reuse = state.sift_reuse.take();
    let reused = reuse.and_then(|r| {
        r.result_for(
            t.pid(),
            t.bid(view),
            pane_selections(state, view, t),
            pattern,
        )
    });
    if let Some(sifted) = reused {
        set_pane_selections(state, view, t, sifted);
        return Ok(());
    }
    let sels = pane_selections(state, view, t).clone();
    #[cfg(test)]
    {
        state.sift_scans += 1;
    }
    let sifted = sift(
        EditState::bind(doc(state, view, t).text().clone(), sels),
        pattern,
    )
    .map_err(|e| match e {
        SiftFailure::Pattern(e) => pattern_error(pattern, e),
        SiftFailure::Cursors => {
            CommandError::transient("sift-within needs a selection wider than one character")
        }
        SiftFailure::NoMatch => CommandError::transient("no match"),
        SiftFailure::AllMatch => CommandError::transient("every selection matches"),
    })?;
    set_pane_selections(state, view, t, sifted.into_selections());
    Ok(())
}

/// Open the sift prompt in `fp` for `then`, a `sift-within` dispatched
/// without its pattern. `SiftLayer::setup` snapshots the current selections
/// once the layer lands; see `SearchLayer::setup`'s doc for why the capture
/// happens there rather than here.
pub(super) fn open_sift_prompt(
    state: &mut EditorState,
    view: &mut EngineView,
    fp: FocusedPane,
    then: PendingDispatch,
    input: WaitingInput,
) {
    state.push_mode_layer(
        view,
        SiftLayer::new(
            input,
            MiniBuffer::new("⫽", None, HistoryKind::Sift),
            PaneSnapshot::new(fp.pid()),
            then,
        ),
    );
}

// ── Search word under cursor (*) ─────────────────────────────────────────────

pub(in crate::editor) fn cmd_search_word_under_cursor(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    _mode: MotionMode,
) -> Result<(), CommandError> {
    let buf_id = t.bid(view);
    let chars = effective_word_chars(state.buffers.get(buf_id), &state.settings);
    let text = doc(state, view, t).text();
    let primary = pane_view(state, view, t).primary();

    // Always search the word under the head, regardless of any existing selection
    // (matches Vim: `*` targets the word under the cursor, not the visual selection).
    //
    // No-op on \n or whitespace: no word to search for. On \n, inner_word_impl
    // would otherwise expand the cursor to the adjacent \n run and set a useless
    // newline regex; on whitespace, it would expand to the whitespace run itself
    // and set a bare-space pattern (Vim instead scans to the nearest word; HUME
    // no-ops rather than adding that scan).
    if matches!(
        chars.classify(text.char_at(primary.head().offset()).unwrap_or('\n')),
        CharClass::Eol | CharClass::Space
    ) {
        return Ok(());
    }
    let Some(range) = inner_word_impl(text, primary.head(), is_word_boundary, chars) else {
        return Ok(());
    };
    // Read before the selection is written, which borrows `state` mutably
    // and so ends the `text` and `chars` borrows.
    let word = text.slice(range.chars()).to_string();
    let raw = word_search_input(&word, chars);

    apply_pane_motion(state, view, t, |st| {
        st.replace_primary(Selection::covering(range, Facing::Forward))
    });

    set_search_pattern(state, view, t, raw)
}

/// The search input `*` sets for `word`: [`word_search_pattern`] under no
/// flags, rendered as it would be typed at the `/` prompt. Also what
/// `(word-search-pattern buffer word)` returns.
pub(in crate::editor) fn word_search_input(word: &str, chars: WordChars<'_>) -> String {
    render_search_input(SearchFlags::default(), &word_search_pattern(word, chars))
}

// ── Search selection (Ctrl-/) ────────────────────────────────────────────────

/// Use the primary selection's literal text as the search pattern. Unlike
/// `*`, no whole-word anchors and no word expansion. Selects the exact text
/// the user already highlighted, so `n`/`N` cycle its other occurrences
/// (Helix's `search_selection`).
pub(in crate::editor) fn cmd_search_selection(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    _mode: MotionMode,
) -> Result<(), CommandError> {
    let selected = String::from(pane_view(state, view, t).primary().slice());

    // No-op on a bare structural newline (a collapsed cursor sitting on one):
    // a raw `\n` pattern would match every line end, the same "useless
    // newline regex" `*` avoids above. A multi-char selection that merely
    // *contains* a newline (e.g. a whole-line selection) keeps the literal
    // semantics this command promises; only the single-newline case is
    // guarded.
    if selected == "\n" {
        return Ok(());
    }

    let flags = SearchFlags {
        verbatim: true,
        ..SearchFlags::default()
    };
    set_search_pattern(state, view, t, render_search_input(flags, &selected))
}

/// Compile `raw`, search input in the `/` prompt's form, write it to the
/// search register, and set it as `t`'s buffer's active search pattern.
/// Shared tail of `*` and Ctrl-/. Both set the same (register, pattern) pair
/// that live search sets on confirm; the match-cache/highlights are rebuilt
/// lazily per-frame regardless of which path set the pattern. Fails,
/// changing nothing, when `raw` does not compile: a selection past the
/// regex size limit.
///
/// Callers render `raw` through `render_search_input` rather than handing
/// over a bare pattern, so `SearchPattern::compile` stays the crate's one
/// compilation path; see `render_search_input`'s own doc for why the round
/// trip is safe for both callers.
fn set_search_pattern(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    raw: String,
) -> Result<(), CommandError> {
    let sp = SearchPattern::compile(&raw)
        .map_err(|_| CommandError::transient("invalid search pattern"))?;
    state.registers.set_search_register(raw);
    let bid = t.bid(view);
    state.buffers.get_mut(bid).search_pattern = Some(sp);
    Ok(())
}
