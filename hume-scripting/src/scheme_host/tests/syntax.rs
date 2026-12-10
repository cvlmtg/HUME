use hume_core::{ConfigOrigin, LanguageFields, OptionalQuery};
use hume_platform::path::AbsolutePath;
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;

use super::editor::{editor_host, init_effects};
use super::*;
use crate::host::{CaptureEntry, Captures};
use crate::testing::recording_host::{Call, GrammarFiles, RecordingHost};
use crate::{Effect, PendingLanguageReg};

/// The first line of the report of `source`, run as init code.
fn init_refusal(source: &str) -> String {
    init_refusal_on(&mut editor_host(), &mut RecordingHost::new(), source)
}

/// What a `define-language!` effect queued: its name, extensions, globs and
/// shebangs.
fn identity(effect: &Effect) -> (String, Vec<String>, Vec<String>, Vec<String>) {
    let Effect::LanguageReg(PendingLanguageReg::Identity {
        name,
        identity,
        origin,
    }) = effect
    else {
        panic!("a language definition: {effect:?}");
    };
    assert_eq!(*origin, ConfigOrigin::User);
    (
        name.clone(),
        identity
            .extensions
            .iter()
            .map(|extension| extension.as_str().to_owned())
            .collect(),
        identity
            .globs
            .iter()
            .map(|glob| glob.glob().glob().to_owned())
            .collect(),
        identity
            .shebangs
            .iter()
            .map(|shebang| shebang.as_str().to_owned())
            .collect(),
    )
}

/// The fields a `configure-language!` effect queued for `name`.
fn configured(effect: &Effect) -> (&str, &LanguageFields) {
    let Effect::LanguageReg(PendingLanguageReg::Configure {
        name,
        fields,
        origin,
    }) = effect
    else {
        panic!("a language configuration: {effect:?}");
    };
    assert_eq!(*origin, ConfigOrigin::User);
    (name, fields)
}

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn define_language_takes_its_three_lists_as_optional_arguments_defaulting_to_none() {
    let mut editor = RecordingHost::new();
    let effects = init_effects(
        &mut editor,
        r#"(define-language! "a")
           (define-language! "b" '("x" "y"))
           (define-language! "c" '("x") '("*.z"))
           (define-language! "d" '("x") '("*.z") '("sh"))"#,
    );
    let queued: Vec<_> = effects.iter().map(identity).collect();
    assert_eq!(
        queued,
        [
            ("a".to_owned(), vec![], vec![], vec![]),
            ("b".to_owned(), strs(&["x", "y"]), vec![], vec![]),
            ("c".to_owned(), strs(&["x"]), strs(&["*/*.z"]), vec![]),
            (
                "d".to_owned(),
                strs(&["x"]),
                strs(&["*/*.z"]),
                strs(&["sh"])
            ),
        ]
    );
}

#[test]
fn define_language_refuses_what_is_no_list_of_strings_and_names_the_language_a_rule_refuses() {
    for (source, expected) in [
        ("(define-language! 5)", "name: expected a string 5"),
        (
            r#"(define-language! "a" #f)"#,
            "extensions: expected a proper list #f",
        ),
        (
            r#"(define-language! "a" '(1))"#,
            "extensions: expected a string 1",
        ),
        (
            r#"(define-language! "a" '("x") "*.y")"#,
            r#"globs: expected a proper list "*.y""#,
        ),
        (
            r#"(define-language! "a" '("x") '("*.y") '(#\s))"#,
            r#"shebangs: expected a string #\s"#,
        ),
    ] {
        assert_eq!(init_refusal(source), expected, "{source}");
    }
    assert!(init_refusal(r#"(define-language! "a" '("x/y"))"#).starts_with(r#""a": "#));
    assert!(
        init_refusal(r#"(define-language! "a" '() '("["))"#).starts_with(r#""a": invalid glob"#)
    );
}

#[test]
fn configure_language_passes_each_keyword_it_is_given_and_leaves_the_rest_alone() {
    let mut editor = RecordingHost::new();
    let effects = init_effects(
        &mut editor,
        r##"(configure-language! "none")
           (configure-language! "roots" #:roots '("Cargo.toml"))
           (configure-language! "id" #:language-id "rs")
           (configure-language! "line" #:comment-tokens '("//" "///"))
           (configure-language! "block" #:block-comment-tokens '(("/*" . "*/")))
           (configure-language! "false" #:roots #f #:language-id #f)
           (configure-language! "all" #:roots '("a") #:language-id "b"
                                #:comment-tokens '("#") #:block-comment-tokens '(("<" . ">")))"##,
    );
    let queued: Vec<_> = effects.iter().map(configured).collect();
    let line = |tokens: &[&str]| Some(hume_core::LineCommentTokens::from_strs(tokens));
    let block = |pairs: &[(&str, &str)]| {
        Some(
            hume_core::BlockCommentTokens::new(
                pairs
                    .iter()
                    .map(|(start, end)| ((*start).to_owned(), (*end).to_owned()))
                    .collect(),
            )
            .expect("valid block comment tokens"),
        )
    };
    let none = LanguageFields::default;
    assert_eq!(
        queued,
        [
            ("none", &none()),
            (
                "roots",
                &LanguageFields {
                    roots: Some(strs(&["Cargo.toml"])),
                    ..none()
                }
            ),
            (
                "id",
                &LanguageFields {
                    lsp_language_id: Some("rs".to_owned()),
                    ..none()
                }
            ),
            (
                "line",
                &LanguageFields {
                    comment_tokens: line(&["//", "///"]),
                    ..none()
                }
            ),
            (
                "block",
                &LanguageFields {
                    block_comment_tokens: block(&[("/*", "*/")]),
                    ..none()
                }
            ),
            ("false", &none()),
            (
                "all",
                &LanguageFields {
                    roots: Some(strs(&["a"])),
                    lsp_language_id: Some("b".to_owned()),
                    comment_tokens: line(&["#"]),
                    block_comment_tokens: block(&[("<", ">")]),
                }
            ),
        ]
    );
}

#[test]
fn configure_language_refuses_a_keyword_value_the_field_cannot_take_and_an_undeclared_keyword() {
    for (source, expected) in [
        (
            r#"(configure-language! "a" #:roots "x")"#,
            r#"#:roots: expected a proper list "x""#,
        ),
        (
            r#"(configure-language! "a" #:language-id 5)"#,
            "#:language-id: expected a string 5",
        ),
        (
            r#"(configure-language! "a" #:comment-tokens '())"#,
            "#:comment-tokens: expected at least one token",
        ),
        (
            r#"(configure-language! "a" #:block-comment-tokens '(("a" . "")))"#,
            "#:block-comment-tokens: a token is empty",
        ),
        (
            r#"(configure-language! "a" #:block-comment-tokens '("x"))"#,
            r#"#:block-comment-tokens: expected each entry to be a (start . end) pair "x""#,
        ),
    ] {
        assert_eq!(init_refusal(source), expected, "{source}");
    }
    assert!(init_refusal(r#"(configure-language! "a" #:nope 1)"#).contains("unknown keyword"));
}

/// The files `register-grammar!` is called with in these tests.
struct Files {
    library: AbsolutePath,
    highlights: AbsolutePath,
}

impl Files {
    fn new() -> Self {
        Self {
            library: AbsolutePath::rooted("/gate/grammar.so"),
            highlights: AbsolutePath::rooted("/gate/queries/highlights.scm"),
        }
    }

    /// The arguments of `register-grammar!`, with `keywords` after the four
    /// positional ones.
    fn args(&self, keywords: &str) -> String {
        format!(
            "\"g\" {} \"tree_sitter_g\" {} {keywords}",
            script_path_literal(&self.library),
            script_path_literal(&self.highlights),
        )
    }

    /// The files the host is given for `queries`.
    fn expected(&self, queries: Vec<(OptionalQuery, std::path::PathBuf)>) -> GrammarFiles {
        GrammarFiles {
            name: "g".to_owned(),
            library: self.library.to_path_buf(),
            symbol: "tree_sitter_g".to_owned(),
            highlights: self.highlights.to_path_buf(),
            queries,
        }
    }
}

/// The files a queued grammar registration names.
fn registered(effect: &Effect) -> GrammarFiles {
    let Effect::LanguageReg(PendingLanguageReg::Grammar(reg)) = effect else {
        panic!("a grammar registration: {effect:?}");
    };
    assert_eq!(reg.origin, ConfigOrigin::User);
    GrammarFiles::of(&reg.name, &reg.source)
}

#[test]
fn register_grammar_queues_the_files_it_names_while_init_loads() {
    let files = Files::new();
    let mut editor = RecordingHost::new();
    let effects = init_effects(
        &mut editor,
        &format!("(register-grammar! {})", files.args("")),
    );
    let [effect] = effects.as_slice() else {
        panic!("one registration: {effects:?}");
    };
    assert_eq!(registered(effect), files.expected(vec![]));
    assert!(editor.calls.is_empty(), "{:?}", editor.calls);
}

#[test]
fn register_grammar_takes_each_optional_query_by_the_keyword_of_its_name() {
    let files = Files::new();
    let query = |kind: OptionalQuery| AbsolutePath::rooted(format!("/gate/{}.scm", kind.name()));
    for kind in OptionalQuery::ALL {
        let mut editor = RecordingHost::new();
        let path = query(kind);
        let effects = init_effects(
            &mut editor,
            &format!(
                "(register-grammar! {})",
                files.args(&format!("#:{} {}", kind.name(), script_path_literal(&path)))
            ),
        );
        assert_eq!(
            registered(&effects[0]),
            files.expected(vec![(kind, path.to_path_buf())]),
            "{}",
            kind.name()
        );
    }
    let all: String = OptionalQuery::ALL
        .iter()
        .map(|kind| format!("#:{} {} ", kind.name(), script_path_literal(&query(*kind))))
        .collect();
    let mut editor = RecordingHost::new();
    let effects = init_effects(
        &mut editor,
        &format!("(register-grammar! {})", files.args(&all)),
    );
    assert_eq!(
        registered(&effects[0]),
        files.expected(
            OptionalQuery::ALL
                .into_iter()
                .map(|kind| (kind, query(kind).to_path_buf()))
                .collect()
        )
    );
    let mut editor = RecordingHost::new();
    let effects = init_effects(
        &mut editor,
        &format!(
            "(register-grammar! {})",
            files.args("#:folds #f #:locals #f")
        ),
    );
    assert_eq!(registered(&effects[0]), files.expected(vec![]));
}

#[test]
fn register_grammar_reads_a_symbol_argument_as_its_name() {
    let files = Files::new();
    let mut editor = RecordingHost::new();
    let effects = init_effects(
        &mut editor,
        &format!(
            "(register-grammar! \"g\" {} 'tree_sitter_g {})",
            script_path_literal(&files.library),
            script_path_literal(&files.highlights),
        ),
    );
    assert_eq!(registered(&effects[0]), files.expected(vec![]));
}

#[test]
fn register_grammar_refuses_a_path_that_is_no_string_and_an_undeclared_keyword() {
    let files = Files::new();
    assert_eq!(
        init_refusal(&format!("(register-grammar! {})", files.args("#:folds 5"))),
        "#:folds: expected a string path 5"
    );
    assert_eq!(
        init_refusal("(register-grammar! \"g\" 1 \"s\" \"h\")"),
        "grammar-path: expected a string path 1"
    );
    let unresolvable = if cfg!(windows) { "Q:x" } else { "missing/../x" };
    let refused = init_refusal(&format!(
        "(register-grammar! {})",
        files.args(&format!("#:injections \"{unresolvable}\""))
    ));
    assert!(
        refused.starts_with(&format!("#:injections: {unresolvable}: ")),
        "{refused}"
    );
    for source in [
        format!("(register-grammar! {})", files.args("#:nope \"x\"")),
        format!("(%check-grammar! {})", files.args("#:nope \"x\"")),
    ] {
        assert!(
            init_refusal(&source).contains("unknown keyword"),
            "{source}"
        );
    }
}

#[test]
fn register_grammar_outside_init_loads_the_grammar_at_once_and_queues_a_sweep() {
    let files = Files::new();
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let ran = run_session_on(
        &mut host,
        &mut editor,
        &format!("(register-grammar! {})", files.args("")),
    );
    ran.outcome.expect("the registration returns");
    assert_eq!(
        editor.calls,
        [Call::AttachGrammar {
            grammar: files.expected(vec![]),
            origin: ConfigOrigin::User,
        }]
    );
    let [Effect::GrammarSweep(name)] = ran.effects.as_slice() else {
        panic!("one sweep: {:?}", ran.effects);
    };
    assert_eq!(name, "g");
}

#[test]
fn check_grammar_gives_the_host_the_files_of_register_grammar_and_queues_nothing() {
    let files = Files::new();
    let path = AbsolutePath::rooted("/gate/folds.scm");
    for session in ["init", "runtime"] {
        let mut host = editor_host();
        let mut editor = RecordingHost::new();
        let call = format!(
            "(%check-grammar! {})",
            files.args(&format!("#:folds {}", script_path_literal(&path)))
        );
        let ran = if session == "init" {
            host.eval("test", &call, 1000, &mut editor)
        } else {
            run_session_on(&mut host, &mut editor, &call)
        };
        ran.outcome.expect("the check returns");
        assert!(ran.effects.is_empty(), "{session}: {:?}", ran.effects);
        assert!(editor.calls.is_empty(), "{session}: {:?}", editor.calls);
        assert_eq!(
            *editor.checked.borrow(),
            [files.expected(vec![(OptionalQuery::Folds, path.to_path_buf())])],
            "{session}"
        );
    }
}

#[test]
fn the_optional_queries_are_listed_by_keyword_with_the_file_each_is_read_from() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal? (%grammar-optional-queries)
                   '((#:injections . "injections.scm") (#:textobjects . "textobjects.scm")
                     (#:indents . "indents.scm") (#:context . "context.scm")
                     (#:folds . "folds.scm") (#:locals . "locals.scm")))"#,
    );
}

#[test]
fn language_has_grammar_asks_the_host_for_the_language() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.grammars = vec!["rust".to_owned()];
    holds_on(&mut host, &mut editor, r#"(language-has-grammar? "rust")"#);
    holds_on(
        &mut host,
        &mut editor,
        r#"(not (language-has-grammar? "lisp"))"#,
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(language-has-grammar? 5)"),
        "name: expected a string 5"
    );
}

#[test]
fn bundled_languages_lists_the_stems_of_the_runtime_languages_sorted() {
    let runtime = tempfile::tempdir().unwrap();
    let languages = runtime.path().join("scheme").join("languages");
    std::fs::create_dir_all(&languages).unwrap();
    for file in ["b.scm", "a.scm", "a-b.scm", "notes.txt"] {
        std::fs::write(languages.join(file), "").unwrap();
    }
    let dirs = Dirs {
        runtime: Some(runtime.path().to_path_buf()),
        ..Dirs::none()
    };
    let (mut host, _) = host_in(&dirs);
    let mut editor = RecordingHost::new();
    run_on(&mut host, &mut editor, "(import (hume editor))");
    let rooted = run_on(&mut host, &mut editor, "(bundled-languages)");
    assert_eq!(
        read_rooted(&host, &rooted, strings),
        ["a", "a-b", "b"].map(str::to_owned)
    );
}

#[test]
fn bundled_languages_is_empty_for_a_runtime_with_no_languages_and_for_no_runtime() {
    let runtime = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        runtime: Some(runtime.path().to_path_buf()),
        ..Dirs::none()
    };
    for dirs in [dirs, Dirs::none()] {
        let (mut host, _) = host_in(&dirs);
        let mut editor = RecordingHost::new();
        run_on(&mut host, &mut editor, "(import (hume editor))");
        holds_on(&mut host, &mut editor, "(null? (bundled-languages))");
    }
}

/// The captures the recording host answers with: two matches over two names.
fn canned_captures() -> Captures {
    let entry = |name, start_char, end_char| CaptureEntry {
        name,
        start_char,
        end_char,
    };
    Captures {
        names: vec!["a".into(), "b".into()],
        matches: vec![vec![entry(0, 1, 2), entry(1, 3, 4)], vec![entry(0, 5, 6)]],
    }
}

/// What a script reads of [`canned_captures`].
const CANNED_LIST: &str = r#"'((("a" 1 2) ("b" 3 4)) (("a" 5 6)))"#;

/// A host whose first buffer holds three lines.
fn host_with_text() -> RecordingHost {
    let mut editor = RecordingHost::new();
    let buffer = editor.first_buffer();
    editor.edit(buffer, "a\nb\nc\n");
    editor.captures = canned_captures();
    editor
}

fn lines(start: usize, end: usize) -> ExclusiveRange<ContentLine> {
    ExclusiveRange::new(ContentLine::new(start), ContentLine::new(end))
}

#[test]
fn syntax_captures_without_ranges_asks_for_every_line_and_lists_each_match() {
    let mut host = editor_host();
    let mut editor = host_with_text();
    holds_on(
        &mut host,
        &mut editor,
        &format!(r#"(equal? (syntax-captures (open-pane) "rust" "(a) @a") {CANNED_LIST})"#),
    );
    assert_eq!(
        *editor.reads.borrow(),
        [Call::SyntaxCaptures {
            buffer: editor.first_buffer(),
            language: "rust".to_owned(),
            query: "(a) @a".to_owned(),
            ranges: vec![lines(0, 3)],
        }]
    );
}

#[test]
fn syntax_captures_gives_the_host_the_ranges_it_is_given_and_bounds_them() {
    let mut host = editor_host();
    let mut editor = host_with_text();
    run_on(
        &mut host,
        &mut editor,
        r#"(syntax-captures (open-pane) "rust" "q"
             #:ranges (list (hashmap (make-default-comparator) 'start-line 0 'end-line 1)
                            (hashmap (make-default-comparator) 'end-line 3 'start-line 2)))"#,
    );
    run_on(
        &mut host,
        &mut editor,
        r#"(syntax-captures (open-pane) "rust" "q" #:ranges '())"#,
    );
    let ranges: Vec<_> = editor
        .reads
        .borrow()
        .iter()
        .map(|call| match call {
            Call::SyntaxCaptures { ranges, .. } => ranges.clone(),
            other => panic!("{other:?} is no query"),
        })
        .collect();
    assert_eq!(ranges, [vec![lines(0, 1), lines(2, 3)], vec![]]);
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(syntax-captures (open-pane) "rust" "q"
                 #:ranges (list (hashmap (make-default-comparator) 'start-line 0 'end-line 9)))"#
        ),
        "#:ranges: range 0..9 out of bounds for a 3-line buffer"
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(syntax-captures (open-pane) "rust" "q" #:ranges "x")"#
        ),
        r#"#:ranges: expected a proper list "x""#
    );
    assert_eq!(editor.reads.borrow().len(), 2);
}

#[test]
fn parsed_text_captures_asks_the_host_for_the_text_the_value_names() {
    let mut host = editor_host();
    let mut editor = host_with_text();
    holds_on(
        &mut host,
        &mut editor,
        &format!(r#"(equal? (parsed-text-captures (parsed-text) "rust" "q") {CANNED_LIST})"#),
    );
    assert_eq!(
        *editor.reads.borrow(),
        [Call::ParsedTextCaptures {
            parsed: hume_core::HostToken::from_script(9),
            language: "rust".to_owned(),
            query: "q".to_owned(),
        }]
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(parsed-text-captures "text" "rust" "q")"#
        ),
        r#"parsed: expected a parsed text "text""#
    );
}

#[test]
fn fold_start_asks_the_host_about_the_line_in_the_pane() {
    let mut host = editor_host();
    let mut editor = host_with_text();
    editor.folds = vec![ContentLine::new(1)];
    holds_on(&mut host, &mut editor, "(fold-start? (open-pane) 1)");
    holds_on(&mut host, &mut editor, "(not (fold-start? (open-pane) 0))");
    assert_eq!(
        *editor.reads.borrow(),
        [
            Call::FoldStart {
                pane: editor.pane(),
                line: ContentLine::new(1),
            },
            Call::FoldStart {
                pane: editor.pane(),
                line: ContentLine::new(0),
            },
        ]
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(fold-start? (open-pane) 3)"),
        "line 3 is out of range (buffer has 3 content lines)"
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(fold-start? (open-pane) -1)"),
        "line: expected a non-negative exact integer -1"
    );
}

/// A relative grammar path is taken against the editor's working directory.
#[test]
fn register_grammar_takes_relative_paths_against_the_editors_working_directory() {
    let mut editor = RecordingHost::new();
    let effects = init_effects(
        &mut editor,
        r#"(register-grammar! "g" "g/lib.so" "tree_sitter_g" "g/highlights.scm"
                              #:injections "g/injections.scm")"#,
    );
    let [effect] = effects.as_slice() else {
        panic!("one registration: {effects:?}");
    };
    let cwd = std::env::current_dir().expect("the test process has a working directory");
    assert_eq!(
        registered(effect),
        GrammarFiles {
            name: "g".to_owned(),
            library: cwd.join("g").join("lib.so"),
            symbol: "tree_sitter_g".to_owned(),
            highlights: cwd.join("g").join("highlights.scm"),
            queries: vec![(
                OptionalQuery::Injections,
                cwd.join("g").join("injections.scm")
            )],
        }
    );
}

/// A registration ranks by the code that makes it: a plugin body's is the
/// plugin's.
#[test]
fn a_plugin_bodys_language_configuration_and_grammar_carry_the_plugins_origin() {
    let files = Files::new();
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let ran = host.eval(
        "test",
        &in_body(&format!(
            r#"(configure-language! "go" #:language-id "golang")
               (register-grammar! {})"#,
            files.args("")
        )),
        1000,
        &mut editor,
    );
    ran.outcome.expect("the body runs");
    let origins: Vec<ConfigOrigin> = ran
        .effects
        .iter()
        .map(|effect| match effect {
            Effect::LanguageReg(PendingLanguageReg::Configure { origin, .. }) => *origin,
            Effect::LanguageReg(PendingLanguageReg::Grammar(reg)) => reg.origin,
            other => panic!("{other:?} is no configuration or grammar"),
        })
        .collect();
    assert_eq!(origins, [ConfigOrigin::Plugin; 2]);
}
