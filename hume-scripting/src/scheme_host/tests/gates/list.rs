//! One well-formed call of every name a HUME library exports that
//! `builtins::gates` names, as a plugin writes it.

/// `(name, call)`.
pub(super) const CALLS: &[(&str, &str)] = &[
    ("log!", "(log! 'info \"gate\")"),
    ("command-exists?", "(command-exists? \"gate\")"),
    ("data-dir", "(data-dir)"),
    ("runtime-dir", "(runtime-dir)"),
    ("home-dir", "(home-dir)"),
    ("cwd", "(cwd)"),
    ("set-cwd!", "(set-cwd! \".\")"),
    ("path-join", "(path-join \"a\" \"b\")"),
    ("path->display", "(path->display \"a\")"),
    ("safe-path-segment?", "(safe-path-segment? \"a\")"),
    ("replace-dir!", "(replace-dir! \"gate-src\" \"gate-dest\")"),
    ("first-path-outside", "(first-path-outside \".\" '(\"a\"))"),
    ("path-entries", "(path-entries \".\" \"\")"),
    ("try-lock-file!", "(try-lock-file! \"gate-lock\")"),
    ("unlock-file!", "(unlock-file! \"gate-lock\")"),
    ("remove-dir!", "(remove-dir! \"gate-gone\")"),
    ("stems-with-suffix", "(stems-with-suffix \".\" \".scm\")"),
    ("data-file-names", "(data-file-names \"gate\")"),
    ("data-file", "(data-file \"gate\" \"name\")"),
    ("hume-version", "(hume-version)"),
    ("hume-version>=?", "(hume-version>=? 0 0 0)"),
    (
        "run-capture!",
        "(run-capture! \"gate-no-such-program\" '())",
    ),
    (
        "spawn-async!",
        "(spawn-async! \"gate-no-such-program\" '() (lambda (result) result))",
    ),
    (
        "cancel-async!",
        "(cancel-async! (spawn-async! \"gate-no-such-program\" '() (lambda (result) result)))",
    ),
    (
        "run-inline-output!",
        "(run-inline-output! \"gate-no-such-program\" '())",
    ),
    ("find-program", "(find-program \"gate-no-such-program\")"),
    (
        "path-programs",
        "(path-programs \"\" '() (lambda (names done) done))",
    ),
    ("regex", "(regex \"a\")"),
    ("string-matches", "(string-matches \"abc\" (regex \"b\"))"),
    ("split-words", "(split-words \"a b\" \"\")"),
    (
        "string-common-prefix",
        "(string-common-prefix '(\"ab\" \"ac\"))",
    ),
    ("string-width", "(string-width \"ab\")"),
    ("string-fit", "(string-fit \"abc\" 2 'tail)"),
    ("diff-lines", "(diff-lines \"a\\n\" \"b\\n\")"),
    ("diff-words", "(diff-words \"a b\" \"a c\")"),
    ("json-parse", "(json-parse \"{\\\"a\\\": 1}\")"),
    (
        "json-ref",
        "(json-ref (json-parse \"{\\\"a\\\": 1}\") \"a\")",
    ),
    (
        "json-contains?",
        "(json-contains? (json-parse \"{\\\"a\\\": 1}\") \"a\")",
    ),
    (
        "json-ref-or",
        "(json-ref-or (json-parse \"{\\\"a\\\": 1}\") 0 \"b\")",
    ),
    ("json-list", "(json-list (json-parse \"[1]\"))"),
    ("json-array?", "(json-array? 1)"),
    ("json-object?", "(json-object? 1)"),
];
