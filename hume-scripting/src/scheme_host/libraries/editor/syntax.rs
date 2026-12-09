//! The syntax-and-languages group of `(hume editor)`: defining and
//! configuring languages, registering grammars, and reading what a query
//! captures in a syntax tree.

use hume_core::{
    BlockCommentTokens, LanguageField, LanguageFields, LineCommentTokens, OptionalQuery,
};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::builtins::ids::ParsedText;
use crate::host::Captures;
use crate::procedures::shapes::{END_LINE, START_LINE};
use crate::procedures::syntax::{self, GrammarPaths};
use crate::scheme_host::libraries::{keyword, raise, raise_fs, string_list, supplied};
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
    let fields = language_fields(heap, |field| {
        let at = LanguageField::ALL
            .iter()
            .position(|known| *known == field)
            .expect("a field is one of all the fields");
        (arguments[1 + 2 * at], format!("#:{}", field.name()))
    })?;
    syntax::configure_language(ctx, name, fields).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The fields the four values of a language spell, each `None` for `#f`.
/// `value` gives a field's value and the label an error names it by.
fn language_fields(
    heap: &Heap,
    value: impl Fn(LanguageField) -> (Value, String),
) -> Result<LanguageFields, Error> {
    let (roots, roots_label) = value(LanguageField::Roots);
    let (id, id_label) = value(LanguageField::LanguageId);
    let (line, line_label) = value(LanguageField::CommentTokens);
    let (block, block_label) = value(LanguageField::BlockCommentTokens);
    Ok(LanguageFields {
        roots: decode::optional(roots, |roots| decode::strings(heap, roots, &roots_label))?,
        lsp_language_id: decode::optional_string(heap, id, &id_label)?,
        comment_tokens: decode::optional(line, |tokens| {
            decode::strings(heap, tokens, &line_label)
        })?
        .map(LineCommentTokens::new)
        .transpose()
        .map_err(|e| raise(format!("{line_label}: {e}")))?,
        block_comment_tokens: decode::optional(block, |tokens| {
            decode::string_pairs(heap, tokens, &block_label, "a (start . end) pair")
        })?
        .map(BlockCommentTokens::new)
        .transpose()
        .map_err(|e| raise(format!("{block_label}: {e}")))?,
    })
}

/// What `%bundled-language-config` returned: `None` for `#f`, else the
/// fields of the hashmap, an absent key `None`.
pub(in crate::scheme_host) fn bundled_language_fields(
    heap: &Heap,
    config: Value,
) -> Result<Option<LanguageFields>, Error> {
    const LABEL: &str = "%bundled-language-config";
    decode::optional(config, |config| {
        let entry = decode::entry(heap, config, LABEL, &LanguageField::NAMES)?;
        language_fields(heap, |field| {
            let key = field.name();
            (
                entry.optional(key).unwrap_or(Value::Bool(false)),
                entry.label(key).to_string(),
            )
        })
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
