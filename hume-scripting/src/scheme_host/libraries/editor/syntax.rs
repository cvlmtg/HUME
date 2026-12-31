//! The syntax-and-languages group of `(hume editor)`: defining and
//! configuring languages, registering grammars, reading what a query captures
//! in a syntax tree, and naming the buffer a language script runs for.

use hume_core::{
    BlockCommentTokens, GrammarSource, LanguageField, LanguageFields, LineCommentTokens,
    OptionalQuery, QueryFiles,
};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::host::Captures;
use crate::ids::{ParsedText, ScriptBuffer};
use crate::procedures::shapes::{END_LINE, START_LINE};
use crate::procedures::syntax;
use crate::run_state::EvalSession;
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, Spec, or_false};
use crate::scheme_host::libraries::{keyword, raise, raise_fs, string_list, text_or_absent};
use crate::scheme_host::{ScriptCtx, convert, decode};

/// The keywords that name a grammar's optional query files, in the order of
/// [`OptionalQuery::ALL`].
const QUERIES: [NamedParameter; OptionalQuery::ALL.len()] = [
    keyword("injections"),
    keyword("textobjects"),
    keyword("indents"),
    keyword("context"),
    keyword("folds"),
    keyword("locals"),
];

/// The arguments `register-grammar!` and `%check-grammar!` take.
type GrammarArguments = Arguments<4, 0, { OptionalQuery::ALL.len() }>;

const REGISTER_GRAMMAR: Keyed<4, { OptionalQuery::ALL.len() }> = Keyed {
    named: &QUERIES,
    function: register_grammar,
};

const CHECK_GRAMMAR: Keyed<4, { OptionalQuery::ALL.len() }> = Keyed {
    named: &QUERIES,
    function: check_grammar,
};

const DEFINE_LANGUAGE: Spec<1, 3, 0> = Spec {
    named: &[],
    function: config!(define_language),
};

/// The keywords of `configure-language!`, in the order of
/// [`LanguageField::ALL`].
const CONFIGURE_LANGUAGE: Keyed<1, { LanguageField::ALL.len() }> = Keyed {
    named: &[
        keyword("roots"),
        keyword("language-id"),
        keyword("comment-tokens"),
        keyword("block-comment-tokens"),
    ],
    function: config!(configure_language),
};

const SYNTAX_CAPTURES: Keyed<3, 1> = Keyed {
    named: &[keyword("ranges")],
    function: syntax_captures,
};

pub(in crate::scheme_host) const PRIVATE: &[HostNative] = &[HostNative::new(
    "%languages-dir",
    Arity::Exactly(0),
    languages_dir,
)];

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("define-language!", &DEFINE_LANGUAGE),
    HostNative::with_parameters("configure-language!", &CONFIGURE_LANGUAGE),
    HostNative::with_parameters("register-grammar!", &REGISTER_GRAMMAR),
    HostNative::with_parameters("%check-grammar!", &CHECK_GRAMMAR),
    HostNative::new(
        "%grammar-optional-queries",
        Arity::Exactly(0),
        grammar_optional_queries,
    ),
    HostNative::new(
        "language-has-grammar?",
        Arity::Exactly(1),
        language_has_grammar,
    ),
    HostNative::with_parameters("syntax-captures", &SYNTAX_CAPTURES),
    HostNative::new(
        "parsed-text-captures",
        Arity::Exactly(3),
        parsed_text_captures,
    ),
    HostNative::new("fold-start?", Arity::Exactly(2), fold_start),
    HostNative::new("bundled-languages", Arity::Exactly(0), bundled_languages),
    HostNative::new(
        "language-script-buffer",
        Arity::Exactly(0),
        language_script_buffer,
    ),
];

/// `(define-language! name [extensions '()] [globs '()] [shebangs '()])`:
/// see [`syntax::define_language`].
fn define_language(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [name],
        optional: [extensions, globs, shebangs],
        ..
    }: Arguments<1, 3, 0>,
) -> Result<Value, Error> {
    let name = decode::string(heap, name, "name")?.into_owned();
    let list = |slot: Option<Value>, parameter: &str| {
        slot.map_or(Ok(Vec::new()), |list| {
            decode::strings(heap, list, parameter)
        })
    };
    let extensions = list(extensions, "extensions")?;
    let globs = list(globs, "globs")?;
    let shebangs = list(shebangs, "shebangs")?;
    syntax::define_language(ctx, name, extensions, globs, shebangs).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(configure-language! name #:roots #f #:language-id #f #:comment-tokens #f
/// #:block-comment-tokens #f)`: a keyword left out or `#f` leaves its field as
/// it is. See [`syntax::configure_language`].
fn configure_language(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [name],
        named: slots,
        ..
    }: Arguments<1, 0, { LanguageField::ALL.len() }>,
) -> Result<Value, Error> {
    let name = decode::string(heap, name, "name")?.into_owned();
    let mut fields = LanguageFields::default();
    for (field, slot) in LanguageField::ALL.into_iter().zip(slots) {
        let label = format!("#:{}", field.name());
        decode::optional(or_false(slot), |value| {
            set_language_field(heap, &mut fields, field, value, &label, |refusal| refusal)
        })?;
    }
    syntax::configure_language(ctx, name, fields).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// Sets `field` of `fields` to what `value` spells. `label` names the value
/// in an error, and `misshapen` makes the error of a value that has not the
/// field's shape from the refusal its decoding raised.
fn set_language_field(
    heap: &Heap,
    fields: &mut LanguageFields,
    field: LanguageField,
    value: Value,
    label: &str,
    misshapen: impl FnOnce(Error) -> Error,
) -> Result<(), Error> {
    match field {
        LanguageField::Roots => {
            fields.roots = Some(decode::strings(heap, value, label).map_err(misshapen)?);
        }
        LanguageField::LanguageId => {
            let id = decode::string(heap, value, label).map_err(misshapen)?;
            fields.lsp_language_id = Some(id.into_owned());
        }
        LanguageField::CommentTokens => {
            let tokens = decode::strings(heap, value, label).map_err(misshapen)?;
            let tokens = LineCommentTokens::new(tokens);
            fields.comment_tokens = Some(tokens.map_err(|e| raise(format!("{label}: {e}")))?);
        }
        LanguageField::BlockCommentTokens => {
            let tokens = decode::string_pairs(heap, value, label, "a (start . end) pair")
                .map_err(misshapen)?;
            let tokens = BlockCommentTokens::new(tokens);
            fields.block_comment_tokens = Some(tokens.map_err(|e| raise(format!("{label}: {e}")))?);
        }
    }
    Ok(())
}

/// What a bundled data file's entry of `field` must be, for the error of
/// one that is not.
fn bundled_shape(field: LanguageField) -> &'static str {
    match field {
        LanguageField::Roots => "roots must be strings",
        LanguageField::LanguageId => "language-id must be (language-id . \"id\")",
        LanguageField::CommentTokens => "comment-tokens must be strings",
        LanguageField::BlockCommentTokens => {
            "block-comment-tokens must be (start . end) string pairs"
        }
    }
}

/// What `%bundled-language-config` returned: `None` for `#f`, else the
/// fields of the pair of a data file's path and the datum read from it. The
/// datum is a list of entries, each a field's key symbol and its body, no
/// key twice. Anything else is an error that names the path.
pub(in crate::scheme_host) fn bundled_language_fields(
    heap: &Heap,
    config: Value,
) -> Result<Option<LanguageFields>, Error> {
    const KEYLESS: &str = "an entry must start with a key symbol";
    decode::optional(config, |config| {
        let Value::Pair(read) = config else {
            return Err(raise(
                "%bundled-language-config: expected #f or a (path . entries) pair".to_owned(),
            ));
        };
        let path = decode::string(heap, heap.car(read), "path")?;
        let fail = |reason: &str| raise(format!("{path}: {reason}"));
        let entries = heap
            .list(heap.cdr(read))
            .map_err(|_| fail("expected a list of entries"))?;
        let mut fields = LanguageFields::default();
        let mut seen: Vec<&str> = Vec::new();
        for entry in entries {
            let Value::Pair(entry) = entry else {
                return Err(fail(KEYLESS));
            };
            let Value::Symbol(key) = heap.car(entry) else {
                return Err(fail(KEYLESS));
            };
            let key = heap.symbol_name(key);
            if seen.contains(&key) {
                return Err(fail(&format!("{key} appears twice")));
            }
            seen.push(key);
            let Some(&field) = LanguageField::ALL.iter().find(|field| field.name() == key) else {
                return Err(fail(&format!("unknown key {key}")));
            };
            let label = format!("{path}: {key}");
            set_language_field(heap, &mut fields, field, heap.cdr(entry), &label, |_| {
                fail(bundled_shape(field))
            })?;
        }
        Ok(fields)
    })
}

/// The name and the grammar source the arguments of `register-grammar!`
/// give, each file made absolute against the editor's working directory.
fn grammar(
    ctx: &mut ScriptCtx<'_>,
    heap: &Heap,
    Arguments {
        required: [name, path, symbol, highlights],
        named: slots,
        ..
    }: GrammarArguments,
) -> Result<(String, GrammarSource), Error> {
    let name = decode::string(heap, name, "name")?.into_owned();
    let path = ctx.path_arg(heap, path, "grammar-path")?.to_path_buf();
    let symbol = decode::string(heap, symbol, "symbol")?.into_owned();
    let highlights = ctx.path_arg(heap, highlights, "highlights-path")?;
    let mut queries = QueryFiles::new(highlights.to_path_buf());
    for (kind, slot) in OptionalQuery::ALL.into_iter().zip(slots) {
        let label = format!("#:{}", kind.name());
        if let Some(file) = ctx.optional_path_arg(heap, or_false(slot), &label)? {
            queries = queries.with(kind, file.to_path_buf());
        }
    }
    let source = GrammarSource {
        path,
        symbol,
        queries,
    };
    Ok((name, source))
}

/// `(register-grammar! name grammar-path symbol highlights-path #:injections
/// #f #:textobjects #f #:indents #f #:context #f #:folds #f #:locals #f)`: see
/// [`syntax::register_grammar`].
fn register_grammar(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: GrammarArguments,
) -> Result<Value, Error> {
    let (name, source) = grammar(ctx, heap, arguments)?;
    let permit = ctx.permit_outside("register-grammar!").map_err(raise)?;
    syntax::register_grammar(ctx, &permit, name, source).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%check-grammar! name grammar-path symbol highlights-path ...)`: the
/// arguments of `register-grammar!`. See [`syntax::check_grammar`].
fn check_grammar(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: GrammarArguments,
) -> Result<Value, Error> {
    let (name, source) = grammar(ctx, heap, arguments)?;
    let permit = ctx.permit_outside("check-grammar!").map_err(raise)?;
    syntax::check_grammar(ctx, &permit, &name, source).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%grammar-optional-queries)`: `((keyword . file-name) ...)`, the keyword
/// `register-grammar!` takes each query file by and the file's name, as
/// [`syntax::grammar_optional_queries`] lists them.
fn grammar_optional_queries(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    let pairs: Vec<Value> = syntax::grammar_optional_queries()
        .into_iter()
        .map(|(key, file_name)| {
            let keyword = Value::Keyword(heap.intern(key));
            let file_name = convert::string(heap, file_name.to_owned());
            Value::Pair(heap.alloc_pair(keyword, file_name))
        })
        .collect();
    Ok(heap.alloc_list(&pairs))
}

/// `(language-has-grammar? name)`: see [`syntax::language_has_grammar`].
fn language_has_grammar(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(Value::Bool(syntax::language_has_grammar(ctx, &name)))
}

/// `captures` as a list of matches, each a list of `(name start-char
/// end-char)`, `name` one string shared by every entry of that name.
fn captures_value(heap: &mut Heap, captures: &Captures) -> Value {
    let names: Vec<Value> = captures
        .names
        .iter()
        .map(|name| convert::string(heap, name.to_string()))
        .collect();
    let matches: Vec<Value> = captures
        .matches
        .iter()
        .map(|entries| {
            let entries: Vec<Value> = entries
                .iter()
                .map(|entry| {
                    heap.alloc_list(&[
                        names[entry.name as usize],
                        convert::integer(entry.start_char),
                        convert::integer(entry.end_char),
                    ])
                })
                .collect();
            heap.alloc_list(&entries)
        })
        .collect();
    heap.alloc_list(&matches)
}

/// `(syntax-captures buffer language query #:ranges #f)`: `ranges` is `#f` or a
/// list of hashmaps with the keys `start-line` and `end-line`. See
/// [`syntax::syntax_captures`].
fn syntax_captures(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer, language, query],
        named: [ranges],
        ..
    }: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, buffer, "buffer")?;
    let language = decode::string(heap, language, "language")?.into_owned();
    let query = decode::string(heap, query, "query")?.into_owned();
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
    let ranges = decode::optional(or_false(ranges), |ranges| {
        decode::entries(
            heap,
            ranges,
            &"#:ranges",
            &[START_LINE, END_LINE],
            |[start, end]| Ok((start.non_negative()?, end.non_negative()?)),
        )
    })?;
    let captures =
        syntax::syntax_captures(ctx, buffer, &language, &query, ranges).map_err(raise)?;
    Ok(captures_value(heap, &captures))
}

/// `(parsed-text-captures parsed language query)`: see
/// [`syntax::parsed_text_captures`].
fn parsed_text_captures(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let ParsedText(parsed) = decode::opaque(heap, arguments[0], "parsed")?;
    let language = decode::string(heap, arguments[1], "language")?.into_owned();
    let query = decode::string(heap, arguments[2], "query")?.into_owned();
    let captures = syntax::parsed_text_captures(ctx, parsed, &language, &query).map_err(raise)?;
    Ok(captures_value(heap, &captures))
}

/// `(fold-start? pane line)`: see [`syntax::fold_start`].
fn fold_start(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let line = decode::non_negative(arguments[1], "line")?;
    let pane = decode::shown_handle(ctx, pane, "pane")?;
    let starts = syntax::fold_start(ctx, pane, line).map_err(raise)?;
    Ok(Value::Bool(starts))
}

/// `(%languages-dir)`: see [`syntax::languages_dir`], `#f` for none.
fn languages_dir(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let dir = syntax::languages_dir(ctx.dirs.runtime_dir_display.as_ref()).map_err(raise_fs)?;
    Ok(text_or_absent(heap, dir.as_deref()))
}

/// `(bundled-languages)`: see [`syntax::bundled_languages`].
fn bundled_languages(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    let names =
        syntax::bundled_languages(ctx.dirs.runtime_dir_display.as_ref()).map_err(raise_fs)?;
    Ok(string_list(heap, names))
}

/// `(language-script-buffer)`: the buffer the running language script is for,
/// `#f` in a run that is no language script's.
fn language_script_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    Ok(match ctx.session() {
        EvalSession::LanguageScript(buffer) => heap.alloc_opaque(ScriptBuffer(buffer)),
        EvalSession::Init | EvalSession::Runtime => convert::ABSENT,
    })
}
