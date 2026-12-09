//! The completion group of `(hume editor)`: registering a source, answering
//! an invocation, reading the ranked view, accepting and dismissing, and the
//! trigger characters of a source or a hook.

use std::sync::Arc;

use hume_core::{AnswerEnd, FirstTab, HostToken, LspFeature, MatchKind, TriggerListener};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::ServerRef;
use crate::host::{CompletionSourceTarget, EmittedWord};
use crate::procedures::completion::{self, CompletionSourceSpec, MATCH_KINDS};
use crate::scheme_host::libraries::{keyword, raise, supplied};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};
use crate::types::TriggerScope;

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "register-completion-source!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[
                NamedParameter {
                    name: "target",
                    required: true,
                },
                keyword("match"),
                keyword("priority"),
                keyword("resolve"),
                keyword("token-chars"),
                keyword("cancel"),
            ],
            rest: false,
        },
        config!(register_completion_source),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "completion-emit!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[
                keyword("incomplete"),
                keyword("more"),
                keyword("span"),
                keyword("prefix"),
            ],
            rest: false,
        },
        cmd!(completion_emit),
    ),
    Native::<ScriptEmbedding>::new("completion-top", Arity::Exactly(1), cmd!(completion_top)),
    Native::<ScriptEmbedding>::new(
        "completion-accept!",
        Arity::Exactly(1),
        cmd!(completion_accept),
    ),
    Native::<ScriptEmbedding>::new(
        "completion-dismiss!",
        Arity::Exactly(0),
        cmd!(completion_dismiss),
    ),
    Native::<ScriptEmbedding>::new(
        "set-completion-triggers!",
        Arity::Exactly(3),
        set_completion_triggers,
    ),
    Native::<ScriptEmbedding>::new(
        "set-attachment-completion-triggers!",
        Arity::Exactly(5),
        cmd!(set_attachment_completion_triggers),
    ),
    Native::<ScriptEmbedding>::new("set-hook-triggers!", Arity::Exactly(3), set_hook_triggers),
    Native::<ScriptEmbedding>::new(
        "set-attachment-hook-triggers!",
        Arity::Exactly(5),
        cmd!(set_attachment_hook_triggers),
    ),
];

/// `(register-completion-source! name proc #:target t #:match 'fuzzy
/// #:priority 0 #:resolve #f #:token-chars "" #:cancel #f)`: `proc` takes
/// three arguments and `#:cancel` one. See
/// [`completion::register_completion_source`].
fn register_completion_source(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::source_name(heap, arguments[0], "name")?;
    let proc = decode::callback(heap, arguments[1], "proc", 3, ctx)?;
    let target = decode::symbol_of(
        heap,
        arguments[2],
        "#:target",
        &CompletionSourceTarget::NAMED,
    )?;
    let match_kind = if supplied(arguments, 5) {
        decode::symbol_of(heap, arguments[4], "#:match", &MATCH_KINDS)?
    } else {
        MatchKind::Fuzzy
    };
    let priority = if supplied(arguments, 7) {
        decode::integer(arguments[6], "#:priority")?
    } else {
        0
    };
    let resolve = decode::boolean(arguments[8], "#:resolve")?;
    let token_chars = if supplied(arguments, 11) {
        decode::string(heap, arguments[10], "#:token-chars")?.into_owned()
    } else {
        String::new()
    };
    let cancel = decode::optional(arguments[12], |cancel| {
        decode::callback(heap, cancel, "#:cancel", 1, ctx)
    })?;
    completion::register_completion_source(
        ctx,
        CompletionSourceSpec {
            name,
            proc,
            target,
            match_kind,
            priority,
            resolve,
            token_chars,
            cancel,
        },
    )
    .map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(completion-emit! id items #:incomplete #f #:more #f #:span #f #:prefix
/// #t)`: whether the answer applied. `id` is the invocation's, or `#f` for
/// none, and `items` a list of items, labels or whole server responses. See
/// [`completion::completion_emit`].
fn completion_emit(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let id = decode::optional(arguments[0], |id| decode::non_negative(id, "id"))?
        .map_or(HostToken::NONE, |id| HostToken::from_script(id as u64));
    let incomplete = decode::boolean(arguments[2], "#:incomplete")?;
    let end = if decode::boolean(arguments[4], "#:more")? {
        AnswerEnd::More
    } else {
        AnswerEnd::Final
    };
    let span = decode::optional(arguments[6], |span| {
        decode::char_range(heap, span, "#:span")
    })?
    .map(|(start, end)| start..end);
    let prefix = if supplied(arguments, 9) {
        decode::first_tab(heap, arguments[8], "#:prefix")?
    } else {
        FirstTab::Common
    };
    let parts = decode::list(heap, arguments[1], "items")?
        .into_iter()
        .map(|item| decode::json_handle(heap, item, "items"))
        .collect::<Result<Vec<_>, _>>()?;
    let applied = completion::completion_emit(
        ctx,
        id,
        parts,
        incomplete,
        end,
        EmittedWord { span, prefix },
    )
    .map_err(raise)?;
    Ok(Value::Bool(applied))
}

/// `(completion-top n)`: see [`completion::completion_top`].
fn completion_top(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let n = decode::non_negative(arguments[0], "n")?;
    let items = completion::completion_top(ctx, n).map_err(raise)?;
    let items: Vec<Value> = items
        .iter()
        .map(|item| convert::json_value(heap, item))
        .collect();
    Ok(heap.alloc_list(&items))
}

/// `(completion-accept! idx)`: see [`completion::completion_accept`].
fn completion_accept(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let idx = decode::non_negative(arguments[0], "idx")?;
    completion::completion_accept(ctx, idx).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(completion-dismiss!)`: see [`completion::completion_dismiss`].
fn completion_dismiss(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    completion::completion_dismiss(ctx).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The native behind the two trigger setters of a language: `(f language
/// source chars)`, queued for `listener`'s kind. See [`completion::set_triggers`].
fn language_triggers(
    ctx: &mut ScriptCtx<'_>,
    heap: &Heap,
    arguments: &[Value],
    listener: fn(Arc<str>) -> TriggerListener,
) -> Result<Value, Error> {
    let language = decode::string(heap, arguments[0], "language")?.into_owned();
    let source = decode::source_name(heap, arguments[1], "source")?;
    let chars = decode::chars(heap, arguments[2], "chars")?;
    completion::set_triggers(
        ctx,
        listener,
        source,
        TriggerScope::Language(language),
        chars,
    )
    .map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The native behind the two trigger setters of an attachment: `(f pane
/// source server feature chars)`, queued for `listener`'s kind. See
/// [`completion::set_triggers`].
fn attachment_triggers(
    ctx: &mut ScriptCtx<'_>,
    heap: &Heap,
    arguments: &[Value],
    listener: fn(Arc<str>) -> TriggerListener,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let server = decode::opaque::<ServerRef>(heap, arguments[2], "server")?;
    let feature = decode::symbol_of(heap, arguments[3], "feature", &LspFeature::NAMED)?;
    let chars = decode::chars(heap, arguments[4], "chars")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let scope = TriggerScope::Attachment {
        buffer,
        server: server.id,
        feature,
    };
    completion::set_triggers(ctx, listener, source, scope, chars).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-hook-triggers! language source chars)`: the characters whose typing
/// in `language` fires `on-trigger-char` for listeners named `source`.
fn set_hook_triggers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    language_triggers(ctx, heap, arguments, TriggerListener::Hook)
}

/// `(set-completion-triggers! language source chars)`: the characters whose
/// typing in `language` invokes the `'buffer` completion source `source`.
fn set_completion_triggers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    language_triggers(ctx, heap, arguments, TriggerListener::Completion)
}

/// `(set-attachment-hook-triggers! pane source server feature chars)`: the
/// hook triggers of one attachment of `pane`'s buffer.
fn set_attachment_hook_triggers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    attachment_triggers(ctx, heap, arguments, TriggerListener::Hook)
}

/// `(set-attachment-completion-triggers! pane source server feature chars)`:
/// the completion triggers of one attachment of `pane`'s buffer.
fn set_attachment_completion_triggers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    attachment_triggers(ctx, heap, arguments, TriggerListener::Completion)
}
