//! The examples of `user-manual/docs/scripting/scheme-crash-course.md`, run as
//! the user's code, each against the result the page shows after `; →`.

use super::*;

/// The page's definitions that later examples use.
const DEFINITIONS: &str = r#"
(define branch "main")
(define width 4)
(define double (lambda (n) (* 2 n)))
(define (triple n) (* 3 n))
(define (size-name n)
  (cond ((< n 10) "small")
        ((< n 100) "medium")
        (else "large")))
(define colors '((error . "red") (warning . "yellow")))
(define next-id
  (let ((n 0))
    (lambda ()
      (set! n (+ n 1))
      n)))
(define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
(define h (hashmap (make-default-comparator) 'name "notes.md" 'line 12))
(define h2 (hashmap-set h 'line 13))
(define counts (hashmap (make-default-comparator)))
(define counts2 (hashmap-update/default counts "rust" (lambda (n) (+ n 1)) 0))
(define langs (set (make-default-comparator) "rust" "go"))
(define-record-type location
  (make-location path line)
  location?
  (path location-path)
  (line location-line set-location-line!))
(define here (make-location "src/main.rs" 10))
"#;

/// Each example as written on the page, with the result the page shows.
const EXAMPLES: &[(&str, &str)] = &[
    ("(+ 1 2 3)", "6"),
    ("(* 2 (+ 3 4))", "14"),
    (r#"(string-append "foo" "bar")"#, r#""foobar""#),
    (r#"'("checkout" branch)"#, r#"'("checkout" branch)"#),
    (r#"(list "checkout" branch)"#, r#"'("checkout" "main")"#),
    ("(double width)", "8"),
    ("(triple width)", "12"),
    ("(let ((a 1) (b 2)) (+ a b))", "3"),
    (
        r#"(let* ((name "notes.md")
                  (dot (string-index name (lambda (c) (char=? c #\.)))))
             (substring name 0 dot))"#,
        r#""notes""#,
    ),
    (r#"(if (> 3 2) "yes" "no")"#, r#""yes""#),
    (r#"(if 0 "true" "false")"#, r#""true""#),
    ("(size-name 42)", r#""medium""#),
    ("(and 1 2 3)", "3"),
    ("(and 1 #f 3)", "#f"),
    (r#"(or #f "fallback")"#, r#""fallback""#),
    ("(eq? 'insert 'insert)", "#t"),
    (r#"(equal? "abc" "abc")"#, "#t"),
    ("(equal? '(1 (2 3)) '(1 (2 3)))", "#t"),
    ("(cons 1 '(2 3))", "'(1 2 3)"),
    ("(car '(1 2 3))", "1"),
    ("(cdr '(1 2 3))", "'(2 3)"),
    ("(null? '())", "#t"),
    ("(length '(1 2 3))", "3"),
    ("(append '(1 2) '(3 4))", "'(1 2 3 4)"),
    ("(map (lambda (n) (* n n)) '(1 2 3))", "'(1 4 9)"),
    ("(filter odd? '(1 2 3 4 5))", "'(1 3 5)"),
    ("(fold + 0 '(1 2 3 4))", "10"),
    (
        r#"(find (lambda (s) (string-prefix? "b" s)) '("apple" "banana" "cherry"))"#,
        r#""banana""#,
    ),
    ("(apply max '(3 9 4))", "9"),
    ("(fold cons '() '(1 2 3))", "'(3 2 1)"),
    ("(assq 'warning colors)", r#"'(warning . "yellow")"#),
    ("(cdr (assq 'warning colors))", r#""yellow""#),
    ("(assq 'hint colors)", "#f"),
    (
        "(let loop ((i 1) (total 0))
           (if (> i 10)
               total
               (loop (+ i 1) (+ total i))))",
        "55",
    ),
    ("(fold + 0 (iota 10 1))", "55"),
    (
        r#"(string-append "line " (number->string 42))"#,
        r#""line 42""#,
    ),
    (r#"(string->number "17")"#, "17"),
    (r#"(string->number "seventeen")"#, "#f"),
    (r#"(substring "hello world" 6 11)"#, r#""world""#),
    ("(string-length \"h\u{e9}llo\")", "5"),
    (r#"(string-upcase "todo")"#, r#""TODO""#),
    (r#"(string-split "a,b,c" ",")"#, r#"'("a" "b" "c")"#),
    (r#"(string-join '("a" "b" "c") ", ")"#, r#""a, b, c""#),
    (r#"(string-prefix? "core:" "core:lsp")"#, "#t"),
    (r#"(string-contains "hello world" "o w")"#, "4"),
    (
        r#"(string-index "key=value" (lambda (c) (char=? c #\=)))"#,
        "3",
    ),
    ("(next-id)", "1"),
    ("(next-id)", "2"),
    (r#"(hashmap-ref (hashmap ci "README" 1) "readme")"#, "1"),
    ("(hashmap-ref h 'name)", r#""notes.md""#),
    ("(hashmap-ref/default h 'column 0)", "0"),
    ("(hashmap-contains? h 'line)", "#t"),
    ("(hashmap-size h)", "2"),
    ("(hashmap-ref h2 'line)", "13"),
    ("(hashmap-ref h 'line)", "12"),
    (r#"(hashmap-ref counts2 "rust")"#, "1"),
    (
        "(hashmap-fold (lambda (key value total) (+ value total))
                       0
                       (hashmap (make-default-comparator) 'a 1 'b 2 'c 3))",
        "6",
    ),
    (
        r#"(mapping->alist (mapping (make-default-comparator) "pear" 3 "apple" 5))"#,
        r#"'(("apple" . 5) ("pear" . 3))"#,
    ),
    (r#"(set-contains? langs "go")"#, "#t"),
    (r#"(set-size (set-adjoin langs "go" "zig"))"#, "3"),
    ("(location-path here)", r#""src/main.rs""#),
    ("(location? here)", "#t"),
    ("(list-sort < '(3 1 2))", "'(1 2 3)"),
    (
        r#"(list-sort string<? '("pear" "apple"))"#,
        r#"'("apple" "pear")"#,
    ),
    (
        r#"(list-sort (lambda (a b) (> (cdr a) (cdr b)))
                      '(("a" . 1) ("b" . 3) ("c" . 2)))"#,
        r#"'(("b" . 3) ("c" . 2) ("a" . 1))"#,
    ),
];

#[test]
fn each_crash_course_example_gives_the_result_the_page_shows() {
    let (mut host, _clock) = host();
    host.eval("definitions", DEFINITIONS, 1000, &mut NullHost)
        .outcome
        .unwrap_or_else(|halted| panic!("the definitions halt: {halted:?}"));
    for (example, result) in EXAMPLES {
        holds(&mut host, &format!("(equal? {example} {result})"));
    }
}
