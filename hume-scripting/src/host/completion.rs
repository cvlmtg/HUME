//! Completion: a source's answer in, the ranked view out, accept/dismiss.
//! Registering a source is not a host method: it crosses as
//! `Effect::RegisterCompletionSource` (see `crate::Effect`), so a failed
//! plugin activation's registration is never applied.

use crate::Callback;
use hume_core::{AnswerEnd, FirstTab, HostToken, MatchKind};

hume_core::named_enum! {
    /// `register-completion-source!`'s `#:target`: `'buffer` serves Insert
    /// mode (token: the identifier run before the cursor), `'minibuf` the
    /// `:` line (token: the whitespace-delimited argument the cursor is in).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CompletionSourceTarget {
        Buffer => "buffer",
        Minibuf => "minibuf",
    }
}

/// A `(register-completion-source! …)` call, queued as an `Effect` for the
/// editor to apply once the eval that made it succeeds.
#[derive(Debug)]
pub struct PendingCompletionSource {
    pub name: String,
    pub proc: Callback,
    pub target: PendingTarget,
    pub match_kind: MatchKind,
    /// `#:cancel`: called as `(cancel id)` when request `id` ends before
    /// its final answer landed, so the source can stop work nothing will
    /// read. Either target.
    pub cancel: Option<Callback>,
}

/// A [`PendingCompletionSource`]'s target, with the options only a
/// `'buffer` source takes.
#[derive(Debug)]
pub enum PendingTarget {
    Buffer {
        /// `#:priority`: ranks this source's items against other sources'.
        priority: i64,
        /// `#:resolve`: the source's own claim that its items are wire
        /// `CompletionItem`s from the buffer's attached LSP server, so
        /// `completionItem/resolve` may be sent for a selected or accepted
        /// one.
        resolve: bool,
        /// `#:token-chars`: characters that belong to this source's token on
        /// top of the buffer's word characters.
        token_chars: String,
        /// The buffers the code that registered the source acts on: the
        /// source is never called for another.
        visibility: crate::BufferVisibility,
    },
    Minibuf,
}

/// What a `'minibuf` source's answer says about the word it completes.
/// The default says nothing.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EmittedWord {
    /// `#:span`: the char range of the line the answer completes, in place
    /// of the argument the cursor is in. Only a source registered with
    /// `#:match 'delegated` may name one, and it must hold the cursor
    /// within the line.
    pub span: Option<std::ops::Range<usize>>,
    /// `#:prefix`: what the first Tab puts over the span while no row is
    /// picked. Only a source registered with `#:match 'delegated` may say
    /// anything but [`FirstTab::Common`].
    pub prefix: FirstTab,
}

/// The ranked items of the open completion session.
pub trait CompletionReads {
    /// `(completion-top n)`: up to `n` ranked items as hashmaps, `[]` with
    /// no open session.
    fn completion_top(&self, n: usize) -> Vec<serde_json::Value>;
}

/// The answers emitted into the completion session, and its acceptance or
/// dismissal.
pub trait CompletionWrites {
    /// `(completion-emit! id items #:incomplete f #:more m)`: a source's answer to
    /// invocation `id`. `parts` is `items`, each element decoded as JSON, so
    /// a response handle crosses as-is and a hashmap or string becomes a
    /// fresh handle. Each part is
    /// one item (a label string, or an object with a `label`) or a whole
    /// `textDocument/completion` response (a `CompletionItem[]` array or a
    /// `CompletionList`), whose items join the others: several servers'
    /// answers to one request become one answer. An empty `parts` means
    /// "nothing from this source". The answer is incomplete when
    /// `incomplete` (the caller's `#:incomplete`) is set or any
    /// `CompletionList` part says so.
    ///
    /// Returns whether the answer applied: `false` when no source in the
    /// open session still owes an answer to `id` (superseded by a later
    /// keystroke, already answered with an `end` of [`AnswerEnd::Final`],
    /// the session was replaced or dismissed, or `id` is
    /// [`HostToken::NONE`], a script's `#f`): expected-normal for a
    /// late async source, never an error. `Err` for a
    /// part that is neither an item nor a response, a caller error, not
    /// dropped.
    ///
    /// `word` is for a `'minibuf` source only, `Err` from a `'buffer` one.
    fn completion_emit(
        &mut self,
        id: HostToken,
        parts: Vec<crate::json::JsonHandle>,
        incomplete: bool,
        end: AnswerEnd,
        word: EmittedWord,
    ) -> Result<bool, String>;

    /// `(completion-accept! idx)`: applies `idx`'s item (an index into the
    /// ranked/filtered list, not the raw response order) and ends the
    /// session, success or failure.
    fn completion_accept(&mut self, idx: usize) -> Result<(), String>;

    /// `(completion-dismiss!)`: clears any open session, wherever it sits
    /// on the stack; no-op if none is open. A session can be buried (a
    /// picker opened mid-session, unrelated to Insert) without that being
    /// an error, the same "closes regardless of what's on top" contract every
    /// other `close-*!` builtin has.
    fn completion_dismiss(&mut self) -> Result<(), String>;
}

/// Completion session orchestration, accessed through
/// [`EditorHost::completions`](super::EditorHost::completions).
pub trait CompletionHost: CompletionReads + CompletionWrites {}

impl<T: CompletionReads + CompletionWrites + ?Sized> CompletionHost for T {}
