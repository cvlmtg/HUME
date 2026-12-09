use hume_platform::version;

use super::editor;
use super::fs::FS_NAMES;
use super::*;
use crate::scheme_host::libraries::{NativeLibrary, SourceLibrary, SourceText};

const PLATFORM_NAMES: &[&str] = &[
    "platform-os",
    "platform-arch",
    "hume-version",
    "hume-version>=?",
];

const PROCESS_NAMES: &[&str] = &[
    "run-capture!",
    "spawn-async!",
    "cancel-async!",
    "run-inline-output!",
    "find-program",
    "path-programs",
];

const TEXT_NAMES: &[&str] = &[
    "regex",
    "string-matches",
    "split-words",
    "string-common-prefix",
    "string-fit",
    "string-width",
    "diff-lines",
    "diff-words",
    "json-parse",
    "json-ref",
    "json-contains?",
    "json-ref-or",
    "json-list",
    "json-array?",
    "json-object?",
];

/// A host whose interaction environment imports `(hume platform)` and
/// `(hume text)`.
fn libraries_host() -> SchemeHost {
    let (mut host, _) = host();
    host.eval(
        "import",
        "(import (hume platform) (hume text))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the libraries import");
    host
}

/// The names scripts are expected to import from the library `name`.
fn expected_names(name: &[&str]) -> Vec<&'static str> {
    match name {
        ["hume", "fs"] => FS_NAMES.to_vec(),
        ["hume", "platform"] => PLATFORM_NAMES.to_vec(),
        ["hume", "process"] => PROCESS_NAMES.to_vec(),
        ["hume", "text"] => TEXT_NAMES.to_vec(),
        ["hume", "editor"] => editor::names(),
        other => panic!("no names are expected of {other:?}"),
    }
}

/// The libraries whose declarations are compiled into HUME.
fn embedded_libraries() -> impl Iterator<Item = &'static HumeLibrary> {
    LIBRARIES
        .iter()
        .filter(|library| library.runtime_file().is_none())
}

#[test]
fn each_library_compiled_into_hume_exports_the_names_of_its_procedures() {
    for library in embedded_libraries() {
        assert_eq!(
            sorted(library.exported_names()),
            sorted(expected_names(library.name())),
            "{:?}",
            library.name()
        );
    }
}

#[test]
fn every_exported_name_of_a_library_compiled_into_hume_imports() {
    let (mut host, _) = host();
    for library in embedded_libraries() {
        let source = format!(
            "(import (only ({}) {}))",
            library.name().join(" "),
            expected_names(library.name()).join(" ")
        );
        host.eval("import", &source, 1000, &mut NullHost)
            .outcome
            .unwrap_or_else(|halted| panic!("{source} halts: {halted:?}"));
    }
}

fn shown(_: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Fixnum(1))
}

fn hidden(_: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Fixnum(2))
}

/// A library with one exported native, one private native and a procedure
/// of its own that calls the private one.
static PROBE: &[HumeLibrary] = &[HumeLibrary::Both {
    natives: NativeLibrary {
        name: &["hume", "%probe"],
        exported: &[&[Native::<ScriptEmbedding>::new(
            "shown",
            Arity::Exactly(0),
            shown,
        )]],
        private: &[&[Native::<ScriptEmbedding>::new(
            "hidden",
            Arity::Exactly(0),
            hidden,
        )]],
    },
    source: SourceLibrary {
        name: &["hume", "probe"],
        scheme_exports: &["hidden-result"],
        text: SourceText::Embedded(
            "(import (scheme base))
               (begin (define (hidden-result) (hidden)))",
        ),
    },
}];

#[test]
fn a_private_native_is_called_by_the_source_library_and_not_imported_from_it() {
    let mut host = SchemeHost::with_libraries(TestClock::new(), &Dirs::none(), PROBE);
    host.eval(
        "import",
        "(import (only (hume probe) shown hidden-result))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the exported names import");
    assert_eq!(fixnum(&mut host, "(+ (shown) (hidden-result))"), 3);
    let Halted::Error(report) = halted(&mut host, "(import (only (hume probe) hidden))") else {
        panic!("a private native is not exported");
    };
    assert!(report.contains("hidden"), "{report}");
}

#[test]
fn print_and_resolve_plugin_path_are_provided_by_no_library() {
    let (mut host, _) = host();
    for name in ["print!", "resolve-plugin-path"] {
        assert!(!host.layers.exports(name), "{name}");
        for library in LIBRARIES {
            let source = format!("(import (only ({}) {name}))", library.name().join(" "));
            assert!(
                matches!(halted(&mut host, &source), Halted::Error(_)),
                "{source}"
            );
        }
    }
}

#[test]
fn the_os_and_the_architecture_are_the_symbols_rust_spells() {
    let mut host = libraries_host();
    holds(
        &mut host,
        &format!(
            "(and (eq? (platform-os) '{}) (eq? (platform-arch) '{}))",
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    );
}

#[test]
fn the_version_is_a_hashmap_of_the_running_editor() {
    let mut host = libraries_host();
    let commit = version::COMMIT.map_or("#f".to_owned(), |sha| format!("{sha:?}"));
    holds(
        &mut host,
        &format!(
            "(let ((v (hume-version)))
               (and (= (hashmap-ref v 'major) {})
                    (= (hashmap-ref v 'minor) {})
                    (= (hashmap-ref v 'patch) {})
                    (equal? (hashmap-ref v 'commit) {commit})))",
            version::MAJOR,
            version::MINOR,
            version::PATCH
        ),
    );
}

/// The running version with its last non-zero component lowered by one,
/// and with its patch raised by one.
fn neighbours() -> ([u32; 3], [u32; 3]) {
    let running = [version::MAJOR, version::MINOR, version::PATCH];
    let mut lower = running;
    let last = lower
        .iter()
        .rposition(|&n| n > 0)
        .expect("the running version is above 0.0.0");
    lower[last] -= 1;
    let mut higher = running;
    higher[2] += 1;
    (lower, higher)
}

#[test]
fn a_version_comparison_matches_the_platform_for_lower_equal_and_higher() {
    let mut host = libraries_host();
    let (lower, higher) = neighbours();
    let call =
        |[major, minor, patch]: [u32; 3]| format!("(hume-version>=? {major} {minor} {patch})");
    holds(
        &mut host,
        &call([version::MAJOR, version::MINOR, version::PATCH]),
    );
    holds(&mut host, &call(lower));
    holds(&mut host, &format!("(not {})", call(higher)));
}

#[test]
fn a_version_component_no_version_has_is_refused() {
    let mut host = libraries_host();
    assert_eq!(
        refusal(&mut host, "(hume-version>=? -1 0 0)"),
        "major: expected a non-negative exact integer -1"
    );
    assert_eq!(
        refusal(&mut host, "(hume-version>=? 0 4294967296 0)"),
        "4294967296 is out of range"
    );
}

#[test]
fn matches_are_char_offsets_that_widen_to_whole_clusters() {
    let mut host = libraries_host();
    for source in [
        r#"(equal? (string-matches "abbcb" (regex "b+")) '((1 . 3) (4 . 5)))"#,
        "(equal? (string-matches \"\u{e9}#fff \u{1f600}#000\" (regex \"#[0-9a-f]+\")) '((1 . 5) (7 . 11)))",
        "(equal? (string-matches \"ae\u{301}b\" (regex \"\u{301}\")) '((1 . 3)))",
        r#"(null? (string-matches "abc" (regex "z")))"#,
    ] {
        holds(&mut host, source);
    }
}

#[test]
fn an_empty_pattern_and_a_non_regex_are_refused() {
    let mut host = libraries_host();
    assert_eq!(
        refusal(&mut host, r#"(regex "")"#),
        r#""" is not a valid search pattern"#
    );
    assert_eq!(
        refusal(&mut host, r#"(string-matches "ab" "ab")"#),
        r#"re: expected a regex "ab""#
    );
}

#[test]
fn words_split_by_the_motions_classification() {
    let mut host = libraries_host();
    for source in [
        r#"(equal? (split-words "hello, world!" "") '("hello" "world"))"#,
        r#"(equal? (split-words "foo-bar baz" "-") '("foo-bar" "baz"))"#,
        "(equal? (split-words \"l\u{2019}\u{e9}l\u{e9}ment\" \"\") '(\"l\" \"\u{e9}l\u{e9}ment\"))",
        r#"(null? (split-words "" ""))"#,
    ] {
        holds(&mut host, source);
    }
    assert!(
        refusal(&mut host, "(split-words \"foo\" \"\u{c}\")")
            .starts_with("word-chars: cannot contain whitespace"),
    );
}

#[test]
fn the_common_prefix_keeps_a_combining_mark_whole() {
    let mut host = libraries_host();
    for source in [
        r#"(string=? (string-common-prefix '("my dir/a" "my dir/b" "my docs/")) "my d")"#,
        "(string=? (string-common-prefix '(\"ae\u{301}\" \"ae\u{300}\")) \"a\")",
        "(string=? (string-common-prefix '(\"e\u{301}x\" \"e\u{301}y\")) \"e\u{301}\")",
        r#"(string=? (string-common-prefix '()) "")"#,
    ] {
        holds(&mut host, source);
    }
}

#[test]
fn an_improper_list_is_refused_where_a_list_of_strings_is_read() {
    let mut host = libraries_host();
    assert_eq!(
        refusal(&mut host, r#"(string-common-prefix '("a" . "b"))"#),
        r#"strings: expected a proper list ("a" . "b")"#
    );
}

#[test]
fn widths_count_terminal_cells() {
    let mut host = libraries_host();
    for source in [
        r#"(= (string-width "abc") 3)"#,
        "(= (string-width \"\u{65e5}\") 2)",
        "(= (string-width \"e\u{301}\") 1)",
        "(= (string-width \"a\u{1}\") 4)",
    ] {
        holds(&mut host, source);
    }
}

#[test]
fn a_string_is_fitted_at_the_named_end_and_a_bad_end_is_refused() {
    let mut host = libraries_host();
    for source in [
        r#"(string=? (string-fit "src/editor/picker.rs" 10 'head) "…picker.rs")"#,
        r#"(string=? (string-fit "src/editor/picker.rs" 10 'tail) "src/edito…")"#,
        r#"(string=? (string-fit "abcdef" 6 'head) "abcdef")"#,
    ] {
        holds(&mut host, source);
    }
    assert_eq!(
        refusal(&mut host, r#"(string-fit "abc" 2 'middle)"#),
        "side: expected 'head or 'tail middle"
    );
}

#[test]
fn a_line_diff_is_a_hashmap_of_hunks_with_hand_counted_lines() {
    let mut host = libraries_host();
    holds(
        &mut host,
        r#"(let* ((result (diff-lines "a\nlet x = 1;\nc\n" "a\nlet y = 1;\nc\n"))
                  (hunks (hashmap-ref result 'hunks))
                  (hunk (car hunks)))
             (and (hashmap? result)
                  (= (length hunks) 1)
                  (= (hashmap-ref hunk 'old-start-line) 1)
                  (= (hashmap-ref hunk 'old-end-line) 2)
                  (= (hashmap-ref hunk 'new-start-line) 1)
                  (= (hashmap-ref hunk 'new-end-line) 2)
                  (equal? (hashmap-ref hunk 'old-lines) '("let x = 1;"))
                  (equal? (hashmap-ref hunk 'new-lines) '("let y = 1;"))
                  (let* ((words (hashmap-ref hunk 'words))
                         (old-span (car (hashmap-ref words 'old)))
                         (new-span (car (hashmap-ref words 'new))))
                    (and (= (length (hashmap-ref words 'old)) 1)
                         (= (length (hashmap-ref words 'new)) 1)
                         (= (hashmap-ref old-span 'line) 1)
                         (= (hashmap-ref old-span 'start-char-col) 4)
                         (= (hashmap-ref old-span 'end-char-col) 5)
                         (= (hashmap-ref new-span 'start-char) 6)
                         (= (hashmap-ref new-span 'end-char) 7)))))"#,
    );
}

#[test]
fn a_word_diff_lists_the_changed_words_with_char_offsets_and_texts() {
    let mut host = libraries_host();
    holds(
        &mut host,
        r#"(let* ((hunks (hashmap-ref (diff-words "a b c" "a x c") 'hunks))
                  (hunk (car hunks)))
             (and (= (length hunks) 1)
                  (= (hashmap-ref hunk 'old-start-char) 2)
                  (= (hashmap-ref hunk 'old-end-char) 3)
                  (= (hashmap-ref hunk 'new-start-char) 2)
                  (= (hashmap-ref hunk 'new-end-char) 3)
                  (string=? (hashmap-ref hunk 'old-text) "b")
                  (string=? (hashmap-ref hunk 'new-text) "x")))"#,
    );
    holds(
        &mut host,
        r#"(let ((hunk (car (hashmap-ref (diff-words "a c" "a b c") 'hunks))))
             (and (= (hashmap-ref hunk 'old-start-char) 2)
                  (= (hashmap-ref hunk 'old-end-char) 2)
                  (= (hashmap-ref hunk 'new-end-char) 4)
                  (string=? (hashmap-ref hunk 'old-text) "")
                  (string=? (hashmap-ref hunk 'new-text) "b ")))"#,
    );
    // A pure deletion: the new side is empty.
    holds(
        &mut host,
        r#"(let ((hunk (car (hashmap-ref (diff-words "a big c" "a c") 'hunks))))
             (and (= (hashmap-ref hunk 'old-start-char) 2)
                  (= (hashmap-ref hunk 'old-end-char) 6)
                  (= (hashmap-ref hunk 'new-start-char) 2)
                  (= (hashmap-ref hunk 'new-end-char) 2)
                  (string=? (hashmap-ref hunk 'old-text) "big ")
                  (string=? (hashmap-ref hunk 'new-text) "")))"#,
    );
    holds(
        &mut host,
        r#"(null? (hashmap-ref (diff-words "a b" "a b") 'hunks))"#,
    );
}

#[test]
fn json_null_is_the_symbol_null_wherever_a_value_crosses() {
    let mut host = libraries_host();
    for source in [
        r#"(eq? (json-parse "null") 'null)"#,
        r#"(eq? (json-ref (json-parse "{\"a\":null}") "a") 'null)"#,
        r#"(eq? (car (json-list (json-parse "[null]"))) 'null)"#,
        r#"(json-contains? (json-parse "{\"a\":null}") "a")"#,
        r#"(eq? (json-ref-or (json-parse "{\"a\":null}") 'd "a") 'd)"#,
    ] {
        holds(&mut host, source);
    }
}

#[test]
fn json_navigation_reads_scalars_and_hands_out_handles_for_containers() {
    let mut host = libraries_host();
    for source in [
        r#"(= (json-ref (json-parse "{\"a\":1}") 'a) 1)"#,
        r#"(json-object? (json-ref (json-parse "{\"a\":{\"b\":2}}") "a"))"#,
        r#"(= (json-ref (json-parse "{\"a\":[10,20]}") "a" 1) 20)"#,
        r#"(json-array? (json-parse "[1]"))"#,
        r#"(not (json-object? (json-parse "[1]")))"#,
        "(not (json-array? 5))",
        r#"(not (json-object? "x"))"#,
        r#"(= (json-ref-or (json-parse "{\"a\":1}") 0 "a") 1)"#,
        r#"(= (json-ref-or (json-parse "{\"a\":1}") 0 "z") 0)"#,
        // The default also stands for an index past the end and for a key
        // asked of an array.
        r#"(= (json-ref-or (json-parse "{\"a\":[1,2]}") 9 "a" 5) 9)"#,
        r#"(= (json-ref-or (json-parse "{\"a\":[1,2]}") 9 "a" "b") 9)"#,
        // Two handles are equal when their JSON is.
        r#"(equal? (json-parse "{\"x\":1}") (json-parse "{\"x\":1}"))"#,
        r#"(not (equal? (json-parse "{\"x\":1}") (json-parse "{\"x\":2}")))"#,
        r#"(not (json-contains? (json-parse "{\"a\":1}") "z"))"#,
        r#"(let ((items (json-list (json-parse "[1,{}]"))))
             (and (= (car items) 1) (json-object? (cadr items))))"#,
    ] {
        holds(&mut host, source);
    }
}

#[test]
fn json_errors_name_the_path_the_segment_and_the_handle() {
    let mut host = libraries_host();
    let missing = refusal(&mut host, r#"(json-ref (json-parse "{\"a\":{}}") 'a 'z)"#);
    assert!(
        missing.contains("\"z\"") && missing.contains("$.a"),
        "{missing}"
    );
    for segment in ["-1", "1.5"] {
        let line = refusal(
            &mut host,
            &format!(r#"(json-ref (json-parse "[1]") {segment})"#),
        );
        assert!(
            line.starts_with("path segment: expected a string or symbol key or a non-negative exact integer index"),
            "{line}"
        );
    }
    assert_eq!(
        refusal(
            &mut host,
            r#"(json-ref (json-parse "{\"items\":[1]}") "items" 5)"#
        ),
        "index 5 out of range (length 1) at $.items"
    );
    assert_eq!(
        refusal(
            &mut host,
            r#"(json-ref (json-parse "{\"a\":[1,2]}") "a" "b")"#
        ),
        "expected an object to look up \"b\" at $.a, found an array"
    );
    assert!(
        refusal(&mut host, "(json-ref-or 5 'd \"a\")").starts_with("j: expected a JSON handle")
    );
    assert!(refusal(&mut host, r#"(json-parse "{")"#).contains("EOF"));
    assert!(
        refusal(&mut host, r#"(json-list (json-parse "{}"))"#).starts_with("expected a JSON array")
    );
}

#[test]
fn two_regexes_of_one_pattern_are_equal_and_print_their_pattern() {
    let mut host = libraries_host();
    holds(&mut host, r#"(equal? (regex "a+") (regex "a+"))"#);
    holds(&mut host, r#"(not (equal? (regex "a+") (regex "b")))"#);
    let printed = string_or_false(
        &mut host,
        r#"(let ((port (open-output-string)))
             (write (regex "a+") port)
             (get-output-string port))"#,
    )
    .expect("a string");
    insta::assert_snapshot!(printed, @r#"#<regex "a+">"#);
}
