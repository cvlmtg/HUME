//! Multi-cursor replacements: around each head (a completion accept and its
//! dot-repeat), of every grapheme in each selection (`r`), and of each
//! selection with its own value (`pipe`, case transforms). Also word-boundary
//! lookup.

use hume_editing::edit::Edited;
use hume_editing::edit::Landing;
use hume_editing::state::EditState;
use hume_editing::text::BufferText;
use hume_editing::word::{CharClass, WordChars};
use hume_rope::cluster::ClusterRange;
use hume_rope::offset::{CharOffset, ExclusiveRange};

use super::apply_edit;

/// Replace selection `i` with `values[i]`, in document order. Each result
/// covers its replacement and keeps its facing; an empty value leaves a
/// cursor on the cluster after the removed text.
///
/// # Panics
/// Panics if `values` and the selections differ in number.
pub fn replace_each_selection(state: EditState, values: &[String]) -> Edited {
    assert_eq!(
        values.len(),
        state.view().len(),
        "replace_each_selection: needs one value per selection"
    );
    apply_edit(state, |b, sel| {
        let mark = b.replace(sel.covered(), &values[sel.index()]);
        Landing::covering(mark, sel.facing())
    })
}

/// The start of the run of identifier (`Word`-class) clusters ending at
/// `pos`: the token immediately preceding it, or `pos` itself when the
/// cluster before it is not a word character. `chars` folds this buffer's
/// extra word characters into the scan, so a configured run (e.g. `foo-bar`
/// with `-` as a word char) is treated as one token, matching every other
/// word operation, including what the LSP completion fallback this backs is
/// replacing on the buffer's behalf.
pub fn word_start_before(text: &BufferText, pos: CharOffset, chars: WordChars<'_>) -> CharOffset {
    text.clusters()
        .before(text.snap(pos).into())
        .take_while(|cluster| chars.classify(cluster.first()) == CharClass::Word)
        .last()
        .map_or(pos, |cluster| cluster.start().offset())
}

/// What a replacement takes out around one head, in chars behind it and ahead
/// of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanAroundHead {
    pub back: usize,
    pub forward: usize,
}

impl SpanAroundHead {
    /// The word before `head` of `text`, over `chars`.
    pub fn word_before(text: &BufferText, head: CharOffset, chars: WordChars<'_>) -> Self {
        Self {
            back: head.chars_since(word_start_before(text, head, chars)),
            forward: 0,
        }
    }
}

/// The text a replacement takes out around the head it was made for.
///
/// It says what the same replacement takes out at any other head
/// ([`Self::span_at`]), which the two lengths alone can't: as many chars there
/// can reach into unrelated text, or past the start of the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextAroundHead {
    behind: String,
    ahead: String,
}

impl TextAroundHead {
    /// What `span` of `text` holds on each side of `head`.
    ///
    /// # Panics
    /// Panics if `head` is outside `span`, or `span` outside `text`.
    pub fn of(text: &BufferText, span: ExclusiveRange<CharOffset>, head: CharOffset) -> Self {
        Self {
            behind: text
                .slice(ExclusiveRange::new(span.start, head))
                .to_string(),
            ahead: text.slice(ExclusiveRange::new(head, span.end)).to_string(),
        }
    }

    /// What the replacement takes out at `head` of `text`: the same text, when
    /// it is around `head` too, or else the word before `head`, over `chars`.
    pub fn span_at(
        &self,
        text: &BufferText,
        head: CharOffset,
        chars: WordChars<'_>,
    ) -> SpanAroundHead {
        let back = self.behind.chars().count();
        let forward = self.ahead.chars().count();
        let same = back <= head.index() && forward <= text.end().chars_since(head) && {
            let start = head.retreat(back);
            let end = head.shift(forward as isize);
            text.slice(ExclusiveRange::new(start, head)) == self.behind.as_str()
                && text.slice(ExclusiveRange::new(head, end)) == self.ahead.as_str()
        };
        if same {
            SpanAroundHead { back, forward }
        } else {
            SpanAroundHead::word_before(text, head, chars)
        }
    }
}

/// Multi-cursor "the user typed this text here": replaces `spans[i]` around
/// selection `i`'s head, in document order, with `replacement`, and leaves a
/// cursor after it.
///
/// The spans are counts, so they hold through an earlier edit of the same
/// group that moved the heads, such as a completion's `additionalTextEdits`.
///
/// Where the spans of two cursors overlap (cursors closer than the span), the
/// text they share is deleted once and each cursor still receives
/// `replacement`.
///
/// # Panics
/// Panics if `spans` and the selections differ in number, or a span starts
/// before the text.
pub fn replace_around_cursors(
    state: EditState,
    spans: &[SpanAroundHead],
    replacement: &str,
) -> Edited {
    assert_eq!(
        spans.len(),
        state.view().len(),
        "replace_around_cursors: needs one span per selection"
    );
    apply_edit(state, |b, sel| {
        let head = sel.head().offset();
        let SpanAroundHead { back, forward } = spans[sel.index()];
        // A count can cut a cluster: the span widens to whole clusters.
        let chars = ExclusiveRange::new(head.retreat(back), head.shift(forward as isize));
        let mark = match b.text().covering(chars) {
            Some(span) => b.replace(span, replacement),
            None => b.insert(sel.head(), replacement),
        };
        Landing::cursor(mark.end())
    })
}

/// Replace every grapheme in every selection with `ch` (normal-mode `r`).
///
/// - **Cursor selection**: the single character under the cursor is replaced.
///   The cursor remains on the replacement character.
/// - **Multi-character selection**: every grapheme in the selected region is
///   replaced with `ch`, preserving the selection direction. Multi-codepoint
///   grapheme clusters (e.g. `é` = U+0065 + U+0301) are replaced atomically:
///   the replacement shrinks the cluster down to one char without orphaning
///   combining marks.
/// - **Newline skipping**: `\n` graphemes are never replaced; they are
///   retained as-is. This preserves line structure when the selection spans
///   multiple lines. The structural trailing `\n` is protected by the same
///   rule.
pub fn replace_selections(state: EditState, ch: char) -> Edited {
    apply_edit(state, |b, sel| {
        let text = b.text();
        // A cursor typing a pair char resolves open/close from what it sits
        // on; see `surround::smart_replace_char`.
        let current = crate::pair::delimiter_at(text, sel.start(), crate::surround::is_pair_char)
            .map(|(_, ch)| ch)
            .or_else(|| text.char_at(sel.start().offset()));
        let effective_ch = match current {
            Some(current) if sel.is_cursor() => {
                crate::surround::smart_replace_char(ch, current, sel.index())
            }
            _ => ch,
        };
        let mark = b.keep(sel.covered());
        // One replace per run of clusters between `\n`s; the `None` after the
        // last cluster closes the final run.
        let mut run: Option<(ClusterRange, usize)> = None;
        for cluster in sel.clusters().map(Some).chain(std::iter::once(None)) {
            match cluster {
                Some(cluster) if cluster.first() != '\n' => {
                    let (range, count) = run.get_or_insert((cluster.range(), 0));
                    *range = range.hull(cluster.range());
                    *count += 1;
                }
                _ => {
                    if let Some((range, count)) = run.take() {
                        b.replace(
                            range,
                            &std::iter::repeat_n(effective_ch, count).collect::<String>(),
                        );
                    }
                }
            }
        }
        Landing::covering(mark, sel.facing())
    })
}
