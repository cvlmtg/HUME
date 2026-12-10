//! The completion group of `(hume editor)`: registering a source, answering
//! an invocation, reading the ranked view, accepting and dismissing, and the
//! trigger characters of a source or a hook.

use std::sync::Arc;

use hume_core::{AnswerEnd, FirstTab, LspFeature, MatchKind, TriggerListener};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::ServerRef;
use crate::host::{CompletionSourceTarget, EmittedWord};
use crate::procedures::completion::{self, CompletionSourceSpec, MATCH_KINDS};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise};
use crate::scheme_host::{ScriptCtx, convert, decode};
use crate::types::TriggerScope;

const REGISTER_COMPLETION_SOURCE: Keyed<2, 6> = Keyed {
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
    function: config!(register_completion_source),
};

const COMPLETION_EMIT: Keyed<2, 4> = Keyed {
    named: &[
        keyword("incomplete"),
        keyword("more"),
        keyword("span"),
        keyword("prefix"),
    ],
    function: cmd!(completion_emit),
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("register-completion-source!", &REGISTER_COMPLETION_SOURCE),
    HostNative::with_parameters("completion-emit!", &COMPLETION_EMIT),
    HostNative::new("completion-top", Arity::Exactly(1), cmd!(completion_top)),
    HostNative::new(
        "completion-accept!",
        Arity::Exactly(1),
        cmd!(completion_accept),
    ),
    HostNative::new(
        "completion-dismiss!",
        Arity::Exactly(0),
        cmd!(completion_dismiss),
    ),
    HostNative::new(
        "set-completion-triggers!",
        Arity::Exactly(3),
        set_completion_triggers,
    ),
    HostNative::new(
        "set-attachment-completion-triggers!",
        Arity::Exactly(5),
        cmd!(set_attachment_completion_triggers),
    ),
    HostNative::new("set-hook-triggers!", Arity::Exactly(3), set_hook_triggers),
    HostNative::new(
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
    Arguments {
        required: [name, proc],
        named: [target, match_kind, priority, resolve, token_chars, cancel],
        ..
    }: Arguments<2, 0, 6>,
) -> Result<Value, Error> {
    let name = decode::source_name(heap, name, "name")?;
    let proc = decode::callback(heap, proc, "proc", 3, ctx)?;
    let target = decode::symbol_of(
        heap,
        or_false(target),
        "#:target",
        &CompletionSourceTarget::NAMED,
    )?;
    let match_kind = match_kind.map_or(Ok(MatchKind::Fuzzy), |kind| {
        decode::symbol_of(heap, kind, "#:match", &MATCH_KINDS)
    })?;
    let priority = priority.map_or(Ok(0), |priority| decode::integer(priority, "#:priority"))?;
    let resolve = decode::boolean(or_false(resolve), "#:resolve")?;
    let token_chars = token_chars.map_or(Ok(String::new()), |chars| {
        decode::string(heap, chars, "#:token-chars").map(std::borrow::Cow::into_owned)
    })?;
    let cancel = decode::optional(or_false(cancel), |cancel| {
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
    Arguments {
        required: [id, items],
        named: [incomplete, more, span, prefix],
        ..
    }: Arguments<2, 0, 4>,
) -> Result<Value, Error> {
    let id = decode::token_or_none(id, "id")?;
    let incomplete = decode::boolean(or_false(incomplete), "#:incomplete")?;
    let end = if decode::boolean(or_false(more), "#:more")? {
        AnswerEnd::More
    } else {
        AnswerEnd::Final
    };
    let span = decode::optional(or_false(span), |span| {
        decode::char_range(heap, span, "#:span")
    })?
    .map(|(start, end)| start..end);
    let prefix = prefix.map_or(Ok(FirstTab::Common), |prefix| {
        decode::first_tab(heap, prefix, "#:prefix")
    })?;
    let parts = decode::list(heap, items, "items")?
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
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let server = decode::opaque::<ServerRef>(heap, arguments[2], "server")?;
    let feature = decode::symbol_of(heap, arguments[3], "feature", &LspFeature::NAMED)?;
    let chars = decode::chars(heap, arguments[4], "chars")?;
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
