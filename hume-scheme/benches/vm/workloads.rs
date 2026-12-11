//! The workloads the VM benchmarks time. A runner evaluates [`COMMON`], then
//! the definitions of the workloads it runs, then times each one's run.

/// Definitions several workloads use.
pub const COMMON: &str = "
(define (iota1 n) (let loop ((i n) (l '())) (if (= i 0) l (loop (- i 1) (cons i l)))))
(define markdown-lines
  (let loop ((i 5000) (acc '()))
    (if (= i 0) acc
        (loop (- i 1)
              (cons (string-append \"line \" (number->string i)
                                   \" has some words, a `code` span and *emphasis*\")
                    acc)))))
(define markdown-text
  (let ((out (open-output-string)))
    (for-each (lambda (line) (write-string line out) (newline out)) markdown-lines)
    (get-output-string out)))
(define data-rows
  (let loop ((i 2000) (acc '()))
    (if (= i 0) acc
        (loop (- i 1)
              (cons (list (string->symbol (string-append \"lang\" (number->string i)))
                          (string-append \"server-\" (number->string i))
                          (list \"--stdio\" \"--log=info\")
                          (list 'extensions \"rs\" \"toml\")
                          (= 0 (remainder i 3))
                          (* i 1.5))
                    acc)))))
(define (rows->text)
  (let ((out (open-output-string)))
    (for-each (lambda (row) (write row out) (newline out)) data-rows)
    (get-output-string out)))
";

/// How many times [`Run::RoundTrip`] calls `identity` from Rust.
pub const ROUND_TRIPS: i64 = 100_000;

/// How many definitions [`compile_source`] holds.
const COMPILED_DEFINITIONS: usize = 2_000;

/// How many macro uses [`macro_source`] holds.
const MACRO_USES: usize = 1_000;

/// The definitions of `fold 100k x10`: both hume-scheme's `(srfi 1)` and
/// Steel's own `fold` take the element first and the accumulator second.
const FOLD_ROUNDS: &str = "
(define (fold-rounds n reps)
  (let ((l (iota1 n)))
    (let rep ((r 0) (acc 0))
      (if (= r reps) acc
          (rep (+ r 1) (+ acc (fold (lambda (x a) (+ x a)) 0 l)))))))";

pub struct Workload {
    pub name: &'static str,
    /// The libraries past the standard ones the workload's definitions
    /// need, as the library names an `import` lists: provided libraries, and
    /// `(bench natives)`, whose `noop0` returns 1, `noop1` its argument,
    /// `noop3` its first argument and `native-request` the sum of its four
    /// arguments and of the named ones a call supplies.
    pub imports: &'static str,
    /// What the workload's run needs defined, after [`COMMON`].
    pub definitions: &'static str,
    /// What Steel's run needs defined in place of `definitions`, when the
    /// procedures it calls are Steel's own.
    pub steel: Option<&'static str>,
    pub run: Run,
}

/// The definition of `row-keys`, a list of 1000 keys, each made from `i` by
/// `$key`.
macro_rules! row_keys {
    ($key:expr) => {
        concat!(
            "
(define row-keys
  (let loop ((i 999) (acc '()))
    (if (< i 0) acc (loop (- i 1) (cons ",
            $key,
            " acc)))))"
        )
    };
}

/// The definitions of a hashmap row: the keys of [`row_keys`], each made
/// from `i` by `$key`, and `(hashmap-rounds n)`, which `n` times inserts
/// every key with its index into the empty hashmap `$empty` by `$insert`,
/// then sums the values `$lookup` reads back for every key. Each engine gets
/// the same source but for the procedures it names.
macro_rules! hashmap_row {
    ($key:expr, $empty:expr, $insert:expr, $lookup:expr) => {
        concat!(
            row_keys!($key),
            "
(define (hashmap-round)
  (let ((built (let insert ((keys row-keys) (h ",
            $empty,
            ") (i 0))
                 (if (null? keys) h (insert (cdr keys) (",
            $insert,
            " h (car keys) i) (+ i 1))))))
    (let look ((keys row-keys) (sum 0))
      (if (null? keys) sum (look (cdr keys) (+ sum (",
            $lookup,
            " built (car keys))))))))
(define (hashmap-rounds n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (hashmap-round))))))"
        )
    };
}

/// The definitions of a set row: the keys of [`row_keys`], each made from
/// `i` by `$key`, and `(set-rounds n)`, which `n` times inserts every key
/// into the empty set `$empty` by `$insert`, then counts the keys
/// `$contains` finds in it. Each engine gets the same source but for the
/// procedures it names.
macro_rules! set_row {
    ($key:expr, $empty:expr, $insert:expr, $contains:expr) => {
        concat!(
            row_keys!($key),
            "
(define (set-round)
  (let ((built (let insert ((keys row-keys) (s ",
            $empty,
            "))
                 (if (null? keys) s (insert (cdr keys) (",
            $insert,
            " s (car keys)))))))
    (let look ((keys row-keys) (found 0))
      (if (null? keys) found (look (cdr keys) (if (",
            $contains,
            " built (car keys)) (+ found 1) found))))))
(define (set-rounds n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (set-round))))))"
        )
    };
}

/// A row key that is a string.
macro_rules! string_key {
    () => {
        "(string-append \"key-\" (number->string i))"
    };
}

/// A row key that is a symbol.
macro_rules! symbol_key {
    () => {
        "(string->symbol (string-append \"key-\" (number->string i)))"
    };
}

pub enum Run {
    /// Evaluating an expression.
    Expression(&'static str),
    /// [`ROUND_TRIPS`] calls from Rust of `identity` with their index.
    RoundTrip,
    /// Evaluating the source the function builds.
    Compile(fn() -> String),
}

/// Definitions to compile, each a procedure with a named `let`, a `cond`
/// and arithmetic, then a call of the last one.
pub fn compile_source() -> String {
    let mut source = String::new();
    for index in 0..COMPILED_DEFINITIONS {
        source.push_str(&format!(
            "(define (f{index} x) \
               (let loop ((j 0) (acc x)) \
                 (cond ((= j 3) acc) \
                       ((odd? j) (loop (+ j 1) (* acc 2))) \
                       (else (loop (+ j 1) (+ acc j))))))\n"
        ));
    }
    source.push_str(&format!("(f{} 1)\n", COMPILED_DEFINITIONS - 1));
    source
}

/// Uses of `define-editor-command`, each a procedure with a `let`, a `cond`
/// and string building, then a call of the last one.
pub fn macro_source() -> String {
    let mut source = String::new();
    for index in 0..MACRO_USES {
        let case = index % 7;
        source.push_str(&format!(
            "(define-editor-command cmd{index} \"Runs command {index}.\" (pane count) \
               (let ((label (string-append \"cmd\" (number->string count)))) \
                 (cond ((< count 0) #f) \
                       ((= count {case}) label) \
                       (else (list pane label)))))\n"
        ));
    }
    source.push_str(&format!("(cmd{} 'pane 1)\n", MACRO_USES - 1));
    source
}

pub const WORKLOADS: &[Workload] = &[
    Workload {
        name: "fib 27",
        imports: "",
        definitions: "(define (fib n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))",
        steel: None,
        run: Run::Expression("(fib 27)"),
    },
    Workload {
        name: "tak 18 12 6 x10",
        imports: "",
        definitions: "
(define (tak x y z)
  (if (not (< y x)) z
      (tak (tak (- x 1) y z) (tak (- y 1) z x) (tak (- z 1) x y))))",
        steel: None,
        run: Run::Expression(
            "(let loop ((i 0) (r 0)) (if (= i 10) r (loop (+ i 1) (tak 18 12 6))))",
        ),
    },
    Workload {
        name: "sum-loop 5M",
        imports: "",
        definitions: "
(define (sum-loop n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) (+ acc i)))))",
        steel: None,
        run: Run::Expression("(sum-loop 5000000)"),
    },
    Workload {
        name: "queens 8 x5",
        imports: "",
        definitions: "
(define (ok? row dist placed)
  (if (null? placed) #t
      (and (not (= (car placed) (+ row dist)))
           (not (= (car placed) (- row dist)))
           (not (= (car placed) row))
           (ok? row (+ dist 1) (cdr placed)))))
(define (try-it x y z)
  (if (null? x)
      (if (null? y) 1 0)
      (+ (if (ok? (car x) 1 z) (try-it (append (cdr x) y) '() (cons (car x) z)) 0)
         (try-it (cdr x) (cons (car x) y) z))))
(define (queens n) (try-it (iota1 n) '() '()))",
        steel: None,
        run: Run::Expression("(let loop ((i 0) (r 0)) (if (= i 5) r (loop (+ i 1) (queens 8))))"),
    },
    Workload {
        name: "list map/reverse 300k",
        imports: "",
        definitions: "
(define (list-work n)
  (let* ((l (iota1 n))
         (m (map (lambda (x) (* x 2)) l))
         (r (reverse m)))
    (let loop ((l r) (acc 0))
      (if (null? l) acc (loop (cdr l) (+ acc (car l)))))))",
        steel: None,
        run: Run::Expression("(list-work 300000)"),
    },
    Workload {
        name: "closures 1M",
        imports: "",
        definitions: "
(define (make-adder k) (lambda (x) (+ x k)))
(define (closures n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) ((make-adder i) acc)))))",
        steel: None,
        run: Run::Expression("(closures 1000000)"),
    },
    Workload {
        name: "strings 100k",
        imports: "",
        definitions: "
(define (strings n)
  (let loop ((i 0) (parts '()))
    (if (= i n)
        (string-length (apply string-append parts))
        (loop (+ i 1) (cons (number->string i) parts)))))",
        steel: None,
        run: Run::Expression("(strings 100000)"),
    },
    Workload {
        name: "string-map 100k x10",
        imports: "",
        definitions: "
(define (string-map-rounds reps)
  (let ((s (make-string 100000 #\\a)))
    (let rep ((r 0) (total 0))
      (if (= r reps) total
          (let ((t (string-map char-upcase s)))
            (rep (+ r 1) (+ total (string-length t) (char->integer (string-ref t 99999)))))))))",
        steel: None,
        run: Run::Expression("(string-map-rounds 10)"),
    },
    Workload {
        name: "string-fold 100k x10",
        imports: "(srfi 152)",
        definitions: "
(define (code-sum c acc) (+ acc (char->integer c)))
(define (string-fold-rounds reps)
  (let ((s (make-string 100000 #\\a)))
    (let rep ((r 0) (total 0))
      (if (= r reps) total
          (rep (+ r 1) (string-fold code-sum total s))))))",
        steel: None,
        run: Run::Expression("(string-fold-rounds 10)"),
    },
    Workload {
        name: "string-ref loop 100k x10",
        imports: "",
        definitions: "
(define (code-sum c acc) (+ acc (char->integer c)))
(define (string-ref-rounds reps)
  (let ((s (make-string 100000 #\\a)))
    (let rep ((r 0) (total 0))
      (if (= r reps) total
          (rep (+ r 1)
               (let loop ((i 0) (acc total))
                 (if (= i 100000) acc (loop (+ i 1) (code-sum (string-ref s i) acc)))))))))",
        steel: None,
        run: Run::Expression("(string-ref-rounds 10)"),
    },
    Workload {
        name: "vectors 100k x20",
        imports: "",
        definitions: "
(define (vectors n reps)
  (let ((v (make-vector n 0)))
    (let rep ((r 0) (total 0))
      (if (= r reps) total
          (begin
            (let fill ((i 0)) (if (< i n) (begin (vector-set! v i (+ i r)) (fill (+ i 1)))))
            (rep (+ r 1)
                 (let sum ((i 0) (acc total))
                   (if (= i n) acc (sum (+ i 1) (+ acc (vector-ref v i)))))))))))",
        steel: None,
        run: Run::Expression("(vectors 100000 20)"),
    },
    Workload {
        name: "quicksort 100k",
        imports: "",
        definitions: "
(define (sort-list l)
  (if (null? l) '()
      (let ((p (car l)))
        (let split ((xs (cdr l)) (lo '()) (hi '()))
          (if (null? xs)
              (append (sort-list lo) (cons p (sort-list hi)))
              (if (< (car xs) p)
                  (split (cdr xs) (cons (car xs) lo) hi)
                  (split (cdr xs) lo (cons (car xs) hi))))))))
(define (pseudo n)
  (let loop ((i 0) (s 12345) (l '()))
    (if (= i n) l
        (let ((s2 (remainder (+ (* s 1103515245) 12345) 2147483648)))
          (loop (+ i 1) s2 (cons s2 l))))))
(define (sorting n) (car (sort-list (pseudo n))))",
        steel: None,
        run: Run::Expression("(sorting 100000)"),
    },
    Workload {
        name: "deep recursion 10k x100",
        imports: "",
        definitions: "
(define (count-down n) (if (= n 0) 0 (+ 1 (count-down (- n 1)))))
(define (deep reps)
  (let loop ((i 0) (r 0)) (if (= i reps) r (loop (+ i 1) (count-down 10000)))))",
        steel: None,
        run: Run::Expression("(deep 100)"),
    },
    Workload {
        name: "set! loop 2M",
        imports: "",
        definitions: "
(define (set-loop n)
  (let ((i 0) (acc 0))
    (let loop ()
      (if (< i n)
          (begin (set! acc (+ acc i)) (set! i (+ i 1)) (loop))))
    acc))",
        steel: None,
        run: Run::Expression("(set-loop 2000000)"),
    },
    Workload {
        name: "conditionals 200k",
        imports: "",
        definitions: "
(define seen (make-vector 2 0))
(define (kind x i)
  (cond ((and (string? x) (not (zero? i))) 1)
        ((or (symbol? x) (null? x)) 2)
        ((eqv? x i) 3)
        (else 0)))
(define (conditionals n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (let ((x (cond ((zero? (remainder i 3)) \"s\") ((even? i) 'y) (else i))))
          (when (and (positive? i) (not (string? x))) (vector-set! seen 0 i))
          (unless (or (negative? i) (symbol? x)) (vector-set! seen 1 i))
          (loop (+ i 1)
                (+ acc (+ (kind x i) (if (or (string? x) (symbol? x)) 1 0))))))))",
        steel: None,
        run: Run::Expression("(conditionals 200000)"),
    },
    Workload {
        name: "variadic + 1M",
        imports: "",
        definitions: "
(define (variadic n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc i 1)))))",
        steel: None,
        run: Run::Expression("(variadic 1000000)"),
    },
    Workload {
        name: "keyword calls 100k x3",
        imports: "",
        definitions: "
(define (request pane method params callback #:feature (feature 0)
                                             #:to (to 0)
                                             #:unavailable (unavailable 0)
                                             #:allow-stale (allow-stale 0)
                                             #:supersede (supersede 0)
                                             #:require-focus (require-focus 0)
                                             #:tracked (tracked 0))
  (+ pane method params callback feature to unavailable allow-stale supersede require-focus
     tracked))
(define (requests n)
  (let loop ((i 0) (sum 0))
    (if (= i n)
        sum
        (loop (+ i 1)
              (+ sum
                 (request i 1 2 3)
                 (request i 1 2 3 #:to 4 #:supersede 5)
                 (request i 1 2 3 #:tracked 7 #:require-focus 6 #:supersede 5 #:allow-stale 4
                          #:unavailable 3 #:to 2 #:feature 1))))))",
        steel: None,
        run: Run::Expression("(requests 100000)"),
    },
    Workload {
        name: "cadr 1M",
        imports: "",
        definitions: "
(define (cadrs n)
  (let ((l (list 1 2 3)))
    (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (cadr l)))))))",
        steel: None,
        run: Run::Expression("(cadrs 1000000)"),
    },
    Workload {
        name: "assoc 100 x200k",
        imports: "",
        definitions: "
(define (alist n)
  (let loop ((i n) (l '())) (if (= i 0) l (loop (- i 1) (cons (cons i (* i i)) l)))))
(define (lookups n)
  (let ((a (alist 100)))
    (let loop ((i 0) (acc 0))
      (if (= i n) acc
          (loop (+ i 1) (+ acc (cdr (assoc (+ 1 (remainder i 100)) a))))))))",
        steel: None,
        run: Run::Expression("(lookups 200000)"),
    },
    Workload {
        name: "vector-for-each 100k x20",
        imports: "",
        definitions: "
(define (vector-walks n reps)
  (let ((v (make-vector n 1)) (acc 0))
    (let rep ((r 0))
      (if (< r reps)
          (begin (vector-for-each (lambda (x) (set! acc (+ acc x))) v) (rep (+ r 1)))))
    acc))",
        steel: None,
        run: Run::Expression("(vector-walks 100000 20)"),
    },
    Workload {
        name: "map two lists 100k x10",
        imports: "",
        definitions: "
(define (map-pairs n reps)
  (let ((l (iota1 n)))
    (let rep ((r 0) (acc 0))
      (if (= r reps) acc
          (rep (+ r 1) (+ acc (length (map (lambda (x y) (+ x y)) l l))))))))",
        steel: None,
        run: Run::Expression("(map-pairs 100000 10)"),
    },
    Workload {
        name: "fold 100k x10",
        imports: "(srfi 1)",
        definitions: FOLD_ROUNDS,
        steel: Some(FOLD_ROUNDS),
        run: Run::Expression("(fold-rounds 100000 10)"),
    },
    Workload {
        name: "scheme fold 100k x10",
        imports: "",
        definitions: "
(define (scheme-fold kons knil list)
  (if (null? list) knil (scheme-fold kons (kons (car list) knil) (cdr list))))
(define (fold-rounds n reps)
  (let ((l (iota1 n)))
    (let rep ((r 0) (acc 0))
      (if (= r reps) acc
          (rep (+ r 1) (+ acc (scheme-fold (lambda (x a) (+ x a)) 0 l)))))))",
        steel: None,
        run: Run::Expression("(fold-rounds 100000 10)"),
    },
    Workload {
        name: "apply 500k",
        imports: "",
        definitions: "
(define (applies n)
  (let ((l (list 1 2 3 4 5)))
    (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (apply + l)))))))",
        steel: None,
        run: Run::Expression("(applies 500000)"),
    },
    Workload {
        name: "dynamic-wind 200k",
        imports: "",
        definitions: "
(define (winds n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (loop (+ i 1) (dynamic-wind (lambda () #f) (lambda () (+ acc 1)) (lambda () #f))))))",
        steel: None,
        run: Run::Expression("(winds 200000)"),
    },
    Workload {
        name: "parameterize 200k",
        imports: "",
        definitions: "
(define param (make-parameter 0))
(define (params n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) (parameterize ((param 1)) (+ acc (param)))))))",
        steel: None,
        run: Run::Expression("(params 200000)"),
    },
    Workload {
        name: "guard 200k",
        imports: "",
        definitions: "
(define (guards n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) (guard (e (#t (+ acc e))) (raise 1))))))",
        steel: None,
        run: Run::Expression("(guards 200000)"),
    },
    Workload {
        name: "native, 0 args 1M",
        imports: "(bench natives)",
        definitions: "
(define (natives0 n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (noop0))))))",
        steel: None,
        run: Run::Expression("(natives0 1000000)"),
    },
    Workload {
        name: "native, 1 arg 1M",
        imports: "(bench natives)",
        definitions: "
(define (natives1 n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (noop1 i))))))",
        steel: None,
        run: Run::Expression("(natives1 1000000)"),
    },
    Workload {
        name: "native, 3 args 1M",
        imports: "(bench natives)",
        definitions: "
(define (natives3 n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (noop3 i 1 2))))))",
        steel: None,
        run: Run::Expression("(natives3 1000000)"),
    },
    Workload {
        name: "native keyword calls 100k x3",
        imports: "(bench natives)",
        definitions: "
(define (native-requests n)
  (let loop ((i 0) (sum 0))
    (if (= i n)
        sum
        (loop (+ i 1)
              (+ sum
                 (native-request i 1 2 3)
                 (native-request i 1 2 3 #:to 4 #:supersede 5)
                 (native-request i 1 2 3 #:tracked 7 #:require-focus 6 #:supersede 5
                                 #:allow-stale 4 #:unavailable 3 #:to 2 #:feature 1))))))",
        steel: None,
        run: Run::Expression("(native-requests 100000)"),
    },
    Workload {
        name: "apply append 2000 lists x300",
        imports: "",
        definitions: "
(define append-lists (map list (iota1 2000)))
(define (append-many reps)
  (let loop ((i 0) (n 0))
    (if (= i reps) n (loop (+ i 1) (+ n (length (apply append append-lists)))))))",
        steel: None,
        run: Run::Expression("(append-many 300)"),
    },
    Workload {
        name: "merge sort 20k ordered + reversed",
        imports: "",
        definitions: "
(define (reverse-onto acc tail)
  (if (null? acc) tail (reverse-onto (cdr acc) (cons (car acc) tail))))
(define (merge-lists a b less?)
  (let loop ((a a) (b b) (acc '()))
    (cond ((null? a) (reverse-onto acc b))
          ((null? b) (reverse-onto acc a))
          ((less? (car b) (car a)) (loop a (cdr b) (cons (car b) acc)))
          (else (loop (cdr a) b (cons (car a) acc))))))
(define (merge-sort l less?)
  (let ((n (length l)))
    (if (< n 2) l
        (let split ((i (quotient n 2)) (front '()) (back l))
          (if (= i 0)
              (merge-lists (merge-sort (reverse front) less?) (merge-sort back less?) less?)
              (split (- i 1) (cons (car back) front) (cdr back)))))))
(define (span<? x y)
  (or (< (car x) (car y)) (and (= (car x) (car y)) (< (cdr x) (cdr y)))))
(define spans-ordered
  (let loop ((i 20000) (acc '()))
    (if (= i 0) acc (loop (- i 1) (cons (cons (quotient i 4) (remainder i 4)) acc)))))
(define spans-reversed (reverse spans-ordered))
(define (sort-spans)
  (+ (caar (merge-sort spans-ordered span<?)) (caar (merge-sort spans-reversed span<?))))",
        steel: None,
        run: Run::Expression("(sort-spans)"),
    },
    Workload {
        name: "list-sort 20k ordered + reversed",
        imports: "(srfi 132)",
        definitions: "
(define (span<? x y)
  (or (< (car x) (car y)) (and (= (car x) (car y)) (< (cdr x) (cdr y)))))
(define spans-ordered
  (let loop ((i 20000) (acc '()))
    (if (= i 0) acc (loop (- i 1) (cons (cons (quotient i 4) (remainder i 4)) acc)))))
(define spans-reversed (reverse spans-ordered))
(define (sort-spans)
  (+ (caar (list-sort span<? spans-ordered)) (caar (list-sort span<? spans-reversed))))",
        steel: Some(
            "
(define (span<? x y)
  (or (< (car x) (car y)) (and (= (car x) (car y)) (< (cdr x) (cdr y)))))
(define spans-ordered
  (let loop ((i 20000) (acc '()))
    (if (= i 0) acc (loop (- i 1) (cons (cons (quotient i 4) (remainder i 4)) acc)))))
(define spans-reversed (reverse spans-ordered))
(define (sort-spans)
  (+ (caar (sort spans-ordered span<?)) (caar (sort spans-reversed span<?))))",
        ),
        run: Run::Expression("(sort-spans)"),
    },
    Workload {
        name: "vector-find-median 100k random x5",
        imports: "(srfi 132)",
        definitions: "
(define keys
  (let ((v (make-vector 100001)))
    (let loop ((i 0) (x 12345))
      (if (= i 100001) v
          (begin
            (vector-set! v i x)
            (loop (+ i 1) (modulo (+ (* x 1103515245) 12345) 2147483648)))))))
(define (medians)
  (let loop ((r 0) (sum 0))
    (if (= r 5) sum (loop (+ r 1) (+ sum (vector-find-median < keys 0))))))",
        steel: None,
        run: Run::Expression("(medians)"),
    },
    Workload {
        name: "split lines 5k x5",
        imports: "",
        definitions: "
(define (split-lines text)
  (let ((end (string-length text)))
    (let loop ((i 0) (start 0) (lines '()))
      (cond ((= i end)
             (reverse (if (= start end) lines (cons (substring text start end) lines))))
            ((char=? (string-ref text i) #\\newline)
             (loop (+ i 1) (+ i 1) (cons (substring text start i) lines)))
            (else (loop (+ i 1) start lines))))))
(define (split-text reps)
  (let loop ((r 0) (n 0))
    (if (= r reps) n (loop (+ r 1) (+ n (length (split-lines markdown-text)))))))",
        steel: None,
        run: Run::Expression("(split-text 5)"),
    },
    Workload {
        name: "string-split lines 5k x5",
        imports: "(srfi 152)",
        definitions: "
(define (split-text reps)
  (let loop ((r 0) (n 0))
    (if (= r reps) n (loop (+ r 1) (+ n (length (string-split markdown-text \"\\n\")))))))",
        steel: Some(
            "
(define (split-text reps)
  (let loop ((r 0) (n 0))
    (if (= r reps) n (loop (+ r 1) (+ n (length (split-many markdown-text \"\\n\")))))))",
        ),
        run: Run::Expression("(split-text 5)"),
    },
    Workload {
        name: "string-contains 200k",
        imports: "(srfi 152)",
        definitions: "
(define (contains-count n)
  (let loop ((i 0) (found 0))
    (if (= i n) found
        (loop (+ i 1) (if (string-contains \"the quick brown fox\" \"q\") (+ found 1) found)))))",
        steel: None,
        run: Run::Expression("(contains-count 200000)"),
    },
    Workload {
        name: "words 5k lines x2",
        imports: "",
        definitions: "
(define (word-char? c) (or (char-alphabetic? c) (char-numeric? c) (char=? c #\\_)))
(define (words text)
  (let ((end (string-length text)))
    (let loop ((i 0) (start #f) (acc '()))
      (cond ((= i end)
             (if start (cons (string-downcase (substring text start end)) acc) acc))
            ((word-char? (string-ref text i)) (loop (+ i 1) (or start i) acc))
            (start (loop (+ i 1) #f (cons (string-downcase (substring text start i)) acc)))
            (else (loop (+ i 1) #f acc))))))
(define (count-words reps)
  (let loop ((r 0) (n 0))
    (if (= r reps) n (loop (+ r 1) (+ n (length (words markdown-text)))))))",
        steel: None,
        run: Run::Expression("(count-words 2)"),
    },
    Workload {
        name: "string->list round trip 5k lines x4",
        imports: "",
        definitions: "
(define (reverse-lines reps)
  (let rep ((r 0) (n 0))
    (if (= r reps) n
        (rep (+ r 1)
             (let loop ((l markdown-lines) (n n))
               (if (null? l) n
                   (loop (cdr l)
                         (+ n (string-length
                                (list->string (reverse (string->list (car l)))))))))))))",
        steel: None,
        run: Run::Expression("(reverse-lines 4)"),
    },
    Workload {
        name: "string port table 3000 rows x10",
        imports: "",
        definitions: "
(define (pad text width)
  (string-append text (make-string (- width (string-length text)) #\\space)))
(define (table-text rows)
  (let ((out (open-output-string)))
    (let loop ((i 0))
      (when (< i rows)
        (write-string \"| \" out)
        (write-string (pad (number->string i) 8) out)
        (write-string \" | \" out)
        (write-string (pad (number->string (* i i) 16) 12) out)
        (write-string \" | \" out)
        (write-string (pad (if (even? i) \"even\" \"odd\") 6) out)
        (write-string \" |\" out)
        (newline out)
        (loop (+ i 1))))
    (string-length (get-output-string out))))
(define (tables reps)
  (let loop ((r 0) (n 0)) (if (= r reps) n (loop (+ r 1) (+ n (table-text 3000))))))",
        steel: None,
        run: Run::Expression("(tables 10)"),
    },
    Workload {
        name: "write-char 1M",
        imports: "",
        definitions: "
(define (write-chars n)
  (let ((out (open-output-string)))
    (let loop ((i 0))
      (when (< i n)
        (write-char #\\a out)
        (loop (+ i 1))))
    (string-length (get-output-string out))))",
        steel: None,
        run: Run::Expression("(write-chars 1000000)"),
    },
    Workload {
        name: "records 500k",
        imports: "",
        definitions: "
(define-record-type cursor
  (make-cursor line column)
  cursor?
  (line cursor-line)
  (column cursor-column set-cursor-column!))
(define (cursors n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (let ((c (make-cursor i 0)))
          (set-cursor-column! c (+ (cursor-line c) 1))
          (loop (+ i 1) (+ acc (cursor-column c)))))))",
        steel: None,
        run: Run::Expression("(cursors 500000)"),
    },
    Workload {
        name: "assoc string keys 148 x50k",
        imports: "",
        definitions: "
(define (color-name i) (string-append \"color-\" (number->string i)))
(define color-table
  (let loop ((i 0) (acc '()))
    (if (= i 148) acc (loop (+ i 1) (cons (cons (color-name i) i) acc)))))
(define color-keys
  (let ((keys (make-vector 148)))
    (let loop ((i 0)) (when (< i 148) (vector-set! keys i (color-name i)) (loop (+ i 1))))
    keys))
(define (color-lookups n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (loop (+ i 1)
              (+ acc (cdr (assoc (vector-ref color-keys (remainder i 148)) color-table)))))))",
        steel: None,
        run: Run::Expression("(color-lookups 50000)"),
    },
    Workload {
        name: "hex numbers 200k",
        imports: "",
        definitions: "
(define (hex-byte n)
  (let ((digits (number->string n 16))) (if (< n 16) (string-append \"0\" digits) digits)))
(define (hex-round-trips n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (loop (+ i 1)
              (+ acc (string->number
                       (string-append (hex-byte (remainder i 256))
                                      (hex-byte (remainder (* i 7) 256)))
                       16))))))",
        steel: None,
        run: Run::Expression("(hex-round-trips 200000)"),
    },
    Workload {
        name: "hook fan-out 5 x100k",
        imports: "",
        definitions: "
(define hooks
  (list (lambda (pane start end) (- end start))
        (lambda arguments (length arguments))
        (lambda (pane . range) (apply + range))
        (lambda (pane start end) (if (< start end) 1 0))
        (lambda arguments (apply (lambda (pane start end) start) arguments))))
(define (fire-hooks n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (loop (+ i 1)
              (let fan ((remaining hooks) (acc acc))
                (if (null? remaining) acc
                    (fan (cdr remaining) (+ acc ((car remaining) 'pane i (+ i 10))))))))))",
        steel: None,
        run: Run::Expression("(fire-hooks 100000)"),
    },
    Workload {
        name: "error objects 200k",
        imports: "",
        definitions: "
(define (error-objects n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (loop (+ i 1)
              (+ acc (guard (e ((error-object? e) (length (error-object-irritants e))))
                       (error \"command failed\" i)))))))",
        steel: None,
        run: Run::Expression("(error-objects 200000)"),
    },
    Workload {
        name: "equal? 500 hunks x250",
        imports: "",
        definitions: "
(define (hunks n)
  (let loop ((i n) (acc '()))
    (if (= i 0) acc
        (loop (- i 1)
              (cons (list 'hunk i (vector i (+ i 3))
                          (string-append \"old line \" (number->string i)))
                    acc)))))
(define hunks-a (hunks 500))
(define hunks-b (hunks 500))
(define (compare-hunks n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) (if (equal? hunks-a hunks-b) (+ acc 1) acc)))))",
        steel: None,
        run: Run::Expression("(compare-hunks 250)"),
    },
    Workload {
        name: "read 2000 data rows x10",
        imports: "",
        definitions: "
(define data-text (rows->text))
(define (read-rows reps)
  (let rep ((r 0) (n 0))
    (if (= r reps) n
        (rep (+ r 1)
             (let ((in (open-input-string data-text)))
               (let loop ((n n)) (if (eof-object? (read in)) n (loop (+ n 1)))))))))",
        steel: None,
        run: Run::Expression("(read-rows 10)"),
    },
    Workload {
        name: "read-bytevector! 4M",
        imports: "",
        definitions: "
(define source-bytes (make-bytevector 4000000 7))
(define (read-chunks)
  (let ((in (open-input-bytevector source-bytes)) (buffer (make-bytevector 4096)))
    (let loop ((n 0))
      (let ((k (read-bytevector! buffer in)))
        (if (eof-object? k) n (loop (+ n k)))))))",
        steel: None,
        run: Run::Expression("(read-chunks)"),
    },
    Workload {
        name: "write 2000 data rows x10",
        imports: "",
        definitions: "
(define (write-rows reps)
  (let loop ((r 0) (n 0))
    (if (= r reps) n (loop (+ r 1) (+ n (string-length (rows->text)))))))",
        steel: None,
        run: Run::Expression("(write-rows 10)"),
    },
    Workload {
        name: "call from Rust 100k",
        imports: "",
        definitions: "(define (identity x) x)",
        steel: None,
        run: Run::RoundTrip,
    },
    Workload {
        name: "compile 2000 definitions",
        imports: "",
        definitions: "",
        steel: None,
        run: Run::Compile(compile_source),
    },
    Workload {
        name: "compile 1000 macro uses",
        imports: "",
        definitions: "
(define (register-command! name doc procedure) name)
(define-syntax define-editor-command
  (syntax-rules ()
    ((_ name doc (argument ...) body ...)
     (begin (define (name argument ...) body ...) (register-command! 'name doc name)))))",
        steel: None,
        run: Run::Compile(macro_source),
    },
    Workload {
        name: "1M live pairs, 3M churned",
        imports: "",
        definitions: "
(define (churn n)
  (let loop ((i 0)) (if (< i n) (begin (cons i i) (loop (+ i 1))))))
(define (live-set)
  (let ((keep (iota1 1000000)))
    (churn 3000000)
    (length keep)))",
        steel: None,
        run: Run::Expression("(live-set)"),
    },
    Workload {
        name: "mapping, string keys",
        imports: "(srfi 128) (srfi 146)",
        definitions: "
(define mapping-keys-text
  (let loop ((i 999) (acc '()))
    (if (< i 0) acc (loop (- i 1) (cons (string-append \"key-\" (number->string i)) acc)))))
(define (mapping-round)
  (let* ((comparator (make-default-comparator))
         (built (let insert ((keys mapping-keys-text) (m (mapping comparator)) (i 0))
                  (if (null? keys) m (insert (cdr keys) (mapping-set m (car keys) i) (+ i 1))))))
    (let look ((keys mapping-keys-text) (sum 0))
      (if (null? keys) sum (look (cdr keys) (+ sum (mapping-ref built (car keys))))))))
(define (mapping-rounds n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (mapping-round))))))",
        steel: None,
        run: Run::Expression("(mapping-rounds 20)"),
    },
    Workload {
        name: "hashmap, string keys",
        imports: "(srfi 128) (srfi 146 hash)",
        definitions: hashmap_row!(
            string_key!(),
            "(hashmap (make-default-comparator))",
            "hashmap-set",
            "hashmap-ref"
        ),
        steel: Some(hashmap_row!(
            string_key!(),
            "(hash)",
            "hash-insert",
            "hash-ref"
        )),
        run: Run::Expression("(hashmap-rounds 20)"),
    },
    Workload {
        name: "hashmap, symbol keys",
        imports: "(srfi 128) (srfi 146 hash)",
        definitions: hashmap_row!(
            symbol_key!(),
            "(hashmap (make-default-comparator))",
            "hashmap-set",
            "hashmap-ref"
        ),
        steel: Some(hashmap_row!(
            symbol_key!(),
            "(hash)",
            "hash-insert",
            "hash-ref"
        )),
        run: Run::Expression("(hashmap-rounds 20)"),
    },
    Workload {
        name: "hashmap constructor, 5 symbol keys x100k",
        imports: "(srfi 128) (srfi 146 hash)",
        definitions: "
(define comparator (make-default-comparator))
(define (build-rounds n)
  (let loop ((i 0) (acc 0))
    (if (= i n)
        acc
        (loop (+ i 1)
              (+ acc (hashmap-ref (hashmap comparator 'start-char i 'end-char (+ i 4)
                                           'scope \"ui.text\" 'reveal #f 'text \"x\")
                                  'end-char))))))",
        steel: Some(
            "
(define (build-rounds n)
  (let loop ((i 0) (acc 0))
    (if (= i n)
        acc
        (loop (+ i 1)
              (+ acc (hash-ref (hash 'start-char i 'end-char (+ i 4)
                                     'scope \"ui.text\" 'reveal #f 'text \"x\")
                               'end-char))))))",
        ),
        run: Run::Expression("(build-rounds 100000)"),
    },
    Workload {
        name: "set, string keys",
        imports: "(srfi 128) (srfi 113)",
        definitions: set_row!(
            string_key!(),
            "(set (make-default-comparator))",
            "set-adjoin",
            "set-contains?"
        ),
        steel: Some(set_row!(
            string_key!(),
            "(hashset)",
            "hashset-insert",
            "hashset-contains?"
        )),
        run: Run::Expression("(set-rounds 20)"),
    },
    Workload {
        name: "write mapping, hashmap of 2000 data rows x10",
        imports: "(srfi 128) (srfi 146) (srfi 146 hash)",
        definitions: "
(define data-mapping
  (let ((comparator (make-default-comparator)))
    (let loop ((rows data-rows) (m (mapping comparator)) (h (hashmap comparator)))
      (if (null? rows)
          (cons m h)
          (loop (cdr rows)
                (mapping-set m (cadr (car rows)) (car rows))
                (hashmap-set h (cadr (car rows)) (car rows)))))))
(define (write-collections reps)
  (let loop ((r 0) (n 0))
    (if (= r reps)
        n
        (let ((out (open-output-string)))
          (write (car data-mapping) out)
          (write (cdr data-mapping) out)
          (loop (+ r 1) (+ n (string-length (get-output-string out))))))))",
        steel: None,
        run: Run::Expression("(write-collections 10)"),
    },
    Workload {
        name: "20k live collections, 3M churned",
        imports: "(srfi 128) (srfi 113) (srfi 146) (srfi 146 hash)",
        definitions: "
(define (churn n)
  (let loop ((i 0)) (if (< i n) (begin (cons i i) (loop (+ i 1))))))
(define (live-collections)
  (let ((comparator (make-default-comparator)))
    (let build ((i 0) (keep '()))
      (if (< i 20000)
          (build (+ i 1)
                 (cons (list (mapping comparator i i) (hashmap comparator i i) (set comparator i))
                       keep))
          (begin (churn 3000000) (length keep))))))",
        steel: None,
        run: Run::Expression("(live-collections)"),
    },
];
