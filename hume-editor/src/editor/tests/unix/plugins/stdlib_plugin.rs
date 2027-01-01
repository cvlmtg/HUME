//! core:stdlib: real shipped plugin.

use super::*;
use hume_scripting::{Effect, PluginStatus, SchemeHost};

// ── core:stdlib — real shipped plugin ─────────────────────────────────────────

const STDLIB_MANIFEST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../runtime/plugins/core/stdlib/manifest.scm"
));

const STDLIB_FILES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../runtime/plugins/core/stdlib/files.scm"
));

/// Evaluates `source` in `host` in init mode, against `ed`.
fn eval(ed: &mut Editor, host: &mut SchemeHost, source: &str) -> Result<Vec<Effect>, String> {
    let mut ih = init_host!(ed);
    host.eval_source(source, &mut ih)
}

/// A Scheme `(check name got want)` raising `name` and `got` unless `got`
/// equals `want`.
const SCHEME_CHECK: &str = r#"
(define (check name got want)
  (unless (equal? got want)
    (let ([port (open-output-string)])
      (write got port)
      (error (string-append name ": got " (get-output-string port))))))
"#;

/// Stage the real shipped `core:stdlib` plugin, manifest and both entries, into
/// an isolated runtime directory and eagerly load both entries via a real
/// `init.scm`, returning everything the caller needs kept alive plus the host
/// for further inspection or `eval_source`.
fn setup_stdlib_editor() -> (Editor, SchemeHost, RuntimeDirs, tempfile::TempDir) {
    let guard = RuntimeDirs::new();
    write_core_plugin(&guard, "stdlib", STDLIB_PLUGIN);
    let plugin_dir = guard.runtime.path().join("plugins/core/stdlib");
    std::fs::write(plugin_dir.join("manifest.scm"), STDLIB_MANIFEST).unwrap();
    std::fs::write(plugin_dir.join("files.scm"), STDLIB_FILES).unwrap();

    let init_dir = tempfile::tempdir().unwrap();
    let init_path = init_dir.path().join("init.scm");
    std::fs::write(&init_path, "(load-plugin! \"core:stdlib\")").unwrap();

    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = guard.dirs();
    let mut host = new_host(&ed);
    {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("eval_init must succeed loading core:stdlib");
    activate_entry_on(&mut ed, &mut host, "core:stdlib", None);
    activate_entry_on(&mut ed, &mut host, "core:stdlib", Some("files.scm"));

    (ed, host, guard, init_dir)
}

#[test]
fn core_stdlib_network_path_is_any_path_that_starts_with_two_slashes() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    for (path, network) in [
        (r"//host/share", true),
        (r"\\\\host\\share", true),
        (r"/\\host/share", true),
        (r"\\/host/share", true),
        (r"//", true),
        (r"/host//share", false),
        (r"a//b", false),
        (r"C:\\a", false),
        (r"/", false),
        (r"", false),
    ] {
        let wanted = if network { "#t" } else { "#f" };
        eval(
            &mut ed,
            &mut host,
            &format!(
                "{SCHEME_CHECK}(check \"network-path?\" \
                 (call! \"stdlib/network-path?\" \"{path}\") {wanted})"
            ),
        )
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
}

#[test]
fn core_stdlib_resolve_path_reads_a_path_from_a_folder_and_never_a_network_one() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    for (text, folder, wanted) in [
        ("a/b", "\"/w\"", "\"/w/a/b\""),
        ("/a", "\"/w\"", "\"/a\""),
        ("/a", "#f", "\"/a\""),
        ("a/b", "#f", "#f"),
        ("//host/a", "\"/w\"", "#f"),
        ("//host/a", "#f", "#f"),
        (r"\\\\host\\a", "\"/w\"", "#f"),
    ] {
        eval(
            &mut ed,
            &mut host,
            &format!(
                "{SCHEME_CHECK}(check \"resolve-path\" \
                 (call! \"stdlib/resolve-path\" \"{text}\" {folder}) {wanted})"
            ),
        )
        .unwrap_or_else(|e| panic!("{text} from {folder}: {e}"));
    }
}

#[test]
fn core_stdlib_url_is_a_mail_or_phone_link_or_a_scheme_before_two_slashes() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    for (text, url) in [
        ("https://a.io/b", true),
        ("HTTPS://a.io", true),
        ("MAILTO:me@a.io", true),
        ("tel:+39123", true),
        ("TEL:1", true),
        ("file:///tmp/x", true),
        ("git+ssh://a.io", true),
        ("links.scm:12", false),
        ("ms-msdt:x", false),
        ("C:/x", false),
        ("c://x", false),
        ("https:", false),
        ("https://", false),
        ("mailto:", false),
        ("tel:", false),
        ("hotel:5", false),
        ("//a.io/b", false),
        ("see https://a.io", false),
        ("https://a.io b", false),
    ] {
        let wanted = if url { "#t" } else { "#f" };
        eval(
            &mut ed,
            &mut host,
            &format!("{SCHEME_CHECK}(check \"url?\" (call! \"stdlib/url?\" \"{text}\") {wanted})"),
        )
        .unwrap_or_else(|e| panic!("{text}: {e}"));
    }
}

#[test]
fn core_stdlib_url_at_is_the_span_of_the_url_around_a_column() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    for (col, wanted) in [
        (4, "#f"),
        (5, "'(5 . 17)"),
        (16, "'(5 . 17)"),
        (17, "#f"),
        (21, "#f"),
    ] {
        eval(
            &mut ed,
            &mut host,
            &format!(
                "{SCHEME_CHECK}(check \"url-at\" \
                 (call! \"stdlib/url-at\" \"see (https://a.io), a.c:12\" {col}) {wanted})"
            ),
        )
        .unwrap_or_else(|e| panic!("{col}: {e}"));
    }
}

#[test]
fn core_stdlib_url_at_finds_a_phone_link_only_at_the_start_of_a_word() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    for (line, wanted) in [("(tel:+39123)", "'(1 . 11)"), ("hotel:512345", "#f")] {
        eval(
            &mut ed,
            &mut host,
            &format!(
                "{SCHEME_CHECK}(check \"url-at\" (call! \"stdlib/url-at\" \"{line}\" 8) {wanted})"
            ),
        )
        .unwrap_or_else(|e| panic!("{line}: {e}"));
    }
}

#[test]
fn core_stdlib_path_kind_is_a_regular_file_or_a_folder() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let tmp = tempfile::tempdir().unwrap();
    write_empty_files(tmp.path(), &["folder/file"]);
    let folder = tmp.path().join("folder").display().to_string();
    for (path, wanted) in [
        (format!("{folder}/file"), "'file"),
        (format!("{folder}/missing"), "#f"),
        (folder, "'folder"),
        ("/dev/null".to_owned(), "#f"),
    ] {
        eval(
            &mut ed,
            &mut host,
            &format!(
                "{SCHEME_CHECK}(check \"path-kind\" \
                 (call! \"stdlib/path-kind\" \"{path}\") {wanted})"
            ),
        )
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
}

#[test]
fn core_stdlib_split_fragment_cuts_at_the_first_hash() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    for (link, wanted) in [
        ("a.md#part", "'(\"a.md\" . \"part\")"),
        ("a.md#b#c", "'(\"a.md\" . \"b#c\")"),
        ("a.md#", "'(\"a.md\" . \"\")"),
        ("#part", "'(\"\" . \"part\")"),
        ("a.md", "'(\"a.md\" . #f)"),
    ] {
        eval(
            &mut ed,
            &mut host,
            &format!(
                "{SCHEME_CHECK}(check \"split-fragment\" \
                 (call! \"stdlib/split-fragment\" \"{link}\") {wanted})"
            ),
        )
        .unwrap_or_else(|e| panic!("{link}: {e}"));
    }
}

/// Both entries of the shipped `core:stdlib` plugin must load eagerly and
/// reach `Loaded`.
#[test]
fn core_stdlib_plugin_loads_eagerly() {
    use hume_scripting::attribution::{EntryFile, EntryId, PluginId};

    let (_ed, host, _guard, _init_dir) = setup_stdlib_editor();

    let id = PluginId::parse("core:stdlib").expect("valid plugin name");
    assert_eq!(
        host.plugin_status(&EntryId::main(id.clone())),
        Some(PluginStatus::Loaded),
        "core:stdlib must be Loaded after eager load-plugin!"
    );
    assert_eq!(
        host.plugin_status(&EntryId::new(id, EntryFile::parse("files.scm").unwrap())),
        Some(PluginStatus::Loaded),
        "core:stdlib's files.scm entry must be Loaded after its inline activation"
    );
}

/// The `core:stdlib` selection-query commands must compute the expected
/// results on literal selection-list arguments via `call!`, and pass `#f`
/// straight through untouched: the same cross-plugin surface
/// `core:vim-keybind` uses for its conditional `C` binding.
///
/// Each assertion compares against a hand-written literal, independent
/// of the implementation. If any command computes the wrong result, its `unless`
/// fires `(error ...)`, which propagates as an `Err`, caught by the assert
/// below, failing the test with the offending assertion name.
///
/// `stdlib`'s selection-list helpers (`primary-selection`, `single-selection?`,
/// `all-single-char?`, `cursor-char-offset`) are `call!`-reachable public
/// commands that pass `#f` through.
#[test]
fn core_stdlib_selection_commands() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let assertions = r#"
(unless (equal? (call! "stdlib/all-single-char?" #f) #f) (error "all-single-char? #f passthrough"))
(unless (equal? (call! "stdlib/single-selection?" #f) #f) (error "single-selection? #f passthrough"))
(unless (equal? (call! "stdlib/cursor-char-offset" #f) #f) (error "cursor-char-offset #f passthrough"))
(unless (equal? (call! "stdlib/primary-selection" #f) #f) (error "primary-selection #f passthrough"))

(unless (equal? (call! "stdlib/single-selection?" (list (list 0 1 0 2 #t))) #t)
  (error "single-selection? true"))
(unless (equal? (call! "stdlib/single-selection?" (list (list 0 1 0 2 #t) (list 2 3 2 4 #f))) #f)
  (error "single-selection? false"))

(unless (equal? (call! "stdlib/all-single-char?" (list (list 2 2 2 3 #t) (list 5 5 5 6 #f))) #t)
  (error "all-single-char? true"))
(unless (equal? (call! "stdlib/all-single-char?" (list (list 2 3 2 4 #t))) #f)
  (error "all-single-char? false"))
(unless (equal? (call! "stdlib/all-single-char?" (list (list 2 2 2 3 #f) (list 5 6 5 7 #t))) #f)
  (error "all-single-char? false when only a later selection is wide"))

(unless (equal? (call! "stdlib/cursor-char-offset" (list (list 0 0 0 1 #f) (list 7 4 4 8 #t))) 4)
  (error "cursor-char-offset picks the primary's head"))

(unless (equal? (call! "stdlib/primary-selection" (list (list 0 0 0 1 #f) (list 7 4 4 8 #t) (list 1 1 1 2 #f))) (list 7 4 4 8 #t))
  (error "primary-selection picks the flagged selection out of a list"))
(unless (equal? (call! "stdlib/primary-selection" (list (list 0 0 0 1 #f) (list 1 1 1 2 #f))) #f)
  (error "primary-selection #f when no selection is flagged"))
"#;

    let result = eval(&mut ed, &mut host, assertions);
    assert!(
        result.is_ok(),
        "stdlib selection command assertions must all pass: {result:?}"
    );
}

/// The `core:stdlib` config-validation commands (`stdlib/config-boolean`,
/// `stdlib/config-string`, `stdlib/config-enum`, `stdlib/config-integer`,
/// `stdlib/config-list`) must resolve a present key, fall back to the given
/// default when the key is absent, and raise an error naming both the given
/// plugin and the offending key when the resolved value fails its
/// type/membership/range check.
///
/// Each wrong-type/wrong-value case is wrapped in `guard`, which
/// checks the caught error's text via `string-contains`/`error-text` and,
/// if it doesn't name what's expected, raises a new `(error ...)` saying so.
#[test]
fn core_stdlib_config_commands() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let assertions = r#"
(unless (equal? (call! "stdlib/config-boolean" "p" (hashmap (make-default-comparator) 'k #f) 'k #t) #f)
  (error "config-boolean: present key wins over default"))
(unless (equal? (call! "stdlib/config-boolean" "p" (hashmap (make-default-comparator)) 'k #t) #t)
  (error "config-boolean: absent key falls back to default"))
(guard (err (#t (unless (and (string-contains (error-text err) "p") (string-contains (error-text err) "'k"))
      (error (string-append "config-boolean: error must name plugin and key: " (error-text err))))))
  (begin
    (call! "stdlib/config-boolean" "p" (hashmap (make-default-comparator) 'k "not-a-bool") 'k #t)
    (error "config-boolean: expected a raise on a non-boolean value")))

(unless (equal? (call! "stdlib/config-string" "p" (hashmap (make-default-comparator) 'k "custom") 'k "default") "custom")
  (error "config-string: present key wins over default"))
(unless (equal? (call! "stdlib/config-string" "p" (hashmap (make-default-comparator)) 'k "default") "default")
  (error "config-string: absent key falls back to default"))
(guard (err (#t (unless (and (string-contains (error-text err) "p") (string-contains (error-text err) "'k"))
      (error (string-append "config-string: error must name plugin and key: " (error-text err))))))
  (begin
    (call! "stdlib/config-string" "p" (hashmap (make-default-comparator) 'k 'not-a-string) 'k "default")
    (error "config-string: expected a raise on a non-string value")))

(unless (equal? (call! "stdlib/config-enum" "p" (hashmap (make-default-comparator) 'k 'on) 'k 'smart '(on smart off)) 'on)
  (error "config-enum: present key wins over default"))
(unless (equal? (call! "stdlib/config-enum" "p" (hashmap (make-default-comparator)) 'k 'smart '(on smart off)) 'smart)
  (error "config-enum: absent key falls back to default"))
(guard (err (#t (unless (and (string-contains (error-text err) "p") (string-contains (error-text err) "'k"))
      (error (string-append "config-enum: error must name plugin and key: " (error-text err))))))
  (begin
    (call! "stdlib/config-enum" "p" (hashmap (make-default-comparator) 'k 'bogus) 'k 'smart '(on smart off))
    (error "config-enum: expected a raise on a disallowed value")))

(unless (equal? (call! "stdlib/config-integer" "p" (hashmap (make-default-comparator) 'k 5) 'k 1 0) 5)
  (error "config-integer: present key wins over default"))
(unless (equal? (call! "stdlib/config-integer" "p" (hashmap (make-default-comparator)) 'k 1 0) 1)
  (error "config-integer: absent key falls back to default"))
(guard (err (#t (unless (string-contains (error-text err) "minimum")
      (error (string-append "config-integer: error must name the minimum: " (error-text err))))))
  (begin
    (call! "stdlib/config-integer" "p" (hashmap (make-default-comparator) 'k -5) 'k 1 #f)
    (error "config-integer: expected a raise on a #f minimum")))
(guard (err (#t (unless (and (string-contains (error-text err) "p") (string-contains (error-text err) "'k"))
      (error (string-append "config-integer: error must name plugin and key: " (error-text err))))))
  (begin
    (call! "stdlib/config-integer" "p" (hashmap (make-default-comparator) 'k "not-an-int") 'k 1 0)
    (error "config-integer: expected a raise on a non-integer value")))
(guard (err (#t (unless (and (string-contains (error-text err) "p") (string-contains (error-text err) "'k"))
      (error (string-append "config-integer: error must name plugin and key: " (error-text err))))))
  (begin
    (call! "stdlib/config-integer" "p" (hashmap (make-default-comparator) 'k -1) 'k 1 0)
    (error "config-integer: expected a raise on a value below the minimum")))

(unless (equal? (call! "stdlib/config-list" "p" (hashmap (make-default-comparator) 'k (list "a" "b")) 'k '() ) (list "a" "b"))
  (error "config-list: present key wins over default"))
(unless (equal? (call! "stdlib/config-list" "p" (hashmap (make-default-comparator)) 'k (list "d")) (list "d"))
  (error "config-list: absent key falls back to default"))
(unless (equal? (call! "stdlib/config-list" "p" (hashmap (make-default-comparator) 'k '()) 'k (list "d")) '())
  (error "config-list: empty list accepted"))
(guard (err (#t (unless (and (string-contains (error-text err) "p") (string-contains (error-text err) "'k"))
      (error (string-append "config-list: error must name plugin and key: " (error-text err))))))
  (begin
    (call! "stdlib/config-list" "p" (hashmap (make-default-comparator) 'k "not-a-list") 'k '())
    (error "config-list: expected a raise on a non-list value")))
(guard (err (#t (unless (and (string-contains (error-text err) "p") (string-contains (error-text err) "'k"))
      (error (string-append "config-list: error must name plugin and key: " (error-text err))))))
  (begin
    (call! "stdlib/config-list" "p" (hashmap (make-default-comparator) 'k (list "a" 'not-a-string)) 'k '())
    (error "config-list: expected a raise on a non-string element")))
(guard (err (#t (unless (string-contains (error-text err) "must be a symbol")
      (error (string-append "config-value: error must ask for a symbol key: " (error-text err))))))
  (begin
    (call! "stdlib/config-boolean" "p" (hashmap (make-default-comparator)) "k" #t)
    (error "config-value: expected a raise on a string key")))
"#;

    let result = eval(&mut ed, &mut host, assertions);
    assert!(
        result.is_ok(),
        "stdlib config command assertions must all pass: {result:?}"
    );
}

/// `stdlib/list-subdirs` must return only subdirectory basenames, sorted,
/// filtering out a stray file that sits alongside them (e.g. `.DS_Store`),
/// which `core:plum`'s plugin walk must skip (see `injections_editor.rs`'s
/// `plum_installed_plugins_skips_a_stray_file_in_the_plugins_dir`).
///
/// The directory tree is built directly via `std::fs`, with the expected
/// sorted subdir list written out by hand.
#[test]
fn core_stdlib_list_subdirs_filters_stray_files() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let scan_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(scan_dir.path().join("beta")).unwrap();
    std::fs::create_dir_all(scan_dir.path().join("alpha")).unwrap();
    std::fs::write(scan_dir.path().join("stray.txt"), "not a dir").unwrap();
    let dir = script_path(scan_dir.path());

    let assertions = format!(
        r#"
(let ([got (call! "stdlib/list-subdirs" {dir})])
  (unless (equal? got (list "alpha" "beta"))
    (error (string-append "list-subdirs must return only sorted subdir names, got "
                           (text-of got)))))
"#
    );

    let result = eval(&mut ed, &mut host, &assertions);
    assert!(
        result.is_ok(),
        "stdlib/list-subdirs assertions must pass: {result:?}"
    );
}

/// `stdlib/list-subdirs` raises for a directory that does not exist rather
/// than reading it as empty.
#[test]
fn core_stdlib_list_subdirs_raises_for_a_missing_directory() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let scan_dir = tempfile::tempdir().unwrap();
    let missing = script_path(&scan_dir.path().join("missing"));

    let assertions = format!(
        r#"
(define (raises? thunk)
  (guard (err (#t #t)) (thunk) #f))
(unless (raises? (lambda () (call! "stdlib/list-subdirs" {missing})))
  (error "list-subdirs must raise for a missing directory"))
"#
    );

    let result = eval(&mut ed, &mut host, &assertions);
    assert!(
        result.is_ok(),
        "stdlib listing assertions must pass: {result:?}"
    );
}

/// `stdlib/lsp-batch` over requests that answer by calling `done`
/// themselves: the callback runs once every request answered, with each
/// answer in request order whatever order they arrived in, and with no
/// options each request gets no key.
#[test]
fn core_stdlib_lsp_batch_gathers_answers_in_request_order() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let assertions = SCHEME_CHECK.to_owned()
        + r#"
(define later (box #f))
(define keys (box '()))
(define answers (box 'none))
(call! "stdlib/lsp-batch" 0
  (list (lambda (key done) (set-box! keys (cons key (unbox keys))) (set-box! later done))
        (lambda (key done) (set-box! keys (cons key (unbox keys))) (done #f 'second)))
  (lambda (all) (set-box! answers all))
  #f)
(check "waits for every request" (unbox answers) 'none)
((unbox later) #f 'first)
(check "in request order" (unbox answers) (list (list #f 'first) (list #f 'second)))
(check "no key without options" (unbox keys) (list #f #f))
"#;

    let result = eval(&mut ed, &mut host, &assertions);
    assert!(result.is_ok(), "{result:?}");
}

/// An empty batch calls back with no answers at once.
#[test]
fn core_stdlib_lsp_batch_of_no_requests_calls_back_at_once() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let assertions = SCHEME_CHECK.to_owned()
        + r#"
(define answers (box 'none))
(call! "stdlib/lsp-batch" 0 '() (lambda (all) (set-box! answers all)) #f)
(check "no answers" (unbox answers) '())
"#;

    let result = eval(&mut ed, &mut host, &assertions);
    assert!(result.is_ok(), "{result:?}");
}

/// Each malformed call raises: an option other than `'supersede`, a
/// `'supersede` that is not a batch key, and a request answering twice.
#[test]
fn core_stdlib_lsp_batch_refuses_bad_options_and_a_second_answer() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    for (source, message) in [
        (
            r#"(call! "stdlib/lsp-batch" 0 '() (lambda (all) #f) (hashmap (make-default-comparator) 'timeout 5))"#,
            "unknown option timeout",
        ),
        (
            r#"(call! "stdlib/lsp-batch" 0 '() (lambda (all) #f) (hashmap (make-default-comparator) 'supersede 'key))"#,
            "'supersede takes a stdlib/lsp-batch-key",
        ),
        (
            r#"(call! "stdlib/lsp-batch" 0
                 (list (lambda (key done) (done #f 1) (done #f 2)))
                 (lambda (all) #f)
                 #f)"#,
            "request 0 answered twice",
        ),
    ] {
        let result = eval(&mut ed, &mut host, source);
        let error = format!("{:?}", result.expect_err(message));
        assert!(error.contains(message), "{error}");
    }
}

/// A batch replaced by a newer one on its buffer under the same batch key
/// never calls back, even when its request answers without `#:supersede`.
#[test]
fn core_stdlib_lsp_batch_drops_a_replaced_batch() {
    let (mut ed, host, _guard, init_dir) = setup_stdlib_editor();

    let only_newer_called_back = run_probe(
        &mut ed,
        host,
        init_dir.path(),
        r#"
  (let ([batch-key (call! "stdlib/lsp-batch-key")]
        [stale (box #f)]
        [calls (box '())])
    (call! "stdlib/lsp-batch" pane
      (list (lambda (key done) (set-box! stale done)))
      (lambda (all) (set-box! calls (cons 'replaced (unbox calls))))
      (hashmap (make-default-comparator) 'supersede batch-key))
    (call! "stdlib/lsp-batch" pane
      (list (lambda (key done) (done #f 'answer)))
      (lambda (all) (set-box! calls (cons 'newer (unbox calls))))
      (hashmap (make-default-comparator) 'supersede batch-key))
    ((unbox stale) #f 'late)
    (equal? (unbox calls) '(newer)))"#,
    );
    assert!(only_newer_called_back, "{:?}", error_log(&ed));
}

/// A batch key is scoped to the buffer: a batch for another buffer under
/// the same key leaves this buffer's batch to call back.
#[test]
fn core_stdlib_lsp_batch_keeps_another_buffers_batch() {
    let (mut ed, host, _guard, init_dir) = setup_stdlib_editor();
    let other = init_dir.path().join("other.txt");
    std::fs::write(&other, "other\n").unwrap();

    let both_called_back = run_probe(
        &mut ed,
        host,
        init_dir.path(),
        &format!(
            r#"
  (let ([batch-key (call! "stdlib/lsp-batch-key")]
        [pending (box #f)]
        [calls (box '())])
    (call! "stdlib/lsp-batch" pane
      (list (lambda (key done) (set-box! pending done)))
      (lambda (all) (set-box! calls (cons 'first (unbox calls))))
      (hashmap (make-default-comparator) 'supersede batch-key))
    (call! "stdlib/lsp-batch" (open-buffer! "{}")
      (list (lambda (key done) (done #f 'answer)))
      (lambda (all) (set-box! calls (cons 'other (unbox calls))))
      (hashmap (make-default-comparator) 'supersede batch-key))
    ((unbox pending) #f 'answer)
    (equal? (unbox calls) '(first other)))"#,
            other.display()
        ),
    );
    assert!(both_called_back, "{:?}", error_log(&ed));
}

/// `stdlib/resolve-lang-arg` must resolve a typed string argument first,
/// fall back to the current buffer's language when the argument isn't a
/// string, and return `#f` plus a `cmd`-naming warning when neither is
/// available.
///
/// `pane` only exists as a dispatched command's own injected leading
/// parameter (an `Init` session eval has no dispatch to inject it from), so
/// unlike the other `stdlib` function tests this defines a throwaway probe
/// command and dispatches it via `:`, the same shape `run_probe`
/// (`tests/mod.rs`) uses, rather than [`eval`]'s bare init-mode
/// assertions.
///
/// The buffer's language is set via `set-buffer-option!`'s `"language"`
/// (a command already covered elsewhere), and the expected fallback value is
/// asserted literally, not derived from `stdlib/resolve-lang-arg` itself.
#[test]
fn core_stdlib_resolve_lang_arg_falls_back_then_warns() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let (_, outcome) = ed.state.config.languages.register_identity_no_rebuild(
        "python",
        hume_core::LanguageIdentity::default(),
        hume_core::ConfigOrigin::User,
    );
    assert_eq!(outcome, hume_core::WriteOutcome::Applied);

    let define_probe = r#"
(define-typed-command! "probe-resolve-lang-arg" ""
  (lambda (pane)
    (unless (equal? (call! "stdlib/resolve-lang-arg" pane "probe-cmd" "rust") "rust")
      (error "resolve-lang-arg: typed string argument must win"))
    (unless (equal? (call! "stdlib/resolve-lang-arg" pane "probe-cmd" 1) #f)
      (error "resolve-lang-arg: no typed arg and no buffer language must return #f"))
    (set-buffer-option! pane "language" "python")
    (unless (equal? (call! "stdlib/resolve-lang-arg" pane "probe-cmd" 1) "python")
      (error "resolve-lang-arg: non-string arg must fall back to the buffer's language"))))
"#;
    eval(&mut ed, &mut host, define_probe).expect("define probe-resolve-lang-arg command");
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":probe-resolve-lang-arg");

    let errors = error_log(&ed);
    assert!(
        errors.is_empty(),
        "resolve-lang-arg assertions must all pass: {errors:?}"
    );
    // Boundary condition, not a failure: Severity::Info, statusline only:
    // the third `resolve-lang-arg` call (after setting `"language"`)
    // succeeds silently, so nothing overwrites the message from the middle
    // (no-fallback) call.
    assert!(
        ed.state
            .status_msg
            .text()
            .is_some_and(|m| m.contains("probe-cmd") && m.contains("no language given")),
        "the no-fallback case must report a status message naming the calling command, got: {:?}",
        ed.state.status_msg
    );
}

/// `stdlib/split-words` must tokenize using the *given* buffer's own
/// `word-chars`, pulled via `get-buffer-option` internally, not a value the
/// caller fetches and passes itself (the SSOT concern a bare `split-words`
/// call site would otherwise have to manage by hand). Each expected token
/// list is hand-written from the literal input.
/// `pane` only exists as a dispatched command's own injected leading
/// parameter, unavailable during init evaluation, so this runs the
/// assertions from inside a typed command (`:probe-split-words`), the same
/// shape `core_stdlib_resolve_lang_arg_falls_back_then_warns` uses above.
#[test]
fn core_stdlib_split_words_uses_the_buffers_own_word_chars() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let define_probe = r#"
(define-typed-command! "probe-split-words" ""
  (lambda (pane)
    (unless (equal? (call! "stdlib/split-words" pane "foo-bar baz")
                    (list "foo" "bar" "baz"))
      (error "split-words: default word-chars must split on '-'"))
    (set-buffer-option! pane "word-chars" "-")
    (unless (equal? (call! "stdlib/split-words" pane "foo-bar baz")
                    (list "foo-bar" "baz"))
      (error "split-words: must pick up the buffer's own word-chars setting"))))
"#;
    eval(&mut ed, &mut host, define_probe).expect("define probe-split-words command");
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":probe-split-words");

    let errors = error_log(&ed);
    assert!(
        errors.is_empty(),
        "stdlib/split-words assertions must all pass: {errors:?}"
    );
}

/// `stdlib/git-repo?` and `stdlib/git-toplevel` must both report true/the real
/// root from inside a work tree, even when the editor's cwd is a
/// subdirectory of it, the case that actually exercises `--show-toplevel`
/// rather than just echoing cwd back.
///
/// The expected root is `sandbox.path()`, the tempdir's
/// own canonicalized path, asserted literally, never re-derived through
/// either command under test.
#[test]
fn core_stdlib_git_probes_inside_a_work_tree() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::create_dir_all(sandbox.raw().join("sub")).unwrap();
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(
            sandbox.path().join("sub"),
        ))
        .unwrap();

    let root = script_path(&sandbox.path());
    let assertions = format!(
        r#"
(unless (equal? (call! "stdlib/git-repo?") #t)
  (error "git-repo? must be #t inside a work tree"))
(unless (equal? (call! "stdlib/git-toplevel") {root})
  (error (string-append "git-toplevel must be the repo root, got "
                         (text-of (call! "stdlib/git-toplevel")))))
"#
    );

    let result = eval(&mut ed, &mut host, &assertions);
    assert!(
        result.is_ok(),
        "stdlib git probe assertions must pass inside a work tree: {result:?}"
    );
}

/// Outside any git work tree, both probes must return `#f` rather than
/// raising or reporting a stale/wrong root. `stdlib/git-repo?` is a
/// registered command, so its not-a-repo branch is reachable via `call!`
/// here, unlike `core:pickers`' own `pickers/files`, which has no such seam
/// (see `pickers_plugin.rs`'s module doc comment).
#[test]
fn core_stdlib_git_probes_outside_a_work_tree() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let sandbox = Sandbox::new();
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    let assertions = r#"
(unless (equal? (call! "stdlib/git-repo?") #f)
  (error "git-repo? must be #f outside a work tree"))
(unless (equal? (call! "stdlib/git-toplevel") #f)
  (error "git-toplevel must be #f outside a work tree"))
"#;

    let result = eval(&mut ed, &mut host, assertions);
    assert!(
        result.is_ok(),
        "stdlib git probe assertions must pass outside a work tree: {result:?}"
    );
}

/// `stdlib/report-section` renders a counted header, a hint only when there
/// are items, then one indented line per item or `none`.
#[test]
fn core_stdlib_report_section_command() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let mut section = |args: &str| {
        let mut ih = init_host!(ed);
        let value = host.eval_source_for_value(
            &format!(r#"(call! "stdlib/report-section" {args})"#),
            &mut ih,
        );
        match value.map(|value| host.read_for_test(&value)) {
            Ok(hume_scripting::ScriptValue::String(s)) => s,
            other => panic!("report-section {args} must return a string: {other:?}"),
        }
    };

    insta::assert_snapshot!(section(r#""Fruit" '("apple" "pear") "eat them""#), @"
    Fruit (2), eat them
      apple
      pear
    ");
    insta::assert_snapshot!(section(r#""Fruit" '("apple") #f"#), @"
    Fruit (1)
      apple
    ");
    insta::assert_snapshot!(section(r#""Fruit" '() "eat them""#), @"
    Fruit (0)
      none
    ");
}

// ── Picker keymap ─────────────────────────────────────────────────────────────

/// `core:stdlib` loaded and `:pick` run: a picker over `item0`..`item49`
/// (payloads `0`..`49`) taking `stdlib/picker-keymap`, whose handler logs
/// the item it gets, or `none` for `#f`.
fn picker_keymap_editor() -> (Editor, RuntimeDirs, tempfile::TempDir) {
    let (mut ed, mut host, guard, init_dir) = setup_stdlib_editor();
    let items = (0..50)
        .map(|i| format!(r#"(cons "item{i}" {i})"#))
        .collect::<Vec<_>>()
        .join(" ");
    let source = format!(
        r#"(define-typed-command! "pick" ""
             (lambda (pane)
               (picker-show! pane (list {items})
                 (call! "stdlib/picker-keymap"
                   (lambda (item place)
                     (when item (place (focused-pane)))
                     (log! 'info (if item (number->string item) "none")))))))"#
    );
    eval(&mut ed, &mut host, &source).expect("define the pick command");
    ed.scripting = Some(host);
    frame(&mut ed, 60, 16);
    type_cmd(&mut ed, ":pick");
    assert!(ed.state.input.picker().is_some(), "sanity: picker open");
    (ed, guard, init_dir)
}

fn picker_selected(ed: &Editor) -> usize {
    ed.state
        .input
        .picker()
        .expect("the picker is open")
        .selected()
}

#[test]
fn picker_keymap_moves_by_rows_pages_and_half_pages() {
    let (mut ed, _guard, _init_dir) = picker_keymap_editor();
    let rows = hume_ui::picker_panel::panel_geometry(ed.screen_layout().pane_area())
        .expect("viable geometry at 60x16")
        .list_rows;

    for (key, expected) in [
        (key_down(), 1),
        (key_ctrl('n'), 2),
        (key_up(), 1),
        (key_ctrl('p'), 0),
        (key_pagedown(), rows),
        (key_pageup(), 0),
        (key_ctrl('d'), rows / 2),
        (key_ctrl('u'), 0),
    ] {
        ed.feed_event(key);
        assert_eq!(picker_selected(&ed), expected, "after {key:?}");
    }
    assert!(
        ed.state.status_msg.text().is_none(),
        "moving never calls the handler"
    );
}

#[test]
fn picker_keymap_enter_and_ctrl_o_close_and_hand_the_selected_item_over() {
    for accept in [key_enter(), key_ctrl('o')] {
        let (mut ed, _guard, _init_dir) = picker_keymap_editor();
        ed.feed_event(key_down());

        ed.feed_event(accept);

        assert!(ed.state.input.picker().is_none(), "{accept:?} closes it");
        assert_eq!(ed.state.status_msg.text(), Some("1"), "{accept:?}");
    }
}

#[test]
fn picker_keymap_enter_with_nothing_matching_hands_over_false() {
    let (mut ed, _guard, _init_dir) = picker_keymap_editor();
    press(&mut ed, "zzz");

    ed.feed_event(key_enter());

    assert!(ed.state.input.picker().is_none());
    assert_eq!(ed.state.status_msg.text(), Some("none"));
}

#[test]
fn picker_keymap_esc_closes_without_calling_the_handler() {
    let (mut ed, _guard, _init_dir) = picker_keymap_editor();

    ed.feed_event(key_esc());

    assert!(ed.state.input.picker().is_none());
    assert!(ed.state.status_msg.text().is_none());
}

#[test]
fn picker_keymap_typing_and_backspace_edit_the_query() {
    let (mut ed, _guard, _init_dir) = picker_keymap_editor();

    ed.feed_event(key('4'));
    ed.feed_event(key('2'));
    ed.feed_event(key_backspace());

    let session = ed.state.input.picker().expect("typing never closes it");
    assert_eq!(session.query(), "4");
}

/// `Ctrl-s` hands over the item and a placement that shows a buffer in a
/// new split.
#[test]
fn picker_keymap_ctrl_s_hands_over_a_placement_that_splits_the_pane() {
    let (mut ed, _guard, _init_dir) = picker_keymap_editor();
    let panes_before = ed.view.panes.len();

    ed.feed_event(key_ctrl('s'));

    assert!(ed.state.input.picker().is_none());
    assert_eq!(ed.view.panes.len(), panes_before + 1);
    assert_eq!(ed.state.status_msg.text(), Some("0"));
}

/// A plugin changes one default key by `hashmap-set`ting its own binding
/// into the map `stdlib/picker-keymap` returns; every other key keeps its
/// default.
#[test]
fn picker_keymap_takes_an_overriding_key_through_hashmap_set() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let source = r#"(define-typed-command! "pick" ""
         (lambda (pane)
           (picker-show! pane (list (cons "a" "A") (cons "b" "B"))
             (hashmap-set (call! "stdlib/picker-keymap" (lambda (item place) (log! 'info item)))
                          "esc" (lambda (item token) (picker-close! token) (log! 'info "custom esc"))))))"#;
    eval(&mut ed, &mut host, source).expect("define the pick command");
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":pick");

    ed.feed_event(key_down());
    assert_eq!(picker_selected(&ed), 1, "the default Down binding stays");
    ed.feed_event(key_esc());

    assert!(ed.state.input.picker().is_none());
    assert_eq!(ed.state.status_msg.text(), Some("custom esc"));
}

// ── The markdown-heading example in writing-plugins/text.md ──────────────────

/// The `markdown-heading` command `writing-plugins/text.md` shows, with its
/// binding for Markdown buffers: rewrite the line of each selection's anchor
/// as a heading whose level is the count.
const MARKDOWN_HEADING: &str = r#"
(define (heading-prefix-length line)
  (let* ((n (string-length line))
         (skip (lambda (i c)
                 (let loop ((i i))
                   (if (and (< i n) (char=? (string-ref line i) c))
                       (loop (+ i 1))
                       i)))))
    (skip (skip 0 #\#) #\space)))

(define (anchor-lines pane)
  (let loop ((sels (pane-selections pane)) (lines '()))
    (if (null? sels)
        (reverse lines)
        (let ((line (char-offset->line pane (selection-anchor (car sels)))))
          (loop (cdr sels)
                (if (and (pair? lines) (= line (car lines)))
                    lines
                    (cons line lines)))))))

(define-command! "markdown-heading"
  "Turn the line of each selection's anchor into a Markdown heading. The count sets the level."
  (lambda (pane count)
    (let ((prefix (string-append (make-string (min 6 (max 1 count)) #\#) " ")))
      (edit-text! pane
        (filter (lambda (edit) edit)
          (map (lambda (line)
                 (let ((text (car (buffer-lines pane #:range (hashmap (make-default-comparator) 'start-line line 'end-line (+ line 1))))))
                   (and (> (string-length text) 0)
                        (let ((start (line->char-offset pane line)))
                          (hashmap (make-default-comparator) 'start-char start
                                'end-char (+ start (heading-prefix-length text))
                                'text prefix)))))
               (anchor-lines pane)))))))

(bind-key! 'normal "G H" "markdown-heading" #:keymap "markdown-keys")

(register-hook! 'on-language-set
  (lambda (pane lang)
    (if (equal? lang "markdown")
        (attach-keymap! pane "markdown-keys")
        (detach-keymap! pane "markdown-keys"))))
"#;

/// An editor on `input` in a `language` buffer, with the shipped
/// `core:stdlib` and the example loaded the way a user's `init.scm` would
/// load them, after `keys` are pressed. The returned guards keep the runtime
/// and init directories alive.
fn heading_editor_after(
    language: &str,
    input: &str,
    keys: &str,
) -> (Editor, RuntimeDirs, tempfile::TempDir) {
    let guard = RuntimeDirs::new();
    write_core_plugin(&guard, "stdlib", STDLIB_PLUGIN);
    let mut ed = editor_from(input);
    ed.state.dirs = guard.dirs();
    let init_dir = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        init_dir.path(),
        &format!("(load-plugin! \"core:stdlib\")\n{MARKDOWN_HEADING}"),
    );
    let bid = ed.focused_buffer_id();
    let language = ed.state.config.languages.intern(language);
    ed.set_buffer_language(bid, Some(language)).expect_open();
    ed.settle();
    for ch in keys.chars() {
        ed.feed_key(key(ch));
    }
    (ed, guard, init_dir)
}

fn heading_after(input: &str, keys: &str) -> String {
    heading_after_in("markdown", input, keys)
}

fn heading_after_in(language: &str, input: &str, keys: &str) -> String {
    let (ed, _guard, _init_dir) = heading_editor_after(language, input, keys);
    ed.state
        .buffers
        .get(ed.focused_buffer_id())
        .text()
        .to_string()
}

/// The marked state after `keys`, in a Markdown buffer.
fn heading_state_after(input: &str, keys: &str) -> String {
    let (ed, _guard, _init_dir) = heading_editor_after("markdown", input, keys);
    state(&ed)
}

#[test]
fn markdown_heading_leaves_the_cursor_on_its_character() {
    assert_eq!(
        heading_state_after("f-[o]>o\nbar\n", "GH"),
        "# f-[o]>o\nbar\n"
    );
}

#[test]
fn markdown_heading_on_the_last_line_leaves_the_cursor_on_it() {
    assert_eq!(
        heading_state_after("foo\n-[b]>ar\n", "GH"),
        "foo\n# -[b]>ar\n"
    );
}

#[test]
fn markdown_heading_leaves_each_cursor_on_its_own_heading() {
    assert_eq!(
        heading_state_after("-{f}>oo\nbar\n-[b]>az\n", "2GH"),
        "## -{f}>oo\nbar\n## -[b]>az\n"
    );
}

#[test]
fn markdown_heading_keeps_a_cursor_on_the_old_prefix_at_the_line_start() {
    assert_eq!(heading_state_after("-[#]> foo\n", "2GH"), "-[#]># foo\n");
}

#[test]
fn markdown_heading_without_a_count_makes_a_level_one_heading() {
    assert_eq!(heading_after("-[f]>oo\n", "GH"), "# foo\n");
}

#[test]
fn markdown_heading_replaces_the_existing_level() {
    assert_eq!(heading_after("-[#]>## foo\n", "2GH"), "## foo\n");
}

#[test]
fn markdown_heading_handles_headings_and_plain_lines_together() {
    assert_eq!(
        heading_after("-{f}>oo\n#### -[b]>ar\n", "3GH"),
        "### foo\n### bar\n"
    );
}

#[test]
fn markdown_heading_caps_the_level_at_six() {
    assert_eq!(heading_after("-[f]>oo\n", "9GH"), "###### foo\n");
}

#[test]
fn markdown_heading_changes_only_the_line_of_the_anchor() {
    assert_eq!(heading_after("a -[bc\nd]>e\nf\n", "GH"), "# a bc\nde\nf\n");
}

#[test]
fn markdown_heading_leaves_an_empty_line_alone() {
    assert_eq!(heading_after("-{\n}>-[f]>oo\n", "GH"), "\n# foo\n");
}

#[test]
fn markdown_heading_with_two_cursors_on_one_line_writes_one_heading() {
    assert_eq!(heading_after("-{f}>o-[o]>\n", "2GH"), "## foo\n");
}

#[test]
fn markdown_heading_keys_do_nothing_outside_markdown() {
    assert_eq!(heading_after_in("rust", "-[f]>oo\n", "GH"), "foo\n");
}

#[test]
fn markdown_heading_is_undone_by_one_undo() {
    assert_eq!(
        heading_after("-{f}>oo\n## -[b]>ar\n", "2GHu"),
        "foo\n## bar\n"
    );
}

/// Deleting a large tree is waiting on the OS, which the budget does not
/// count: `remove-dir!` removes a tree that takes longer to delete than its
/// budget.
#[test]
fn delete_dir_does_not_count_the_delete_against_the_budget() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let budget = std::time::Duration::from_secs(1);

    test_fixtures::slow_delete::assert_delete_outlasts_budget(budget, |root| {
        let source = format!("(remove-dir! {})", script_path(root));
        let mut ih = init_host!(ed);
        host.eval_source_watchdog(&source, budget, &mut ih)
    });
}

/// `remove-dir!` on a directory that does not exist does nothing.
#[test]
fn delete_dir_of_a_missing_directory_is_a_no_op() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("missing");

    let source = format!("(remove-dir! {})", script_path(&missing));
    let result = eval(&mut ed, &mut host, &source);

    assert!(result.is_ok(), "{result:?}");
}

/// `stdlib/verify-sha256!` accepts the file's digest in either case and
/// raises on any other. The expected digest of `abc` is the FIPS 180-2 test
/// vector, not computed here.
#[test]
fn core_stdlib_verify_sha256_compares_case_insensitively() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("abc.txt");
    std::fs::write(&file, b"abc").unwrap();
    let path = script_path(&file);

    let assertions = format!(
        r#"
(call! "stdlib/verify-sha256!" {path}
       "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD")
(let ((raised (guard (err (#t (error-text err)))
                (call! "stdlib/verify-sha256!" {path}
                       "0000000000000000000000000000000000000000000000000000000000000000")
                #f)))
  (unless (and raised (string-contains raised "sha256 mismatch"))
    (error (string-append "a wrong digest must raise a mismatch, got " (text-of raised)))))
"#
    );

    let result = eval(&mut ed, &mut host, &assertions);
    assert!(result.is_ok(), "{result:?}");
}

/// `stdlib/whitespace-words` splits at every run of whitespace, tabs and
/// line breaks included, and keeps punctuation inside a word.
#[test]
fn core_stdlib_whitespace_words_splits_at_whitespace_runs() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let assertions = format!(
        r#"{SCHEME_CHECK}
(check "spaces" (call! "stdlib/whitespace-words" "a  b c") '("a" "b" "c"))
(check "tabs and breaks" (call! "stdlib/whitespace-words" " x\ty\n\nz-1.0 ") '("x" "y" "z-1.0"))
(check "blank" (call! "stdlib/whitespace-words" " \t\n") '())
"#
    );

    let result = eval(&mut ed, &mut host, &assertions);
    assert!(result.is_ok(), "{result:?}");
}

/// Off Windows, `stdlib/find-extractor` finds `tar` for a tar archive and
/// `unzip` for a zip archive on the search path, and raises for a format it
/// does not extract.
#[test]
fn core_stdlib_find_extractor_resolves_through_the_search_path() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();

    let assertions = r#"
(for-each
  (lambda (pair)
    (let ((found (call! "stdlib/find-extractor" (car pair))))
      (unless (and (string? found) (equal? found (find-program (cdr pair))))
        (error (string-append (car pair) " resolved to " (text-of found))))))
  (list (cons "tar" "tar") (cons "zip" "unzip")))
(let ((raised (guard (err (#t (error-text err)))
                (call! "stdlib/find-extractor" "rar")
                #f)))
  (unless (and raised (string-contains raised "rar"))
    (error (string-append "an unknown format must raise naming it, got " (text-of raised)))))
"#;

    let result = eval(&mut ed, &mut host, assertions);
    assert!(result.is_ok(), "{result:?}");
}

/// `stdlib/find-extractor` is `#f` for both formats when the search path
/// holds no extractor.
#[test]
fn core_stdlib_find_extractor_is_false_with_no_extractor() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let empty_path_dir = tempfile::tempdir().unwrap();
    ed.state.dirs.search_path = Some(empty_path_dir.path().into());

    let assertions = r#"
(for-each
  (lambda (format)
    (let ((found (call! "stdlib/find-extractor" format)))
      (when found
        (error (string-append format " resolved to " (text-of found))))))
  (list "tar" "zip"))
"#;

    let result = eval(&mut ed, &mut host, assertions);
    assert!(result.is_ok(), "{result:?}");
}

/// `stdlib/download!` fetches a whole file or a byte range of one with
/// `curl`, failing on an HTTP error and never reading the URL as an option,
/// and refuses a range that is not an offset and a size.
#[test]
fn core_stdlib_download_runs_curl_for_a_file_or_a_range() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let work = tempfile::tempdir().unwrap();
    let argv_log = work.path().join("argv");
    hume_platform::path::test_support::write_script(
        work.path(),
        "curl",
        &format!(
            "PATH=/usr/bin:/bin\n\
             printf '%s\\n' \"$@\" END >> '{log}'\n\
             out=''; prev=''\n\
             for a in \"$@\"; do [ \"$prev\" = -o ] && out=\"$a\"; prev=\"$a\"; done\n\
             printf x > \"$out\"\n",
            log = argv_log.display(),
        ),
        0o755,
    );
    ed.state.dirs.search_path = Some(format!("{}:/usr/bin:/bin", work.path().display()).into());
    let whole = work.path().join("whole");
    let part = work.path().join("part");

    let define_probe = format!(
        r#"
(define-typed-command! "probe-download" ""
  (lambda ()
    (call! "stdlib/download!" "https://example.invalid/a" {whole})
    (call! "stdlib/download!" "https://example.invalid/b" {part} 3 4)
    (let ((raised #f))
      (guard (err (#t (set! raised #t)))
        (call! "stdlib/download!" "https://example.invalid/c" {part} 3))
      (unless raised
        (error "a range of one number must raise"))))
  #:inline-output #t)
"#,
        whole = script_path(&whole),
        part = script_path(&part),
    );
    eval(&mut ed, &mut host, &define_probe).expect("define probe-download command");
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":probe-download");

    assert_eq!(error_log(&ed), Vec::<String>::new());
    let whole = whole.display().to_string();
    let part = part.display().to_string();
    assert_eq!(
        std::fs::read_to_string(&argv_log)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [
            "-fsSL",
            "-o",
            &whole,
            "--",
            "https://example.invalid/a",
            "END",
            "-fsSL",
            "-r",
            "3-6",
            "-o",
            &part,
            "--",
            "https://example.invalid/b",
            "END",
        ]
    );
}

/// `stdlib/extract-archive!` creates the target directory, extracts a
/// gzip-compressed tar into it, and returns the extracted regular files.
#[test]
fn core_stdlib_extract_archive_returns_the_extracted_files() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let work = tempfile::tempdir().unwrap();
    let payload = work.path().join("payload");
    std::fs::create_dir_all(payload.join("queries")).unwrap();
    std::fs::write(payload.join("queries/highlights.scm"), b"(x) @y\n").unwrap();
    std::fs::write(payload.join("manifest.scm"), b"()\n").unwrap();
    let archive = work.path().join("member.tar.gz");
    tar_gz(&payload, &["manifest.scm", "queries"], &archive);
    let dest = work.path().join("out/member");

    let define_probe = format!(
        r#"
(define-typed-command! "probe-extract" ""
  (lambda ()
    (let ((names (list-sort string<? (map path-file-name
                            (call! "stdlib/extract-archive!" "tar" {archive} {dest})))))
      (unless (equal? names (list "highlights.scm" "manifest.scm"))
        (error (string-append "extract-archive! returned " (text-of names))))))
  #:inline-output #t)
"#,
        archive = script_path(&archive),
        dest = script_path(&dest),
    );
    eval(&mut ed, &mut host, &define_probe).expect("define probe-extract command");
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":probe-extract");

    assert_eq!(error_log(&ed), Vec::<String>::new());
    assert_eq!(
        std::fs::read_to_string(dest.join("queries/highlights.scm")).unwrap(),
        "(x) @y\n"
    );
}

/// Makes `work` the editor's working directory and gives it as the editor
/// holds it, with its symlinks resolved.
fn work_in(ed: &mut Editor, work: &std::path::Path) -> AbsolutePath {
    ed.state
        .set_cwd(&AbsolutePath::rooted(work))
        .expect("the working directory moves")
}

/// `curl` starts in the plugin's folder, so `stdlib/download!` hands it a
/// relative destination as the path it is under the working directory.
#[test]
fn core_stdlib_download_takes_a_destination_relative_to_the_working_directory() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let (bin, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let argv_log = bin.path().join("argv");
    hume_platform::path::test_support::write_script(
        bin.path(),
        "curl",
        &format!(
            "PATH=/usr/bin:/bin\n\
             printf '%s\\n' \"$@\" >> '{log}'\n\
             out=''; prev=''\n\
             for a in \"$@\"; do [ \"$prev\" = -o ] && out=\"$a\"; prev=\"$a\"; done\n\
             printf x > \"$out\"\n",
            log = argv_log.display(),
        ),
        0o755,
    );
    ed.state.dirs.search_path = Some(format!("{}:/usr/bin:/bin", bin.path().display()).into());
    let cwd = work_in(&mut ed, work.path());
    let define_probe = r#"
(define-typed-command! "probe-download" ""
  (lambda () (call! "stdlib/download!" "https://example.invalid/a" "fetched"))
  #:inline-output #t)
"#;
    eval(&mut ed, &mut host, define_probe).expect("define probe-download command");
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":probe-download");

    assert_eq!(error_log(&ed), Vec::<String>::new());
    let fetched = cwd.join("fetched");
    assert_eq!(
        std::fs::read_to_string(&argv_log)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [
            "-fsSL",
            "-o",
            &fetched.display().to_string(),
            "--",
            "https://example.invalid/a",
        ]
    );
    assert_eq!(std::fs::read_to_string(&fetched).unwrap(), "x");
}

/// The digest tool starts in the plugin's folder and still reads a file
/// named relative to the working directory. The digest of `abc` is the
/// FIPS 180-2 test vector.
#[test]
fn core_stdlib_verify_sha256_takes_a_file_relative_to_the_working_directory() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("abc.txt"), b"abc").unwrap();
    work_in(&mut ed, work.path());

    let result = eval(
        &mut ed,
        &mut host,
        r#"(call! "stdlib/verify-sha256!" "abc.txt"
       "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")"#,
    );

    assert!(result.is_ok(), "{result:?}");
}

/// The extractor starts in the plugin's folder and still takes an archive
/// and a target directory named relative to the working directory.
#[test]
fn core_stdlib_extract_archive_takes_paths_relative_to_the_working_directory() {
    let (mut ed, mut host, _guard, _init_dir) = setup_stdlib_editor();
    let work = tempfile::tempdir().unwrap();
    let payload = work.path().join("payload");
    std::fs::create_dir_all(&payload).unwrap();
    std::fs::write(payload.join("manifest.scm"), b"()\n").unwrap();
    tar_gz(
        &payload,
        &["manifest.scm"],
        &work.path().join("member.tar.gz"),
    );
    let cwd = work_in(&mut ed, work.path());
    let define_probe = r#"
(define-typed-command! "probe-extract" ""
  (lambda () (call! "stdlib/extract-archive!" "tar" "member.tar.gz" "out/member"))
  #:inline-output #t)
"#;
    eval(&mut ed, &mut host, define_probe).expect("define probe-extract command");
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":probe-extract");

    assert_eq!(error_log(&ed), Vec::<String>::new());
    assert_eq!(
        std::fs::read_to_string(cwd.join("out/member/manifest.scm")).unwrap(),
        "()\n"
    );
}

/// An editor that has asked `stdlib/open-externally!` for `target`, with
/// `files` in the working directory, that directory, and what keeps the
/// folders it uses alive.
fn open_externally(target: &str, files: &[&str]) -> (Editor, AbsolutePath, impl Sized) {
    let (mut ed, mut host, guard, init_dir) = setup_stdlib_editor();
    let work = tempfile::tempdir().unwrap();
    write_empty_files(work.path(), files);
    let bin = stub_openers(&mut ed, PRINT_AND_FAIL);
    let cwd = work_in(&mut ed, work.path());
    let define_probe = format!(
        r#"
(define-typed-command! "probe-open" ""
  (lambda () (call! "stdlib/open-externally!" "{target}")))
"#
    );
    eval(&mut ed, &mut host, &define_probe).expect("define probe-open command");
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":probe-open");
    (ed, cwd, (guard, init_dir, work, bin))
}

/// What `stdlib/open-externally!` hands the system's opener for `target`:
/// see [`open_externally`].
fn opened_externally(target: &str, files: &[&str]) -> (String, AbsolutePath) {
    let (mut ed, cwd, _dirs) = open_externally(target, files);
    let received = opener_received(&mut ed);
    assert_eq!(error_log(&ed), Vec::<String>::new());
    (received, cwd)
}

/// The system's opener starts in the plugin's folder, so
/// `stdlib/open-externally!` hands it a file named relative to the working
/// directory as the path it is under that directory.
#[test]
fn core_stdlib_open_externally_takes_a_file_relative_to_the_working_directory() {
    let (received, cwd) = opened_externally("note.txt", &["note.txt"]);
    assert_eq!(received, cwd.join("note.txt").display().to_string());
}

/// The opener would run the program `ms-msdt:` names.
#[test]
fn core_stdlib_open_externally_takes_text_that_is_no_url_as_a_file() {
    let (received, cwd) = opened_externally("ms-msdt:x", &[]);
    assert_eq!(received, cwd.join("ms-msdt:x").display().to_string());
}

/// A project can hold a folder named like a URL's scheme, and the opener
/// runs a program it is handed.
#[test]
fn core_stdlib_open_externally_never_reads_a_url_as_a_file() {
    for url in ["https://evil.io/run.command", "MAILTO:me@a.io"] {
        let (received, _) = opened_externally(url, &[url]);
        assert_eq!(received, url);
    }
}

/// The opener runs a program a URL of another scheme names.
#[test]
fn core_stdlib_open_externally_refuses_a_url_of_another_scheme() {
    for url in ["file:///tmp/x.exe", "FTP://a.io/b", "tel:+39123"] {
        let (mut ed, _cwd, _dirs) = open_externally(url, &[]);
        ed.settle();
        assert!(ed.state.config.async_jobs.is_empty(), "{url}");
        assert!(
            has_error(
                &ed,
                &format!("opens only http, https and mailto links, not {url}")
            ),
            "{url}: {:?}",
            error_log(&ed)
        );
    }
}
