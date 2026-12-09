//! The syntax-and-languages group of `(hume editor)`: defining and
//! configuring languages, registering grammars, and reading what a query
//! captures in a syntax tree.

use hume_core::{
    BlockCommentTokens, LanguageField, LanguageFields, LineCommentTokens, OptionalQuery,
};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::host::Captures;
use crate::ids::ParsedText;
use crate::procedures::shapes::{END_LINE, START_LINE};
use crate::procedures::syntax::{self, GrammarPaths};
use crate::scheme_host::libraries::{
    keyword, raise, raise_fs, string_list, supplied, text_or_absent,
};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, decode};

/// The keywords that name a grammar's optional query files, in the order of
/// [`OptionalQuery::ALL`].
const QUERIES: [NamedParameter; 6] = [
    keyword("injections"),
    keyword("textobjects"),
    keyword("indents"),
    keyword("context"),
    keyword("folds"),
    keyword("locals"),
];

/// The arguments `register-grammar!` and `%check-grammar!` take.
const GRAMMAR: Parameters = Parameters {
    required: 4,
    optional: 0,
    named: &QUERIES,
    rest: false,
};

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] =
    &[Native::<ScriptEmbedding>::new(
        "%languages-dir",
        Arity::Exactly(0),
        languages_dir,
    )];

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "define-language!",
        Parameters {
            required: 1,
            optional: 3,
            named: &[],
            rest: false,
        },
        config!(define_language),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "configure-language!",
        Parameters {
            required: 1,
            optional: 0,
            named: &[
                keyword("roots"),
                keyword("language-id"),
                keyword("comment-tokens"),
                keyword("block-comment-tokens"),
            ],
            rest: false,
        },
        config!(configure_language),
    ),
    Native::<ScriptEmbedding>::with_parameters("register-grammar!", GRAMMAR, register_grammar),
    Native::<ScriptEmbedding>::with_parameters("%check-grammar!", GRAMMAR, check_grammar),
    Native::<ScriptEmbedding>::new(
        "%grammar-optional-queries",
        Arity::Exactly(0),
        grammar_optional_queries,
    ),
    Native::<ScriptEmbedding>::new(
        "language-has-grammar?",
        Arity::Exactly(1),
        language_has_grammar,
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "syntax-captures",
        Parameters {
            required: 3,
            optional: 0,
            named: &[keyword("ranges")],
            rest: false,
        },
        cmd!(syntax_captures),
    ),
    Native::<ScriptEmbedding>::new(
        "parsed-text-captures",
        Arity::Exactly(3),
        cmd!(parsed_text_captures),
    ),
    Native::<ScriptEmbedding>::new("fold-start?", Arity::Exactly(2), cmd!(fold_start)),
    Native::<ScriptEmbedding>::new("bundled-languages", Arity::Exactly(0), bundled_languages),
];

/// `(define-language! name [extensions '()] [globs '()] [shebangs '()])`:
/// see [`syntax::define_language`].
fn define_language(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?.into_owned();
    let list = |at: usize, parameter: &str| {
        if supplied(arguments, at + 1) {
            decode::strings(heap, arguments[at], parameter)
        } else {
            Ok(Vec::new())
        }
    };
    let extensions = list(1, "extensions")?;
    let globs = list(3, "globs")?;
    let shebangs = list(5, "shebangs")?;
    syntax::define_language(ctx, name, extensions, globs, shebangs).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(configure-language! name #:roots #f #:language-id #f #:comment-tokens #f
/// #:block-comment-tokens #f)`: a keyword left out or `#f` leaves its field as
/// it is. See [`syntax::configure_language`].
fn configure_language(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?.into_owned();
    let mut fields = LanguageFields::default();
    for (at, &field) in LanguageField::ALL.iter().enumerate() {
        let label = format!("#:{}", field.name());
        decode::optional(arguments[1 + 2 * at], |value| {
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

/// The name, files and symbol the arguments of [`GRAMMAR`] give.
fn grammar(heap: &Heap, arguments: &[Value]) -> Result<(String, GrammarPaths), Error> {
    let name = decode::string(heap, arguments[0], "name")?.into_owned();
    let grammar = decode::path(heap, arguments[1], "grammar-path")?;
    let symbol = decode::string(heap, arguments[2], "symbol")?.into_owned();
    let highlights = decode::path(heap, arguments[3], "highlights-path")?;
    let mut queries = Vec::new();
    for (index, kind) in OptionalQuery::ALL.into_iter().enumerate() {
        let path = decode::optional(arguments[4 + 2 * index], |path| {
            decode::path(heap, path, &format!("#:{}", kind.name()))
        })?;
        queries.extend(path.map(|path| (kind, path)));
    }
    let paths = GrammarPaths {
        grammar,
        symbol,
        highlights,
        queries,
    };
    Ok((name, paths))
}

/// `(register-grammar! name grammar-path symbol highlights-path #:injections
/// #f #:textobjects #f #:indents #f #:context #f #:folds #f #:locals #f)`: see
/// [`syntax::register_grammar`].
fn register_grammar(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let (name, paths) = grammar(heap, arguments)?;
    syntax::register_grammar(ctx, name, paths).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%check-grammar! name grammar-path symbol highlights-path ...)`: the
/// arguments of `register-grammar!`. See [`syntax::check_grammar`].
fn check_grammar(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let (name, paths) = grammar(heap, arguments)?;
    syntax::check_grammar(ctx, &name, paths).map_err(raise)?;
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
            let file_name = Value::String(heap.alloc_string(file_name.to_owned()));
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
        .map(|name| Value::String(heap.alloc_string(name.to_string())))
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
                        Value::Fixnum(entry.start_char as i64),
                        Value::Fixnum(entry.end_char as i64),
                    ])
                })
                .collect();
            heap.alloc_list(&entries)
        })
        .collect();
    heap.alloc_list(&matches)
}

/// `(syntax-captures pane language query #:ranges #f)`: `ranges` is `#f` or a
/// list of hashmaps with the keys `start-line` and `end-line`. See
/// [`syntax::syntax_captures`].
fn syntax_captures(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let language = decode::string(heap, arguments[1], "language")?.into_owned();
    let query = decode::string(heap, arguments[2], "query")?.into_owned();
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let ranges = decode::optional(arguments[3], |ranges| {
        decode::entries(heap, ranges, "#:ranges", &[START_LINE, END_LINE], |entry| {
            Ok((
                entry.non_negative(START_LINE)?,
                entry.non_negative(END_LINE)?,
            ))
        })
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
