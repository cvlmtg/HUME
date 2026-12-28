//! Comment toggling over the lines each selection covers.
//!
//! Selections sharing a line form one unit. A unit is commented when its
//! trimmed text is wrapped in one block comment pair, or when every line
//! that is not blank starts with a line token after its indent. The primary
//! selection's unit decides for all, or the first unit that is not blank when
//! the primary's lines are all blank: when it is commented, every unit is
//! uncommented, whichever kind it holds; otherwise every unit is commented
//! in its preferred kind.

use hume_core::{BlockCommentPair, CommentTokens, LineCommentTokens, is_space_char};
use hume_editing::edit::{Edited, Landing, Landings, edit};
use hume_editing::selection::EditView;
use hume_editing::state::EditState;
use hume_editing::text::{BufferText, TextVersion};
use hume_editing::word::blank_class;
use hume_rope::cluster::{ClusterBound, ClusterRange, ClusterStart};
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange, InclusiveRange};

use unicode_segmentation::UnicodeSegmentation;

use super::line_groups;
use crate::word_unit::{next_nonblank, prev_nonblank};

/// Which kind of comment a unit spanning several lines takes when its
/// language has both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiLineComments {
    Block,
    Line,
}

/// Why [`plan_comment_toggle`] made no plan.
#[derive(Debug, PartialEq, Eq)]
pub enum CommentPlanError<E> {
    /// The resolver's error.
    Tokens(E),
    /// A unit's text holds the end token of the block comment it would
    /// take, which would close the comment early, and its language has no
    /// line comment.
    BlockEndInside(String),
}

/// The edits [`plan_comment_toggle`] computed, for the text it read.
#[derive(Debug)]
pub struct CommentPlan {
    version: TextVersion,
    ops: Vec<CommentOp>,
}

#[derive(Debug)]
enum CommentOp {
    Insert(ClusterBound, String),
    Delete(ClusterRange),
}

/// What a unit holds now.
enum Commented {
    /// The deletions that unwrap its block comment.
    Block(Vec<ClusterRange>),
    /// Every line that is not blank starts with a line token.
    Line,
    No,
}

/// Plan the toggle for `view`'s selections. `tokens_at` gives the tokens of
/// the language at a unit's trimmed text (its first line for a unit with
/// only blank lines).
pub fn plan_comment_toggle<'t, E>(
    view: EditView<'_>,
    multi_line: MultiLineComments,
    tab_width: u8,
    mut tokens_at: impl FnMut(ClusterRange) -> Result<CommentTokens<'t>, E>,
) -> Result<CommentPlan, CommentPlanError<E>> {
    let text = view.text();
    let primary_line = view.primary().lines().start;
    let mut units = Vec::new();
    for lines in line_groups(&view).into_iter().map(|group| group.lines) {
        let span = trimmed_span(text, lines);
        let tokens = tokens_at(span.unwrap_or_else(|| text.lines().range(lines.start)))
            .map_err(CommentPlanError::Tokens)?;
        units.push(Unit {
            lines,
            span,
            tokens,
            commented: commented(text, lines, span, tokens),
        });
    }

    let primary = units
        .iter()
        .find(|unit| unit.lines.contains(primary_line))
        .expect("the primary selection's lines are in a unit");
    let has_text = |unit: &&Unit<'_>| unit.span.is_some();
    let decider = Some(primary)
        .filter(has_text)
        .or_else(|| units.iter().find(has_text));
    let uncomment = decider.is_some_and(|unit| !matches!(unit.commented, Commented::No));

    let mut ops = Vec::new();
    for unit in &units {
        if uncomment {
            unit.uncomment(text, &mut ops);
        } else {
            unit.comment(text, multi_line, tab_width, &mut ops)
                .map_err(CommentPlanError::BlockEndInside)?;
        }
    }
    Ok(CommentPlan {
        version: text.version(),
        ops,
    })
}

/// Apply `plan` to `state`. A linewise selection keeps its lines; any other
/// keeps its own clusters, so a token at its edge falls outside it.
///
/// # Panics
/// Panics if `plan` was computed for another text.
pub fn apply_comment_plan(state: EditState, plan: CommentPlan) -> Edited {
    assert!(
        state.text().version() == plan.version,
        "apply_comment_plan: the plan was computed for another text"
    );
    if plan.ops.is_empty() {
        return Edited::unchanged(state);
    }
    let view = state.view();
    let primary = view.primary().index();
    edit(&state, |b| {
        for op in &plan.ops {
            match op {
                CommentOp::Insert(at, token) => {
                    b.insert(*at, token);
                }
                CommentOp::Delete(range) => {
                    b.delete(*range);
                }
            }
        }
        let landings = view
            .iter()
            .map(|sel| {
                if sel.is_linewise() {
                    let lines = sel.lines();
                    Landing::at_lines(sel, lines.start, lines.end)
                } else {
                    Landing::kept(sel.selection())
                }
            })
            .collect();
        Landings::new(landings, primary)
    })
}

struct Unit<'t> {
    lines: InclusiveRange<ContentLine>,
    /// From the first cluster that is not blank to the last; `None` when
    /// every line is blank.
    span: Option<ClusterRange>,
    tokens: CommentTokens<'t>,
    commented: Commented,
}

impl Unit<'_> {
    fn uncomment(&self, text: &BufferText, ops: &mut Vec<CommentOp>) {
        match &self.commented {
            Commented::Block(deletions) => {
                ops.extend(deletions.iter().copied().map(CommentOp::Delete));
            }
            Commented::Line | Commented::No => {
                ops.extend(
                    self.lines
                        .iter()
                        .filter_map(|line| line_token_deletion(text, line, self.tokens))
                        .map(CommentOp::Delete),
                );
            }
        }
    }

    /// A unit whose text holds the end token of the block comment it would
    /// take gets line comments instead; `Err` carries that end token when
    /// its language has none.
    fn comment(
        &self,
        text: &BufferText,
        multi_line: MultiLineComments,
        tab_width: u8,
        ops: &mut Vec<CommentOp>,
    ) -> Result<(), String> {
        let Some(span) = self.span else {
            return Ok(());
        };
        let single = self.lines.start == self.lines.end;
        let prefer_block = !single && multi_line == MultiLineComments::Block;
        let fits = |pair: &BlockCommentPair| {
            !occurs_between(text, span.start().into(), span.end(), pair.end())
        };
        match self.tokens {
            CommentTokens::Block(block) => {
                let pair = block.primary();
                if !fits(pair) {
                    return Err(pair.end().to_owned());
                }
                block_comment(span, pair, ops);
            }
            CommentTokens::Both(_, block) if prefer_block && fits(block.primary()) => {
                block_comment(span, block.primary(), ops);
            }
            CommentTokens::Line(line) | CommentTokens::Both(line, _) => {
                let token = format!("{} ", line.primary());
                let content: Vec<ContentLine> = self
                    .lines
                    .iter()
                    .filter(|&l| !text.lines().is_blank(l))
                    .collect();
                // The least indent can fall inside another line's tab, so it
                // is lowered to a column every line has a cluster boundary at.
                let reach = |column| {
                    content
                        .iter()
                        .map(|&l| {
                            let at = text.columns().pos_at_display_col(l, column, tab_width);
                            text.columns().display_col(l, at.offset(), tab_width)
                        })
                        .min()
                        .expect("a unit with a span has a line that is not blank")
                };
                let mut column = content
                    .iter()
                    .map(|&l| text.columns().indent(l, tab_width).1)
                    .min()
                    .expect("a unit with a span has a line that is not blank");
                loop {
                    let lowered = reach(column);
                    if lowered == column {
                        break;
                    }
                    column = lowered;
                }
                ops.extend(content.into_iter().map(|l| {
                    let at = text.columns().pos_at_display_col(l, column, tab_width);
                    CommentOp::Insert(at.into(), token.clone())
                }));
            }
        }
        Ok(())
    }
}

fn block_comment(span: ClusterRange, pair: &BlockCommentPair, ops: &mut Vec<CommentOp>) {
    ops.push(CommentOp::Insert(
        span.start().into(),
        format!("{} ", pair.start()),
    ));
    ops.push(CommentOp::Insert(span.end(), format!(" {}", pair.end())));
}

fn trimmed_span(text: &BufferText, lines: InclusiveRange<ContentLine>) -> Option<ClusterRange> {
    let from = text.lines().start(lines.start).into();
    let to = text.lines().newline(lines.end).into();
    let start = next_nonblank(text, from, to)?;
    let last = prev_nonblank(text, to, from)?;
    ClusterRange::through(text.full_slice(), start, last)
}

fn commented(
    text: &BufferText,
    lines: InclusiveRange<ContentLine>,
    span: Option<ClusterRange>,
    tokens: CommentTokens<'_>,
) -> Commented {
    let Some(span) = span else {
        return Commented::No;
    };
    if let Some(deletions) = tokens
        .block()
        .and_then(|block| block_deletions(text, span, block.iter()))
    {
        return Commented::Block(deletions);
    }
    let line_commented = lines
        .iter()
        .filter(|&l| !text.lines().is_blank(l))
        .all(|l| line_token_deletion(text, l, tokens).is_some());
    if line_commented {
        Commented::Line
    } else {
        Commented::No
    }
}

/// The deletions that unwrap `span` when it starts with a pair's start token
/// and ends with its end token, with no copy of that end token between
/// them. Of the pairs that match, the longest start wins, then the longest
/// end. Each deletion takes one U+0020 inside its token along.
fn block_deletions<'p>(
    text: &BufferText,
    span: ClusterRange,
    pairs: impl Iterator<Item = &'p BlockCommentPair>,
) -> Option<Vec<ClusterRange>> {
    let (open_end, close_start) = pairs
        .filter_map(|pair| {
            let open_end = match_forward(text, span.start(), pair.start())?;
            let close_start = match_backward(text, span.end(), pair.end())?;
            let inner_ok = open_end.offset() <= close_start.offset()
                && !occurs_between(text, open_end, close_start.into(), pair.end());
            inner_ok.then_some((open_end, close_start))
        })
        .max_by_key(|(open_end, close_start)| {
            (open_end.offset(), std::cmp::Reverse(close_start.offset()))
        })?;

    let slice = text.full_slice();
    let open_end = single_space_after(text, open_end, close_start.into()).unwrap_or(open_end);
    let close_start = single_space_before(text, close_start, open_end).unwrap_or(close_start);
    Some(
        [
            ClusterRange::between(slice, span.start(), open_end),
            ClusterRange::between(slice, close_start, span.end()),
        ]
        .into_iter()
        .flatten()
        .collect(),
    )
}

/// The deletion that uncomments `line`: from its indent's end through the
/// longest line token there, and one U+0020 after it.
fn line_token_deletion(
    text: &BufferText,
    line: ContentLine,
    tokens: CommentTokens<'_>,
) -> Option<ClusterRange> {
    let token = line_comment_token(text, text.lines().indent_end(line), tokens)?;
    let line_end = text.lines().newline(line).into();
    let end = single_space_after(text, token.end(), line_end).unwrap_or(token.end());
    ClusterRange::between(text.full_slice(), token.start(), end)
}

/// The line indent ends a planner reads a comment marker at, for one text,
/// sorted and without repeats. A planner reads its markers only from the
/// [`SiteComments`] these resolve to, so a caller that checks these sites
/// before resolving them has checked every marker it reads.
#[derive(Debug)]
pub struct CommentSites {
    version: TextVersion,
    sites: Vec<ClusterStart>,
}

impl CommentSites {
    pub(in crate::edit) fn new(text: &BufferText, mut sites: Vec<ClusterStart>) -> Self {
        sites.sort_unstable_by_key(|site| site.offset());
        sites.dedup();
        Self {
            version: text.version(),
            sites,
        }
    }

    /// Whether the tokens of any of `languages` make the line of a site a
    /// comment line, by the rules of [`Self::resolve`].
    ///
    /// # Panics
    /// Panics if the sites were computed for another text.
    pub fn any_comment_line(&self, text: &BufferText, languages: &[CommentTokens<'_>]) -> bool {
        self.check_text(text);
        let mut openers = OpenerWalk::default();
        self.sites.iter().any(|&site| {
            languages
                .iter()
                .any(|&tokens| line_comment_token(text, site, tokens).is_some())
                || leader_at(text, site).is_some_and(|_| {
                    openers.opener(text, site).is_some_and(|opener| {
                        languages
                            .iter()
                            .any(|&tokens| opens_block(text, opener, tokens))
                    })
                })
        })
    }

    /// The comment marker at each site, under the tokens `tokens_at` gives
    /// there, and those tokens' line comment tokens. A line comment marker
    /// is the longest line token, through every repeat of its last character
    /// after it, so `;;` is one marker for a `;` token and `///` one for a
    /// `//` token. Without one, a block comment leader is a `*` and its
    /// repeats followed by a blank or the line's end, on a line that lines
    /// starting the same way lead up from a line opening a block comment:
    /// one whose start ends in `*` (`/*`, `(*`), at that line's indent end,
    /// and whose end does not close it on that line.
    ///
    /// # Panics
    /// Panics if the sites were computed for another text.
    pub fn resolve<'t>(
        self,
        text: &BufferText,
        mut tokens_at: impl FnMut(ClusterStart) -> Option<CommentTokens<'t>>,
    ) -> SiteComments {
        self.check_text(text);
        let mut openers = OpenerWalk::default();
        let mut line_tokens: Vec<LineCommentTokens> = Vec::new();
        let mut resolved = Vec::with_capacity(self.sites.len());
        for at in self.sites {
            let tokens = tokens_at(at);
            let marker = tokens.and_then(|tokens| {
                line_comment_token(text, at, tokens)
                    .map(|token| CommentMarker::Line(with_repeats(text, token)))
                    .or_else(|| {
                        let leader = leader_at(text, at)?;
                        let opener = openers.opener(text, at)?;
                        opens_block(text, opener, tokens).then_some(CommentMarker::Leader(leader))
                    })
            });
            let line = tokens.and_then(CommentTokens::line).map(|line| {
                line_tokens
                    .iter()
                    .position(|known| known == line)
                    .unwrap_or_else(|| {
                        line_tokens.push(line.clone());
                        line_tokens.len() - 1
                    })
            });
            resolved.push(Site { at, marker, line });
        }
        SiteComments {
            version: self.version,
            sites: resolved,
            line_tokens,
        }
    }

    #[cfg(test)]
    pub(in crate::edit) fn positions(&self) -> &[ClusterStart] {
        &self.sites
    }

    fn check_text(&self, text: &BufferText) {
        assert!(
            text.version() == self.version,
            "CommentSites: the sites were computed for another text"
        );
    }
}

/// What starts a comment line after its indent.
#[derive(Clone, Copy, Debug)]
pub(in crate::edit) enum CommentMarker {
    /// A line comment token.
    Line(ClusterRange),
    /// The `*` that starts a line inside a block comment.
    Leader(ClusterRange),
}

impl CommentMarker {
    pub(in crate::edit) fn range(self) -> ClusterRange {
        match self {
            Self::Line(range) | Self::Leader(range) => range,
        }
    }

    /// Whether `other` spells the same marker in `text`.
    pub(in crate::edit) fn same_text(self, other: Self, text: &BufferText) -> bool {
        text.slice(self.range().chars()) == text.slice(other.range().chars())
    }

    /// Where the text of the line this marker starts begins: past the marker
    /// and the blanks after it, or `line_break` when nothing else is there.
    pub(in crate::edit) fn text_start(
        self,
        text: &BufferText,
        line_break: ClusterStart,
    ) -> ClusterStart {
        next_nonblank(text, self.range().end(), line_break.into()).unwrap_or(line_break)
    }
}

/// The comment marker at each of a planner's [`CommentSites`], and the line
/// comment tokens of the language there.
pub struct SiteComments {
    version: TextVersion,
    sites: Vec<Site>,
    /// Each set of line comment tokens a site has, once.
    line_tokens: Vec<LineCommentTokens>,
}

struct Site {
    at: ClusterStart,
    marker: Option<CommentMarker>,
    /// The index of its line comment tokens in `SiteComments::line_tokens`.
    line: Option<usize>,
}

impl SiteComments {
    /// # Panics
    /// Panics if the sites were computed for a text other than `version`.
    pub(in crate::edit) fn check_version(&self, version: TextVersion, planner: &str) {
        assert!(
            version == self.version,
            "{planner}: the comment sites were computed for another text"
        );
    }

    /// The comment marker at `site`.
    ///
    /// # Panics
    /// Panics if `site` is not one of the sites these were resolved from.
    pub(in crate::edit) fn marker_at(&self, site: ClusterStart) -> Option<CommentMarker> {
        self.site(site).marker
    }

    /// The line comment tokens of the language at `site`.
    ///
    /// # Panics
    /// Panics if `site` is not one of the sites these were resolved from.
    pub(in crate::edit) fn line_tokens_at(&self, site: ClusterStart) -> Option<&LineCommentTokens> {
        self.site(site).line.map(|index| &self.line_tokens[index])
    }

    fn site(&self, site: ClusterStart) -> &Site {
        let index = self
            .sites
            .binary_search_by_key(&site.offset(), |resolved| resolved.at.offset())
            .unwrap_or_else(|_| {
                panic!("no comment site was resolved at {}", site.offset().index())
            });
        &self.sites[index]
    }

    /// The comment marker that starts `line`.
    ///
    /// # Panics
    /// Panics if `line`'s indent end is not one of the sites these were
    /// resolved from.
    pub(in crate::edit) fn line_marker(
        &self,
        text: &BufferText,
        line: ContentLine,
    ) -> Option<CommentMarker> {
        self.marker_at(text.lines().indent_end(line))
    }
}

/// Finds the line a run of lines starting with a block comment leader leads
/// up from. Sites come in text order, so a site on the line after the last
/// one asked about takes that one's answer instead of walking the run again.
#[derive(Default)]
struct OpenerWalk {
    last: Option<(ContentLine, Option<ContentLine>)>,
}

impl OpenerWalk {
    /// The nearest line above `site`'s that does not start with a leader,
    /// `None` when every line above does. `site` starts a leader.
    fn opener(&mut self, text: &BufferText, site: ClusterStart) -> Option<ContentLine> {
        let line = text.lines().of(site);
        let opener = match self.last {
            Some((last, opener)) if last.advance(1) == line => opener,
            _ => ExclusiveRange::new(ContentLine::default(), line)
                .iter()
                .rev()
                .find(|&above| leader_at(text, text.lines().indent_end(above)).is_none()),
        };
        self.last = Some((line, opener));
        opener
    }
}

/// Whether `line` opens a block comment of `tokens` that leader lines can
/// continue: the start of a pair ending in `*` at its indent end, with no
/// end of that pair after it on the line.
fn opens_block(text: &BufferText, line: ContentLine, tokens: CommentTokens<'_>) -> bool {
    let start = text.lines().indent_end(line);
    let line_end = text.lines().newline(line).into();
    tokens.block().is_some_and(|block| {
        block
            .iter()
            .filter(|pair| pair.start().ends_with('*'))
            .any(|pair| {
                match_forward(text, start, pair.start())
                    .is_some_and(|open_end| !occurs_between(text, open_end, line_end, pair.end()))
            })
    })
}

/// The block comment leader a line would start with at `site`, its indent
/// end: a `*` and its repeats, followed by a blank or the line's end.
fn leader_at(text: &BufferText, site: ClusterStart) -> Option<ClusterRange> {
    let star = ClusterRange::between(text.full_slice(), site, match_forward(text, site, "*")?)?;
    let leader = with_repeats(text, star);
    let after = text.clusters().graphemes_at(leader.end()).next()?;
    blank_class(after.first()).is_some().then_some(leader)
}

/// `token` through the clusters after it that repeat its last one.
fn with_repeats(text: &BufferText, token: ClusterRange) -> ClusterRange {
    let Some(last) = text
        .clusters()
        .graphemes_at(token.last().into())
        .next()
        .and_then(|cluster| cluster.as_char())
    else {
        return token;
    };
    text.clusters()
        .graphemes_at(token.end())
        .take_while(|cluster| cluster.as_char() == Some(last))
        .last()
        .map_or(token, |repeat| token.hull(repeat.range()))
}

/// The longest line token of `tokens` at `start`, a line's indent end: a
/// line that has one is a comment line. It is not one when a block opener
/// at least as long starts there (Lua's `--[[` after `--`), or when it is a
/// shebang, `#!` at the start of the text.
pub(in crate::edit) fn line_comment_token(
    text: &BufferText,
    start: ClusterStart,
    tokens: CommentTokens<'_>,
) -> Option<ClusterRange> {
    if start.offset() == CharOffset::default() && match_forward(text, start, "#!").is_some() {
        return None;
    }
    let token_end = tokens
        .line()?
        .iter()
        .filter_map(|token| match_forward(text, start, token))
        .max_by_key(|end| end.offset())?;
    let opens_block = tokens.block().is_some_and(|block| {
        block
            .iter()
            .filter_map(|pair| match_forward(text, start, pair.start()))
            .any(|end| end.offset() >= token_end.offset())
    });
    if opens_block {
        return None;
    }
    ClusterRange::between(text.full_slice(), start, token_end)
}

/// Whether a line whose text after its indent is `lead` then `word` may
/// start with another line comment marker than a line holding `lead` alone:
/// one of `tokens` longer than `lead` starts it, or `word` starts with
/// `lead`'s last cluster, which a marker takes in as a repeat. A `lead`
/// ending in a blank keeps its marker. A yes may be wrong; a no is not.
pub(in crate::edit) fn may_read_another_marker(
    lead: &str,
    word: &str,
    tokens: &LineCommentTokens,
) -> bool {
    let Some(last) = lead.graphemes(true).next_back() else {
        return tokens.iter().any(|token| word.starts_with(token));
    };
    if last.starts_with(is_space_char) {
        return false;
    }
    word.starts_with(last)
        || tokens.iter().any(|token| {
            token.len() > lead.len()
                && token.starts_with(lead)
                && word.starts_with(&token[lead.len()..])
        })
}

/// The end of the cluster at `at` when it is one U+0020 ending by `limit`.
fn single_space_after(
    text: &BufferText,
    at: ClusterBound,
    limit: ClusterBound,
) -> Option<ClusterBound> {
    let cluster = text.clusters().graphemes_at(at).next()?;
    (cluster.as_char() == Some(' ') && cluster.end().offset() <= limit.offset())
        .then(|| cluster.end())
}

/// The start of the cluster before `at` when it is one U+0020 starting at or
/// after `limit`.
fn single_space_before(
    text: &BufferText,
    at: ClusterStart,
    limit: ClusterBound,
) -> Option<ClusterStart> {
    let cluster = text.clusters().before(at.into()).next()?;
    (cluster.as_char() == Some(' ') && cluster.start().offset() >= limit.offset())
        .then(|| cluster.start())
}

/// Whether `token` starts at a cluster in `[from, to)` and ends by `to`.
fn occurs_between(text: &BufferText, from: ClusterBound, to: ClusterBound, token: &str) -> bool {
    text.clusters()
        .graphemes_at(from)
        .take_while(|cluster| cluster.start().offset() < to.offset())
        .filter(|cluster| token.starts_with(cluster.first()))
        .any(|cluster| {
            match_forward(text, cluster.start(), token)
                .is_some_and(|end| end.offset() <= to.offset())
        })
}

/// The bound after `token` when the text at `at` spells it and it ends on a
/// cluster boundary.
fn match_forward(
    text: &BufferText,
    at: impl Into<ClusterBound>,
    token: &str,
) -> Option<ClusterBound> {
    let at = at.into();
    let mut chars = text.chars_at(at.offset());
    if !token
        .chars()
        .all(|t| chars.next().is_some_and(|(_, c)| c == t))
    {
        return None;
    }
    let len = token.chars().count();
    text.clusters()
        .graphemes_at(at)
        .map(|cluster| cluster.end())
        .find(|end| end.offset().chars_since(at.offset()) >= len)
        .filter(|end| end.offset().chars_since(at.offset()) == len)
}

/// The cluster start where `token` begins when the text ending at `end`
/// spells it and it starts on a cluster boundary.
fn match_backward(text: &BufferText, end: ClusterBound, token: &str) -> Option<ClusterStart> {
    let mut chars = text.chars_at(end.offset());
    if !token
        .chars()
        .rev()
        .all(|t| chars.prev().is_some_and(|(_, c)| c == t))
    {
        return None;
    }
    let len = token.chars().count();
    text.clusters()
        .before(end)
        .map(|cluster| cluster.start())
        .find(|start| end.offset().chars_since(start.offset()) >= len)
        .filter(|start| end.offset().chars_since(start.offset()) == len)
}
