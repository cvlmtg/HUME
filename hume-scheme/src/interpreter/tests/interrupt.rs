use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use super::*;
use crate::Interrupter;

/// What the natives of [`interrupting`] reach: the interrupter of their
/// interpreter, how many times `after!` ran, and where `started!` signals.
struct Probe {
    interrupter: Interrupter,
    afters: usize,
    started: Option<Sender<()>>,
}

/// How many iterations or calls a loop or recursion makes when it misses
/// the interrupt, so the test fails rather than hangs.
const LONG: usize = 200_000;

/// More instructions and native calls than a run makes past the interrupt
/// it meets.
const STOPPED: usize = 1_000;

/// An interpreter that imports `(stop!)`, which interrupts it, `(after!)`,
/// which counts its calls, and `(started!)`, which signals the thread
/// [`stop_once_started`] started, with its probe.
/// Each procedure it defines interrupts it once its count reaches 10, from
/// inside its loop or recursion.
fn interrupting() -> (Interpreter<Owned<Probe>>, Probe) {
    let mut interpreter = Interpreter::<Owned<Probe>>::default();
    let mut probe = Probe {
        interrupter: interpreter.interrupter(),
        afters: 0,
        started: None,
    };
    import_natives(
        &mut interpreter,
        &mut probe,
        &[
            Native::<Owned<Probe>>::new("stop!", Arity::Exactly(0), |probe, _, _| {
                probe.interrupter.interrupt();
                Ok(Value::Unspecified)
            }),
            Native::<Owned<Probe>>::new("after!", Arity::Exactly(0), |probe, _, _| {
                probe.afters += 1;
                Ok(Value::Unspecified)
            }),
            Native::<Owned<Probe>>::new("started!", Arity::Exactly(0), |probe, _, _| {
                let started = probe
                    .started
                    .as_ref()
                    .expect("a thread waits for the start");
                started.send(()).expect("the stopping thread waits");
                Ok(Value::Unspecified)
            }),
        ],
    );
    let definitions = format!(
        "(import (srfi 128) (srfi 113) (srfi 1) (srfi 132) (srfi 152)) \
         (define n {LONG}) \
         (define (self-tail i) \
           (if (= i 10) (stop!)) \
           (if (< i n) (self-tail (+ i 1)) 'finished)) \
         (define (ping i) (if (= i 10) (stop!)) (if (< i n) (pong (+ i 1)) 'finished)) \
         (define (pong i) (ping i)) \
         (define (deep i) (if (= i 10) (stop!)) (if (= i 50000) 0 (+ 1 (deep (+ i 1))))) \
         (define long-list (let build ((i n) (l '())) (if (= i 0) l (build (- i 1) (cons i l))))) \
         (define long-string (make-string n #\\a)) \
         (define long-set (list->set (make-default-comparator) (list-tail long-list (- n 10000))))"
    );
    eval_in(&mut interpreter, &mut probe, &definitions);
    (interpreter, probe)
}

/// How evaluating `source` ends, how many instructions it dispatched and
/// natives it called, and the probe.
fn interrupted_run(source: &str) -> (Result<Value, Halt>, usize, Probe) {
    let (mut interpreter, mut probe) = interrupting();
    let stats = &interpreter.vm.stats;
    let before = stats.dispatched + stats.native_calls;
    let outcome = detached(interpreter.eval(&mut probe, SOURCE_NAME, source));
    assert!(interpreter.vm.is_idle(), "{source}");
    let stats = &interpreter.vm.stats;
    let work = stats.dispatched + stats.native_calls - before;
    (outcome, work, probe)
}

#[test]
fn an_interrupt_stops_every_kind_of_unbounded_run_where_it_is() {
    let failures = [
        "(let loop ((i 0)) (if (= i 10) (stop!)) (if (< i n) (loop (+ i 1)) 'finished))",
        "(let loop ((i 0)) (if (= i 10) (stop!)) (if (= i n) 'finished (loop (+ i 1))))",
        "(do ((i 0 (+ i 1))) ((= i n) 'finished) (if (= i 10) (stop!)))",
        "(self-tail 0)",
        "(ping 0)",
        "(deep 0)",
        "(map (lambda (x) (if (= x 10) (stop!)) x) long-list)",
        "(let () (stop!) (set-count odd? long-set))",
        "(fold (lambda (x acc) (if (= x 10) (stop!)) (+ x acc)) 0 long-list)",
        "(let () (stop!) (fold + 0 long-list))",
        "(filter (lambda (x) (if (= x 10) (stop!)) #t) long-list)",
        "(let () (stop!) (filter odd? long-list))",
        "(any (lambda (x) (if (= x 10) (stop!)) #f) long-list)",
        "(let () (stop!) (delete-duplicates (list-tail long-list (- n 10000))))",
        "(append-map (lambda (x) (if (= x 10) (stop!)) (list x)) long-list)",
        "(lset-union (lambda (a b) (if (= a 10) (stop!)) (= a b)) long-list long-list)",
        "(let () (stop!) (lset-difference eq? long-list long-list))",
        "(list-sort (lambda (a b) (if (= a 10) (stop!)) (< a b)) long-list)",
        "(let () (stop!) (list-sort < long-list))",
        "(vector-sort! (lambda (a b) (if (= a 10) (stop!)) (< a b)) (list->vector long-list))",
        "(list-sorted? (lambda (a b) (if (= a 10) (stop!)) #f) long-list)",
        "(list-merge (lambda (a b) (if (= a 10) (stop!)) (< a b)) long-list long-list)",
        "(let () (stop!) (list-merge < long-list long-list))",
        "(list-delete-neighbor-dups (lambda (a b) (if (= a 10) (stop!)) #f) long-list)",
        "(let () (stop!) (list-delete-neighbor-dups = long-list))",
        "(vector-select! (lambda (a b) (if (or (= a 10) (= b 10)) (stop!)) (< a b)) (list->vector long-list) 5)",
        "(let () (stop!) (vector-select! < (list->vector long-list) 5))",
        "(vector-separate! (lambda (a b) (if (or (= a 10) (= b 10)) (stop!)) (< a b)) (list->vector long-list) 5)",
        "(let () (stop!) (vector-separate! < (list->vector long-list) 5))",
        "(vector-find-median (lambda (a b) (if (or (= a 10) (= b 10)) (stop!)) (< a b)) (list->vector long-list) 0)",
        "(let () (stop!) (vector-find-median < (list->vector long-list) 0))",
        "(vector-find-median! (lambda (a b) (if (or (= a 10) (= b 10)) (stop!)) (< a b)) (list->vector long-list) 0)",
        "(let () (stop!) (vector-find-median! < (list->vector long-list) 0))",
        "(let ((calls 0)) (string-count long-string (lambda (c) (set! calls (+ calls 1)) (if (= calls 10) (stop!)) #t)))",
        "(let () (stop!) (string-count long-string char-alphabetic?))",
        "(let ((calls 0)) (string-fold (lambda (c acc) (set! calls (+ calls 1)) (if (= calls 10) (stop!)) acc) 0 long-string))",
        "(let () (stop!) (string-fold (lambda (c acc) acc) 0 long-string))",
        "(let ((calls 0)) (string-filter (lambda (c) (set! calls (+ calls 1)) (if (= calls 10) (stop!)) #t) long-string))",
        "(let () (stop!) (string-filter char-alphabetic? long-string))",
        "(guard (e (#t 'caught)) (self-tail 0))",
        "(with-exception-handler (lambda (e) 'handled) (lambda () (self-tail 0)))",
    ]
    .into_iter()
    .filter_map(|source| {
        let (outcome, work, _) = interrupted_run(source);
        let stopped = matches!(outcome, Err(Halt::Interrupted)) && work < STOPPED;
        (!stopped).then(|| format!("{source}: {outcome:?} after {work} steps"))
    })
    .collect::<Vec<_>>();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn an_interrupt_runs_no_after_thunk() {
    let (outcome, _, probe) = interrupted_run(
        "(dynamic-wind (lambda () #f) (lambda () (self-tail 0)) (lambda () (after!)))",
    );
    assert!(matches!(outcome, Err(Halt::Interrupted)), "{outcome:?}");
    assert_eq!(probe.afters, 0);
}

#[test]
fn an_interrupt_holds_until_it_is_cleared() {
    let (mut interpreter, mut probe) = interrupting();
    let car = eval_in(&mut interpreter, &mut probe, "car");
    let car = interpreter.root(car);
    let pair = eval_in(&mut interpreter, &mut probe, "'(1 2)");
    let pair = interpreter.root(pair);
    for source in ["(self-tail 0)", "(+ 1 2)"] {
        let outcome = detached(interpreter.eval(&mut probe, SOURCE_NAME, source));
        assert!(
            matches!(outcome, Err(Halt::Interrupted)),
            "{source}: {outcome:?}"
        );
    }
    let outcome = detached(interpreter.call(&mut probe, &car, &[&pair]));
    assert!(matches!(outcome, Err(Halt::Interrupted)), "{outcome:?}");

    interpreter.clear_interrupt();
    let value = eval_in(&mut interpreter, &mut probe, "(self-tail 11)");
    assert_eq!(written(&interpreter, value), "finished");
}

/// A thread that interrupts `interpreter` once its run calls `(started!)`.
fn stop_once_started(interpreter: &Interpreter<Owned<Probe>>, probe: &mut Probe) -> JoinHandle<()> {
    let (sender, receiver) = mpsc::channel();
    probe.started = Some(sender);
    let interrupter = interpreter.interrupter();
    thread::spawn(move || {
        receiver.recv().expect("the run calls started!");
        interrupter.interrupt();
    })
}

/// Waits for `stopper` to end, which it does at once if the run never
/// called `(started!)`.
fn join_stopper(probe: &mut Probe, stopper: JoinHandle<()>) {
    probe.started = None;
    stopper.join().expect("the stopping thread ends");
}

#[test]
fn another_thread_interrupts_a_running_loop() {
    let (mut interpreter, mut probe) = interrupting();
    let dispatched = interpreter.vm.stats.dispatched;
    let stopper = stop_once_started(&interpreter, &mut probe);
    let outcome = detached(interpreter.eval(
        &mut probe,
        SOURCE_NAME,
        "(started!) \
         (let outer ((k 0)) \
           (if (< k 100) \
               (begin (let inner ((i 0)) (if (< i n) (inner (+ i 1)))) (outer (+ k 1))) \
               'finished))",
    ));
    join_stopper(&mut probe, stopper);
    assert!(matches!(outcome, Err(Halt::Interrupted)), "{outcome:?}");
    let work = interpreter.vm.stats.dispatched - dispatched;
    assert!(work < 100 * LONG, "ran on for {work} steps");
}

#[test]
fn another_thread_interrupts_a_running_fold() {
    let (mut interpreter, mut probe) = interrupting();
    let dispatched = interpreter.vm.stats.dispatched;
    let stopper = stop_once_started(&interpreter, &mut probe);
    let outcome = detached(interpreter.eval(
        &mut probe,
        SOURCE_NAME,
        "(started!) \
         (let outer ((k 0)) \
           (if (< k 100) (begin (fold + 0 long-list) (outer (+ k 1))) 'finished))",
    ));
    join_stopper(&mut probe, stopper);
    assert!(matches!(outcome, Err(Halt::Interrupted)), "{outcome:?}");
    let work = interpreter.vm.stats.dispatched - dispatched;
    assert!(work < 100 * LONG, "ran on for {work} steps");
}

#[test]
fn another_thread_interrupts_a_running_string_count() {
    let (mut interpreter, mut probe) = interrupting();
    let dispatched = interpreter.vm.stats.dispatched;
    let stopper = stop_once_started(&interpreter, &mut probe);
    let outcome = detached(interpreter.eval(
        &mut probe,
        SOURCE_NAME,
        "(started!) \
         (let outer ((k 0)) \
           (if (< k 100) \
               (begin (string-count long-string char-alphabetic?) (outer (+ k 1))) \
               'finished))",
    ));
    join_stopper(&mut probe, stopper);
    assert!(matches!(outcome, Err(Halt::Interrupted)), "{outcome:?}");
    let work = interpreter.vm.stats.dispatched - dispatched;
    assert!(work < 100 * LONG, "ran on for {work} steps");
}

#[test]
fn another_thread_interrupts_a_running_sort() {
    let (mut interpreter, mut probe) = interrupting();
    let dispatched = interpreter.vm.stats.dispatched;
    let stopper = stop_once_started(&interpreter, &mut probe);
    let outcome = detached(interpreter.eval(
        &mut probe,
        SOURCE_NAME,
        "(let ((begun #f)) \
           (list-sort \
             (lambda (a b) (if (not begun) (begin (set! begun #t) (started!))) (> a b)) \
             long-list) \
           'finished)",
    ));
    join_stopper(&mut probe, stopper);
    assert!(matches!(outcome, Err(Halt::Interrupted)), "{outcome:?}");
    let work = interpreter.vm.stats.dispatched - dispatched;
    assert!(work < 100 * LONG, "ran on for {work} steps");
}

#[test]
fn another_thread_interrupts_a_print_between_two_of_its_rounds() {
    let (mut interpreter, mut probe) = interrupting();
    eval_in(
        &mut interpreter,
        &mut probe,
        "(define port (open-output-string)) \
         (define tower (let build ((i 0) (t '())) (if (= i 22) t (build (+ i 1) (cons t t)))))",
    );
    let stopper = stop_once_started(&interpreter, &mut probe);
    let outcome = detached(interpreter.eval(
        &mut probe,
        SOURCE_NAME,
        "(started!) (write-simple tower port)",
    ));
    join_stopper(&mut probe, stopper);
    assert!(matches!(outcome, Err(Halt::Interrupted)), "{outcome:?}");
    interpreter.clear_interrupt();
    let written = eval_in(
        &mut interpreter,
        &mut probe,
        "(string-length (get-output-string port))",
    );
    // The whole text holds an opening parenthesis for each of the 2^22
    // leaves of the tower's unfolding.
    assert!(
        as_fixnum(written) < 1 << 22,
        "{written:?} characters written"
    );
}
