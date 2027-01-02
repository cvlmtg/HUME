//! The completion procedures: registering a source,
//! answering an invocation, reading the ranked view, accepting and
//! dismissing, and a source's or a hook's trigger characters.

use std::sync::Arc;

use hume_core::{AnswerEnd, FirstTab, HostToken, MatchKind, NamedPrefix, TriggerListener};

use crate::host::{CompletionSourceTarget, EmittedWord, PendingCompletionSource, PendingTarget};
use crate::json::JsonHandle;
use crate::run_state::RunState;
use crate::types::TriggerScope;
use crate::{Callback, Effect, ScriptValue};

/// The names a script gives `#:match` and the matching each one means. A
/// `'string` source is case-sensitive: no script needs the other kind yet,
/// and the editor's own minibuffer sources choose theirs in Rust.
pub(crate) const MATCH_KINDS: [(&str, MatchKind); 3] = [
    ("fuzzy", MatchKind::Fuzzy),
    (
        "string",
        MatchKind::String {
            case_sensitive: true,
        },
    ),
    ("delegated", MatchKind::Delegated),
];

/// A completion source a script registers, as it wrote it.
pub(crate) struct CompletionSourceSpec {
    pub(crate) name: String,
    /// Called to answer an invocation of the source.
    pub(crate) proc: Callback,
    pub(crate) target: CompletionSourceTarget,
    pub(crate) match_kind: MatchKind,
    pub(crate) priority: i64,
    pub(crate) resolve: bool,
    pub(crate) token_chars: String,
    /// Called when a request of the source ends before its final answer.
    pub(crate) cancel: Option<Callback>,
}

/// Queues `chars` as the trigger characters of `source` for `scope`. A
/// listener of `listener`'s kind decides what typing one does: fire the
/// `on-trigger-char` hook, or invoke the completion source. Applied with
/// the session's other effects; whether `source` names a registered source
/// can only be checked then.
pub(crate) fn set_triggers(
    run: &mut RunState<'_>,
    listener: fn(Arc<str>) -> TriggerListener,
    source: String,
    scope: TriggerScope,
    chars: Vec<char>,
) -> Result<(), String> {
    run.push_effect(Effect::SetTriggers {
        listener: listener(source.into()),
        scope,
        chars,
    })
}

/// Queues the registration of completion source `spec`, applied with the
/// session's other effects.
///
/// `resolve`, `token_chars` and a nonzero `priority` are refused on a
/// `'minibuf` source rather than ignored. Only a `'buffer` source's items
/// can be a wire `CompletionItem` from a buffer's attached server, which is
/// all `resolve` reads. A `'minibuf` source's token is its own argument
/// span, and its session runs one source, so there is none to rank against.
pub(crate) fn register_completion_source(
    run: &mut RunState<'_>,
    spec: CompletionSourceSpec,
) -> Result<(), String> {
    let CompletionSourceSpec {
        name,
        proc,
        target,
        match_kind,
        priority,
        resolve,
        token_chars,
        cancel,
    } = spec;
    if priority != 0 && target != CompletionSourceTarget::Buffer {
        return Err("#:priority: only a 'buffer source can set this".to_owned());
    }
    if resolve && target != CompletionSourceTarget::Buffer {
        return Err("#:resolve: only a 'buffer source can set this".to_owned());
    }
    if !token_chars.is_empty() && target != CompletionSourceTarget::Buffer {
        return Err("#:token-chars: only a 'buffer source can set this".to_owned());
    }
    hume_editing::word::WordChars::validate(&token_chars)
        .map_err(|e| format!("#:token-chars: {e}"))?;
    let target = match target {
        CompletionSourceTarget::Buffer => PendingTarget::Buffer {
            priority,
            resolve,
            token_chars,
            visibility: run
                .registries
                .lazy_registry
                .visibility_of(&proc.provenance().owner),
        },
        CompletionSourceTarget::Minibuf => PendingTarget::Minibuf,
    };
    run.push_effect(Effect::RegisterCompletionSource(PendingCompletionSource {
        name,
        proc,
        target,
        match_kind,
        cancel,
    }))
}

/// What a non-empty `#:prefix` string asks of the first Tab: `Err` when it
/// would blank the word.
pub(crate) fn named_prefix(text: String) -> Result<FirstTab, String> {
    NamedPrefix::new(text).map(FirstTab::Named).ok_or_else(|| {
        "#:prefix would blank the word; send #f to propose nothing, or leave #:prefix \
         out to let the editor propose one"
            .to_owned()
    })
}

/// A source's answer to invocation `id`: `parts` are items or whole
/// `textDocument/completion` responses. Returns whether the answer applied:
/// `false` for a superseded or already-closed invocation, or an `id` that
/// is [`HostToken::NONE`].
pub(crate) fn completion_emit(
    run: &mut RunState<'_>,
    id: HostToken,
    parts: Vec<JsonHandle>,
    incomplete: bool,
    end: AnswerEnd,
    word: EmittedWord,
) -> Result<bool, String> {
    run.host
        .live_write()?
        .completions()?
        .completion_emit(id, parts, incomplete, end, word)
}

/// Up to `n` ranked items of the open completion session, each a hashmap
/// `'label l 'kind k 'detail d 'source s` with `#f` for a kind or a detail
/// the item has none of.
pub(crate) fn completion_top(run: &mut RunState<'_>, n: usize) -> Result<ScriptValue, String> {
    let items = run.host.live()?.completions()?.completion_top(n);
    Ok(ScriptValue::List(
        items
            .into_iter()
            .map(|item| {
                ScriptValue::Hash(vec![
                    ("label", ScriptValue::String(item.label)),
                    (
                        "kind",
                        item.kind.map_or(ScriptValue::ABSENT, ScriptValue::Int),
                    ),
                    (
                        "detail",
                        item.detail.map_or(ScriptValue::ABSENT, ScriptValue::String),
                    ),
                    ("source", ScriptValue::String(item.source)),
                ])
            })
            .collect(),
    ))
}

/// Applies item `idx` of the ranked list (the order `completion_top`
/// gives, not the raw response order) and ends the session.
pub(crate) fn completion_accept(run: &mut RunState<'_>, idx: usize) -> Result<(), String> {
    run.host.live_write()?.completions()?.completion_accept(idx)
}
