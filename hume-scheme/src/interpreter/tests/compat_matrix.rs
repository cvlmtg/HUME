//! The definitions in bootstrap.scm, prelude.scm, shells.scm and the core
//! plugins whose formals hold a `#:name` or a `[ ]`, written here with
//! `( )` for `[ ]`. Each one's body returns the list of its parameters, and
//! each is called in the shapes those files use.

use super::*;

/// A default expression, and the `write` text of the value it gives.
struct DefaultValue {
    source: &'static str,
    written: &'static str,
}

struct Optional {
    variable: &'static str,
    default: DefaultValue,
}

/// A named formal: the keyword object that supplies it, its variable, and
/// its default, absent when the call must supply it.
struct Named {
    keyword: &'static str,
    variable: &'static str,
    default: Option<DefaultValue>,
}

struct Definition {
    name: &'static str,
    positional: &'static [&'static str],
    optional: &'static [Optional],
    named: &'static [Named],
}

/// A call's source and the `write` text of the list it returns.
struct Call {
    source: String,
    expected: String,
}

const fn value(source: &'static str, written: &'static str) -> DefaultValue {
    DefaultValue { source, written }
}

const FALSE: DefaultValue = value("#f", "#f");
const TRUE: DefaultValue = value("#t", "#t");
const EMPTY_LIST: DefaultValue = value("'()", "()");
const EMPTY_STRING: DefaultValue = value("\"\"", "\"\"");
const ZERO: DefaultValue = value("0", "0");
const A_HASH: DefaultValue = value("(hash)", "a-hash");
const A_PROCEDURE: DefaultValue = value("(lambda (first . _) first)", "a-procedure");
const EXIT_CODES: DefaultValue = value("%picker-source-default-ok-exit-codes", "(0)");

const fn optional(variable: &'static str, default: DefaultValue) -> Optional {
    Optional { variable, default }
}

/// A named formal whose keyword is its variable's name.
const fn named(name: &'static str, default: DefaultValue) -> Named {
    named_as(name, name, default)
}

const fn named_as(keyword: &'static str, variable: &'static str, default: DefaultValue) -> Named {
    Named {
        keyword,
        variable,
        default: Some(default),
    }
}

const fn required(name: &'static str) -> Named {
    Named {
        keyword: name,
        variable: name,
        default: None,
    }
}

const fn definition(
    name: &'static str,
    positional: &'static [&'static str],
    named: &'static [Named],
) -> Definition {
    Definition {
        name,
        positional,
        optional: &[],
        named,
    }
}

const DEFINITIONS: &[Definition] = &[
    // bootstrap.scm
    definition(
        "declare-plugin!",
        &["name"],
        &[
            named("entry", FALSE),
            named("commands", EMPTY_LIST),
            named("typed-commands", EMPTY_LIST),
            named("events", EMPTY_LIST),
            named("languages", EMPTY_LIST),
            named("config", FALSE),
        ],
    ),
    definition(
        "load-plugin!",
        &["name"],
        &[
            named("entry", FALSE),
            named("config", A_HASH),
            named("ref", FALSE),
        ],
    ),
    definition(
        "define-command!",
        &["name", "doc", "proc"],
        &[named("repeatable", FALSE), named("inline-output", FALSE)],
    ),
    definition(
        "define-typed-command!",
        &["name", "doc", "proc"],
        &[named("inline-output", FALSE), named("complete", FALSE)],
    ),
    definition(
        "register-lsp-server!",
        &["name"],
        &[
            required("command"),
            named("args", EMPTY_LIST),
            named("init-options", FALSE),
            named("settings", FALSE),
            named("env", EMPTY_LIST),
        ],
    ),
    definition(
        "lsp-request!",
        &["pane", "method", "params", "callback"],
        &[
            named("feature", FALSE),
            named("to", FALSE),
            named("unavailable", value("'error", "error")),
            named("allow-stale", FALSE),
            named("supersede", FALSE),
            named("require-focus", FALSE),
            named("tracked", FALSE),
        ],
    ),
    definition(
        "lsp-request-all!",
        &["pane", "method", "params", "callback"],
        &[
            named("feature", FALSE),
            named("unavailable", value("'error", "error")),
            named("allow-stale", FALSE),
            named("supersede", FALSE),
            named("require-focus", FALSE),
            named("tracked", FALSE),
        ],
    ),
    definition(
        "lsp-notify!",
        &["pane", "method", "params"],
        &[named("feature", FALSE), named("to", FALSE)],
    ),
    definition(
        "lsp-route",
        &["pane"],
        &[named("feature", FALSE), named("method", FALSE)],
    ),
    definition(
        "lsp-capability",
        &["server"],
        &[named("feature", FALSE), named("method", FALSE)],
    ),
    definition("debounce-by", &["ms", "proc"], &[named("key", A_PROCEDURE)]),
    definition(
        "diagnostics-for-buffer",
        &["pane"],
        &[named("severity", FALSE), named("range", FALSE)],
    ),
    definition("diagnostic-counts", &["pane"], &[named("severity", FALSE)]),
    definition(
        "set-eol-text!",
        &["pane", "source", "lines"],
        &[named_as("hide-on-insert-line", "hide", FALSE)],
    ),
    definition("buffer-text", &["pane"], &[named("range", FALSE)]),
    definition("buffer-lines", &["pane"], &[named("range", FALSE)]),
    definition(
        "syntax-captures",
        &["pane", "language", "query"],
        &[named("ranges", FALSE)],
    ),
    definition(
        "set-conceals!",
        &["pane", "source", "entries"],
        &[named("overlaps", value("'error", "error"))],
    ),
    definition(
        "bind-key!",
        &["mode", "key", "cmd"],
        &[named("keymap", FALSE)],
    ),
    definition(
        "bind-key-extend!",
        &["mode", "key", "cmd"],
        &[named("keymap", FALSE)],
    ),
    definition("unbind-key!", &["mode", "key"], &[named("keymap", FALSE)]),
    definition(
        "buffer-display-path",
        &["pane"],
        &[named("relative", FALSE)],
    ),
    definition("path->display", &["path"], &[named("relative", FALSE)]),
    definition(
        "close-buffer!",
        &["pane"],
        &[named("discard-unsaved", FALSE)],
    ),
    definition("focused-pane", &[], &[named("in-scope", FALSE)]),
    definition(
        "apply-text-edits!",
        &["pane", "edits"],
        &[named_as("expect-generation", "gen", FALSE)],
    ),
    definition(
        "edit-text!",
        &["pane", "edits"],
        &[named_as("expect-generation", "gen", FALSE)],
    ),
    definition(
        "apply-workspace-edit!",
        &["pane", "wsedit"],
        &[named_as("expect-generation", "gen", FALSE)],
    ),
    definition(
        "prompt!",
        &["pane", "label", "on-confirm"],
        &[named("prefill", EMPTY_STRING)],
    ),
    definition(
        "register-completion-source!",
        &["name", "proc"],
        &[
            required("target"),
            named_as("match", "match-kind", value("'fuzzy", "fuzzy")),
            named("priority", ZERO),
            named("resolve", FALSE),
            named("token-chars", EMPTY_STRING),
            named("cancel", FALSE),
        ],
    ),
    definition(
        "completion-emit!",
        &["id", "items"],
        &[
            named("incomplete", FALSE),
            named("more", FALSE),
            named("span", FALSE),
            named("prefix", TRUE),
        ],
    ),
    definition(
        "spawn-async!",
        &["cmd", "args", "callback"],
        &[named("cwd", FALSE)],
    ),
    definition("run-capture!", &["cmd", "args"], &[named("cwd", FALSE)]),
    definition(
        "run-inline-output!",
        &["cmd", "args"],
        &[named("cwd", FALSE), named("env", EMPTY_LIST)],
    ),
    definition(
        "show-popup!",
        &["pane", "text"],
        &[
            named("anchor", value("'cursor", "cursor")),
            named("kind", value("'sticky", "sticky")),
            named("lang", FALSE),
        ],
    ),
    definition(
        "show-drawer-list!",
        &["pane", "items", "on-select"],
        &[
            named("selected", ZERO),
            named("truncate", value("'tail", "tail")),
            named("render", FALSE),
        ],
    ),
    definition(
        "update-drawer-list!",
        &["token", "items", "on-select", "selected"],
        &[named("render", FALSE)],
    ),
    definition(
        "picker!",
        &["pane", "items", "keymap"],
        &[
            named("prompt", EMPTY_STRING),
            named("pending", FALSE),
            named("query", EMPTY_STRING),
            named("truncate", value("'head", "head")),
            named("render", FALSE),
            named("on-close", FALSE),
        ],
    ),
    definition(
        "picker-move!",
        &["token", "count"],
        &[named("by", value("'row", "row"))],
    ),
    definition(
        "picker-source-spawn!",
        &["token", "cmd", "args"],
        &[
            named("cwd", FALSE),
            named("nul", FALSE),
            named("ok-exit-codes", EXIT_CODES),
        ],
    ),
    definition(
        "picker-command-source",
        &["argv-for"],
        &[
            named("cwd", FALSE),
            named("nul", FALSE),
            named("ok-exit-codes", EXIT_CODES),
        ],
    ),
    definition(
        "live-picker!",
        &["pane", "keymap"],
        &[
            required("source"),
            named("prompt", EMPTY_STRING),
            named("query", EMPTY_STRING),
            named("debounce-ms", value("150", "150")),
            named("truncate", value("'head", "head")),
            named("render", FALSE),
            named("on-close", FALSE),
        ],
    ),
    // prelude.scm
    Definition {
        name: "define-language!",
        positional: &["name"],
        optional: &[
            optional("exts", EMPTY_LIST),
            optional("globs", EMPTY_LIST),
            optional("shebangs", EMPTY_LIST),
        ],
        named: &[],
    },
    definition(
        "configure-language!",
        &["name"],
        &[
            named("roots", FALSE),
            named("language-id", FALSE),
            named("comment-tokens", FALSE),
            named("block-comment-tokens", FALSE),
        ],
    ),
    definition(
        "register-grammar!",
        &["name", "grammar-path", "symbol", "highlights-path"],
        &[
            named_as("injections", "injections-path", FALSE),
            named_as("textobjects", "textobjects-path", FALSE),
            named_as("indents", "indents-path", FALSE),
            named_as("context", "context-path", FALSE),
            named_as("folds", "folds-path", FALSE),
            named_as("locals", "locals-path", FALSE),
        ],
    ),
    // shells.scm
    definition(
        "register-shell-dialect!",
        &["name"],
        &[
            required("programs"),
            named("program-extensions", value("'(\".exe\")", "(\".exe\")")),
            required("parse"),
            required("write"),
        ],
    ),
    // runtime/plugins/core
    definition(
        "lsp/run-action",
        &["pane", "server", "action", "gen"],
        &[named("resolved?", FALSE)],
    ),
    definition(
        "lsp/goto-request",
        &["pane", "method"],
        &[
            named("shape", value("(lambda (params) params)", "a-procedure")),
            named("always-drawer?", FALSE),
            named("what", value("\"goto\"", "\"goto\"")),
            named(
                "not-found-msg",
                value("\"No definition found\"", "\"No definition found\""),
            ),
            named("require-focus", FALSE),
        ],
    ),
    definition(
        "lsp/with-servers",
        &["pane", "what", "proceed"],
        &[named("feature", FALSE), named("method", FALSE)],
    ),
    definition(
        "pickers/source-picker!",
        &["pane", "prompt", "handler", "cmd", "args"],
        &[named("render", FALSE)],
    ),
    definition(
        "plum/install-repo!",
        &["url", "dest", "ref"],
        &[named("build", FALSE)],
    ),
    definition(
        "plum/batch-run!",
        &["verb", "names", "thunk"],
        &[
            named("none", FALSE),
            named("skip", FALSE),
            named("progress", FALSE),
        ],
    ),
];

/// What the definitions need around them: the editor's runtime supplies
/// `hash` and bootstrap.scm the exit-code default, and `caught` reports an
/// error object's message and irritants.
const SUPPORT: &str = "
(define (hash) 'a-hash)
(define %picker-source-default-ok-exit-codes '(0))
(define (caught thunk procedure)
  (guard (e (#t (let ((irritants (error-object-irritants e)))
                  (list (error-object-message e)
                        (length irritants)
                        (eq? (car irritants) procedure)
                        (cadr irritants)))))
    (thunk)))";

impl Definition {
    fn variables(&self) -> impl Iterator<Item = &'static str> {
        let positional = self.positional.iter().copied();
        let optional = self.optional.iter().map(|optional| optional.variable);
        let named = self.named.iter().map(|named| named.variable);
        positional.chain(optional).chain(named)
    }

    /// The definition as the repo writes it, with the body that lists the
    /// parameters in formals order.
    fn source(&self) -> String {
        let mut formals = vec![self.name.to_string()];
        formals.extend(self.positional.iter().map(|name| name.to_string()));
        formals.extend(
            self.optional
                .iter()
                .map(|optional| format!("({} {})", optional.variable, optional.default.source)),
        );
        for named in self.named {
            formals.push(match &named.default {
                None => format!("#:{} {}", named.keyword, named.variable),
                Some(default) => {
                    format!(
                        "#:{} ({} {})",
                        named.keyword, named.variable, default.source
                    )
                }
            });
        }
        let variables: Vec<_> = self.variables().collect();
        format!(
            "(define ({}) (list {}))",
            formals.join(" "),
            variables.join(" ")
        )
    }

    /// The indexes of the named formals a call supplies, in the order the
    /// call writes them: the required ones, each optional one beside them,
    /// all in declaration order and all in reverse.
    fn named_shapes(&self) -> Vec<Vec<usize>> {
        let required: Vec<usize> = (0..self.named.len())
            .filter(|&index| self.named[index].default.is_none())
            .collect();
        let mut shapes = vec![required.clone()];
        for index in (0..self.named.len()).filter(|index| !required.contains(index)) {
            let mut shape = required.clone();
            shape.push(index);
            shape.sort_unstable();
            shapes.push(shape);
        }
        let all: Vec<usize> = (0..self.named.len()).collect();
        shapes.push(all.clone());
        shapes.push(all.into_iter().rev().collect());
        shapes
    }

    /// The source of a call with the first `optionals` optional positionals
    /// and the named formals `supplied` lists, in that order.
    fn call_source(&self, optionals: usize, supplied: &[usize]) -> String {
        let mut arguments = vec![self.name.to_string()];
        arguments.extend((1..=self.positional.len()).map(|value| value.to_string()));
        arguments.extend((0..optionals).map(|index| (10 + index).to_string()));
        arguments.extend(
            supplied
                .iter()
                .map(|&index| format!("#:{} {}", self.named[index].keyword, 100 + index)),
        );
        format!("({})", arguments.join(" "))
    }

    /// The `write` text of the list that call returns: the positionals, then
    /// each named formal's supplied value or its default's.
    fn expected(&self, optionals: usize, supplied: &[usize]) -> String {
        let mut values: Vec<String> = (1..=self.positional.len()).map(|v| v.to_string()).collect();
        for (index, optional) in self.optional.iter().enumerate() {
            values.push(if index < optionals {
                (10 + index).to_string()
            } else {
                optional.default.written.to_string()
            });
        }
        for (index, named) in self.named.iter().enumerate() {
            values.push(if supplied.contains(&index) {
                (100 + index).to_string()
            } else {
                let default = named.default.as_ref();
                default
                    .unwrap_or_else(|| panic!("{}: a required formal is left out", self.name))
                    .written
                    .to_string()
            });
        }
        format!("({})", values.join(" "))
    }

    /// Every call the repo makes of the definition. A procedure with named
    /// formals is called with all its optional positionals, since a keyword
    /// object after fewer would be taken for one.
    fn calls(&self) -> Vec<Call> {
        let prefixes = if self.named.is_empty() {
            0..=self.optional.len()
        } else {
            self.optional.len()..=self.optional.len()
        };
        prefixes
            .flat_map(|optionals| {
                self.named_shapes().into_iter().map(move |supplied| Call {
                    source: self.call_source(optionals, &supplied),
                    expected: self.expected(optionals, &supplied),
                })
            })
            .collect()
    }
}

fn interpreter_with_the_definitions() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, SUPPORT);
    for definition in DEFINITIONS {
        eval(&mut interpreter, &definition.source());
    }
    interpreter
}

#[test]
fn the_matrix_names_each_definition_once() {
    assert_eq!(DEFINITIONS.len(), 52);
    let mut names: Vec<_> = DEFINITIONS
        .iter()
        .map(|definition| definition.name)
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 52);
}

#[test]
fn each_definition_binds_every_call_shape_the_repo_uses() {
    let mut interpreter = interpreter_with_the_definitions();
    for definition in DEFINITIONS {
        for call in definition.calls() {
            let source = format!(
                "(map (lambda (v) (if (procedure? v) 'a-procedure v)) {})",
                call.source
            );
            let value = eval(&mut interpreter, &source);
            assert_eq!(
                written(&interpreter, value),
                datum_text(&call.expected),
                "{}",
                call.source
            );
        }
    }
}

#[test]
fn a_required_keyword_left_out_is_named_by_the_error() {
    let mut interpreter = interpreter_with_the_definitions();
    let mut checked = 0;
    for definition in DEFINITIONS {
        for (left_out, named) in definition.named.iter().enumerate() {
            if named.default.is_some() {
                continue;
            }
            let supplied: Vec<usize> = (0..definition.named.len())
                .filter(|&index| index != left_out)
                .collect();
            let call = definition.call_source(definition.optional.len(), &supplied);
            let caught = format!("(caught (lambda () {call}) {})", definition.name);
            let value = eval(&mut interpreter, &caught);
            assert_eq!(
                written(&interpreter, value),
                format!("(\"missing keyword argument\" 2 #t #:{})", named.keyword),
                "{call}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 6);
}
