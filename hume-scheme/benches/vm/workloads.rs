//! The workloads the VM benchmarks time. A runner evaluates [`COMMON`], then
//! the definitions of the workloads it runs, then times each one's run.

/// Definitions several workloads use.
pub const COMMON: &str = "
(define (iota1 n) (let loop ((i n) (l '())) (if (= i 0) l (loop (- i 1) (cons i l)))))
";

/// How many times [`Run::RoundTrip`] calls `identity` from Rust.
pub const ROUND_TRIPS: i64 = 100_000;

/// How many definitions [`compile_source`] holds.
const COMPILED_DEFINITIONS: usize = 2_000;

pub struct Workload {
    pub name: &'static str,
    /// What the workload's run needs defined, after [`COMMON`].
    pub definitions: &'static str,
    pub run: Run,
}

pub enum Run {
    /// Evaluating an expression.
    Expression(&'static str),
    /// Evaluating an expression that calls the natives a runner defines
    /// first: `noop0` returns 1, `noop1` its argument and `noop3` its first
    /// argument.
    Natives(&'static str),
    /// [`ROUND_TRIPS`] calls from Rust of `identity` with their index.
    RoundTrip,
    /// Evaluating [`compile_source`].
    Compile,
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

pub const WORKLOADS: &[Workload] = &[
    Workload {
        name: "fib 27",
        definitions: "(define (fib n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))",
        run: Run::Expression("(fib 27)"),
    },
    Workload {
        name: "tak 18 12 6 x10",
        definitions: "
(define (tak x y z)
  (if (not (< y x)) z
      (tak (tak (- x 1) y z) (tak (- y 1) z x) (tak (- z 1) x y))))",
        run: Run::Expression(
            "(let loop ((i 0) (r 0)) (if (= i 10) r (loop (+ i 1) (tak 18 12 6))))",
        ),
    },
    Workload {
        name: "sum-loop 5M",
        definitions: "
(define (sum-loop n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) (+ acc i)))))",
        run: Run::Expression("(sum-loop 5000000)"),
    },
    Workload {
        name: "queens 8 x5",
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
        run: Run::Expression("(let loop ((i 0) (r 0)) (if (= i 5) r (loop (+ i 1) (queens 8))))"),
    },
    Workload {
        name: "list map/reverse 300k",
        definitions: "
(define (list-work n)
  (let* ((l (iota1 n))
         (m (map (lambda (x) (* x 2)) l))
         (r (reverse m)))
    (let loop ((l r) (acc 0))
      (if (null? l) acc (loop (cdr l) (+ acc (car l)))))))",
        run: Run::Expression("(list-work 300000)"),
    },
    Workload {
        name: "closures 1M",
        definitions: "
(define (make-adder k) (lambda (x) (+ x k)))
(define (closures n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) ((make-adder i) acc)))))",
        run: Run::Expression("(closures 1000000)"),
    },
    Workload {
        name: "strings 100k",
        definitions: "
(define (strings n)
  (let loop ((i 0) (parts '()))
    (if (= i n)
        (string-length (apply string-append parts))
        (loop (+ i 1) (cons (number->string i) parts)))))",
        run: Run::Expression("(strings 100000)"),
    },
    Workload {
        name: "vectors 100k x20",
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
        run: Run::Expression("(vectors 100000 20)"),
    },
    Workload {
        name: "quicksort 100k",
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
        run: Run::Expression("(sorting 100000)"),
    },
    Workload {
        name: "deep recursion 10k x100",
        definitions: "
(define (count-down n) (if (= n 0) 0 (+ 1 (count-down (- n 1)))))
(define (deep reps)
  (let loop ((i 0) (r 0)) (if (= i reps) r (loop (+ i 1) (count-down 10000)))))",
        run: Run::Expression("(deep 100)"),
    },
    Workload {
        name: "set! loop 2M",
        definitions: "
(define (set-loop n)
  (let ((i 0) (acc 0))
    (let loop ()
      (if (< i n)
          (begin (set! acc (+ acc i)) (set! i (+ i 1)) (loop))))
    acc))",
        run: Run::Expression("(set-loop 2000000)"),
    },
    Workload {
        name: "variadic + 1M",
        definitions: "
(define (variadic n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc i 1)))))",
        run: Run::Expression("(variadic 1000000)"),
    },
    Workload {
        name: "cadr 1M",
        definitions: "
(define (cadrs n)
  (let ((l (list 1 2 3)))
    (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (cadr l)))))))",
        run: Run::Expression("(cadrs 1000000)"),
    },
    Workload {
        name: "assoc 100 x200k",
        definitions: "
(define (alist n)
  (let loop ((i n) (l '())) (if (= i 0) l (loop (- i 1) (cons (cons i (* i i)) l)))))
(define (lookups n)
  (let ((a (alist 100)))
    (let loop ((i 0) (acc 0))
      (if (= i n) acc
          (loop (+ i 1) (+ acc (cdr (assoc (+ 1 (remainder i 100)) a))))))))",
        run: Run::Expression("(lookups 200000)"),
    },
    Workload {
        name: "vector-for-each 100k x20",
        definitions: "
(define (vector-walks n reps)
  (let ((v (make-vector n 1)) (acc 0))
    (let rep ((r 0))
      (if (< r reps)
          (begin (vector-for-each (lambda (x) (set! acc (+ acc x))) v) (rep (+ r 1)))))
    acc))",
        run: Run::Expression("(vector-walks 100000 20)"),
    },
    Workload {
        name: "map two lists 100k x10",
        definitions: "
(define (map-pairs n reps)
  (let ((l (iota1 n)))
    (let rep ((r 0) (acc 0))
      (if (= r reps) acc
          (rep (+ r 1) (+ acc (length (map (lambda (x y) (+ x y)) l l))))))))",
        run: Run::Expression("(map-pairs 100000 10)"),
    },
    Workload {
        name: "apply 500k",
        definitions: "
(define (applies n)
  (let ((l (list 1 2 3 4 5)))
    (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (apply + l)))))))",
        run: Run::Expression("(applies 500000)"),
    },
    Workload {
        name: "dynamic-wind 200k",
        definitions: "
(define (winds n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc
        (loop (+ i 1) (dynamic-wind (lambda () #f) (lambda () (+ acc 1)) (lambda () #f))))))",
        run: Run::Expression("(winds 200000)"),
    },
    Workload {
        name: "parameterize 200k",
        definitions: "
(define param (make-parameter 0))
(define (params n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) (parameterize ((param 1)) (+ acc (param)))))))",
        run: Run::Expression("(params 200000)"),
    },
    Workload {
        name: "guard 200k",
        definitions: "
(define (guards n)
  (let loop ((i 0) (acc 0))
    (if (= i n) acc (loop (+ i 1) (guard (e (#t (+ acc e))) (raise 1))))))",
        run: Run::Expression("(guards 200000)"),
    },
    Workload {
        name: "native, 0 args 1M",
        definitions: "
(define (natives0 n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (noop0))))))",
        run: Run::Natives("(natives0 1000000)"),
    },
    Workload {
        name: "native, 1 arg 1M",
        definitions: "
(define (natives1 n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (noop1 i))))))",
        run: Run::Natives("(natives1 1000000)"),
    },
    Workload {
        name: "native, 3 args 1M",
        definitions: "
(define (natives3 n)
  (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc (noop3 i 1 2))))))",
        run: Run::Natives("(natives3 1000000)"),
    },
    Workload {
        name: "call from Rust 100k",
        definitions: "(define (identity x) x)",
        run: Run::RoundTrip,
    },
    Workload {
        name: "compile 2000 definitions",
        definitions: "",
        run: Run::Compile,
    },
    Workload {
        name: "1M live pairs, 3M churned",
        definitions: "
(define (churn n)
  (let loop ((i 0)) (if (< i n) (begin (cons i i) (loop (+ i 1))))))
(define (live-set)
  (let ((keep (iota1 1000000)))
    (churn 3000000)
    (length keep)))",
        run: Run::Expression("(live-set)"),
    },
];
