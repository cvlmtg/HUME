use super::*;
use crate::compiler::IncludeResolver;
use crate::interpreter::Interpreter;
use crate::printer::PrintMode;
use crate::symbol::SymbolTable;
use crate::testing::{
    SOURCE_NAME, add1, as_pair, assert_values, at, compile_source, eval, eval_error, nth, printed,
    read_sole, span_of, top_level,
};

/// The plain symbol of each element `stx`'s spine walk yields. Panics on an
/// element that is not an identifier.
fn element_names(stx: &Stx, heap: &Heap) -> Vec<Symbol> {
    stx.spine(heap)
        .map(|element| {
            element
                .stx
                .identifier()
                .expect("every element is an identifier")
                .plain()
        })
        .collect()
}

#[test]
fn stx_traversal_spans_both_shapes() {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let (_, tail) = read_sole("(b c)", &mut heap, &mut symbols);
    let [a, b, c] = ["a", "b", "c"].map(|name| symbols.intern(name));
    let list = Stx::list(vec![Stx::of(Value::Symbol(a))], Stx::of(tail));
    assert_eq!(element_names(&list, &heap), [a, b, c]);
    assert_eq!(list.length_if_proper(&heap), Some(3));
    let holders: Vec<Option<PairHandle>> =
        list.spine(&heap).map(|element| element.holder).collect();
    let second = as_pair(heap.cdr(as_pair(tail)));
    assert_eq!(holders, [None, Some(as_pair(tail)), Some(second)]);

    for source in ["#0=(b . #0#)", "(b c . #0=(d e . #0#))", "(b . c)"] {
        let (_, tail) = read_sole(source, &mut heap, &mut symbols);
        let list = Stx::list(vec![Stx::of(Value::Symbol(a))], Stx::of(tail));
        assert_eq!(list.length_if_proper(&heap), None, "{source}");
        assert_eq!(Stx::of(tail).length_if_proper(&heap), None, "{source}");
    }
}

/// An identifier inserted by an expansion of a macro that an expansion
/// defined is an alias of an alias, one link per level of such nesting.
#[test]
fn a_million_long_alias_chain_drops() {
    let mut heap = Heap::default();
    let sight = Sight {
        visible: 0,
        environment: heap.alloc_environment(Environment::open()),
    };
    let mut identifier = Identifier::Symbol(Symbol::QUOTE);
    for _ in 0..crate::testing::MILLION {
        identifier = Identifier::lexical(identifier, sight);
    }
    assert_eq!(identifier.plain(), Symbol::QUOTE);
    drop(identifier);
}

#[test]
fn to_datum_reuses_reader_data_and_plains_aliases() {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let (_, datum) = read_sole("(a (b) c)", &mut heap, &mut symbols);
    assert_eq!(as_pair(Stx::of(datum).to_datum(&mut heap)), as_pair(datum));

    let x = symbols.intern("x");
    let alias = Stx::Identifier(Identifier::primitive(x));
    let inner = Stx::list(vec![alias.clone()], Stx::of(Value::EmptyList));
    let outer = Stx::list(vec![alias, inner], Stx::of(datum));
    let converted = as_pair(outer.to_datum(&mut heap));
    assert!(matches!(heap.car(converted), Value::Symbol(symbol) if symbol == x));
    let rest = as_pair(heap.cdr(converted));
    let nested = as_pair(heap.car(rest));
    assert!(matches!(heap.car(nested), Value::Symbol(symbol) if symbol == x));
    assert!(matches!(heap.cdr(nested), Value::EmptyList));
    assert_eq!(as_pair(heap.cdr(rest)), as_pair(datum));
}

/// Runs `test` on an expander over a fresh heap and top-level state, once
/// each of `definitions` is compiled, with the form `source` reads to and
/// the symbols it interned.
fn with_expander<T>(
    definitions: &[&str],
    source: &str,
    resolver: Option<Box<IncludeResolver>>,
    test: impl FnOnce(Expander<'_>, Stx) -> T,
) -> T {
    let (mut heap, mut symbols, mut top) = top_level();
    for definition in definitions {
        let compilation = compile_source(definition, &mut heap, &mut symbols, &mut top);
        assert!(compilation.result.is_ok(), "{definition} does not compile");
    }
    let (reader, datum) = read_sole(source, &mut heap, &mut symbols);
    let name: Rc<str> = Rc::from(SOURCE_NAME);
    top.include_resolver = resolver;
    let environment = top.interaction();
    let expander = Expander::new(
        &mut heap,
        Origin::Text {
            spans: reader.spans(),
            source: &name,
        },
        &mut top,
        environment,
        &mut symbols,
    );
    test(expander, Stx::of(datum))
}

/// The `write` text of the data `stx` stands for.
fn written(expander: &mut Expander<'_>, stx: &Stx) -> String {
    let datum = stx.to_datum(expander.heap);
    printed(expander.heap, expander.symbols, datum, PrintMode::Write)
}

/// Rewrites every derived form and macro use in `form`, one step at a
/// time, until only core forms and applications are left, and returns how
/// many rewrites that took. A list whose head denotes no core form or
/// macro is an application.
fn rewrite_to_core_heads(expander: &mut Expander<'_>, form: Stx) -> usize {
    let mut rewrites = 0;
    // The variables the output binds, which name procedures where they
    // head a list.
    let mut bound: FxHashSet<Identifier> = FxHashSet::default();
    let mut pending = vec![form];
    while let Some(form) = pending.pop() {
        let Some(head) = form.car(expander.heap) else {
            continue;
        };
        let denotation = head
            .identifier()
            .filter(|head| !bound.contains(head))
            .map(|head| {
                let sight = Sight {
                    visible: 0,
                    environment: expander.environment,
                };
                expander.denote(head, sight)
            });
        let core = match denotation {
            Some(Denotation::Top {
                binding: environment::Binding::Core(core),
                ..
            }) => Some(core),
            _ => None,
        };
        if matches!(
            denotation,
            Some(
                Denotation::Keyword { .. }
                    | Denotation::Top {
                        binding: environment::Binding::Macro(_),
                        ..
                    }
            )
        ) || core.and_then(derived::rewrite).is_some()
        {
            let rewritten = expander
                .expand_once(form)
                .unwrap_or_else(|error| panic!("a rewrite fails: {error:?}"));
            rewrites += 1;
            pending.push(rewritten);
            continue;
        }
        // The elements that are forms: not a quotation's datum, a lambda's
        // formals or the variable a `set!` or `define` assigns.
        let second = form.spine(expander.heap).nth(1).map(|element| element.stx);
        let first = match (core, second) {
            (Some(Core::Quote), _) => continue,
            (Some(Core::Lambda), Some(formals)) => {
                let mut spine = formals.spine(expander.heap);
                let names: Vec<Stx> = spine.by_ref().map(|element| element.stx).collect();
                let rest = spine.rest();
                bound.extend(
                    names
                        .iter()
                        .chain([&rest])
                        .filter_map(Stx::identifier)
                        .cloned(),
                );
                2
            }
            (Some(Core::Define), Some(target)) => {
                bound.extend(target.identifier().cloned());
                2
            }
            (Some(Core::Lambda | Core::Set | Core::Define), _) => 2,
            (Some(_), _) => 1,
            (None, _) => 0,
        };
        pending.extend(
            form.spine(expander.heap)
                .skip(first)
                .map(|element| element.stx),
        );
    }
    rewrites
}

#[test]
fn derived_forms_rewrite_to_core_heads() {
    for (source, rewrites) in [
        ("(let ((x 1) (y 2)) x y)", 1),
        ("(let loop ((x 1)) (loop x))", 2),
        ("(let* ((x 1) (y x)) y)", 3),
        ("(letrec ((x 1) (y 2)) y)", 2),
        ("(letrec* ((x 1)) x)", 1),
        ("(and a b c)", 3),
        ("(or a b (and c d))", 5),
        ("(when a b c)", 1),
        ("(unless a b)", 1),
        ("(let ((x (when a (or b c)))) (and x))", 5),
        ("(cond (a 1) (else 2))", 2),
        ("(cond (a) (b => f))", 4),
        ("(case k ((1) a) (else b))", 1),
        ("(do ((i 0 (f i))) ((g i) i) (h))", 3),
        ("`(1 ,(and a b))", 3),
        ("(cond-expand (no-such-feature 1) (else (when a b)))", 2),
    ] {
        let count = with_expander(&[], source, None, |mut expander, form| {
            rewrite_to_core_heads(&mut expander, form)
        });
        assert_eq!(count, rewrites, "{source}");
    }
    for (source, rewritten) in [
        ("(when t a b)", "(if t (begin a b))"),
        ("(unless t a)", "(if t (if #f #f) (begin a))"),
        ("(and a b)", "(if a (and b) #f)"),
        ("(let ((x 1) (y 2)) y)", "((lambda (x y) y) 1 2)"),
        ("(let* ((x 1) (y 2)) y)", "(let ((x 1)) (let ((y 2)) y))"),
        ("(let* () y)", "(let () y)"),
        (
            "(let loop ((x 1)) x)",
            "((let () (define loop (lambda (x) x)) loop) 1)",
        ),
        (
            "(letrec* ((x 1)) x)",
            "((lambda () (define x 1) ((lambda () x))))",
        ),
        ("(cond (a 1) (else 2))", "(if a (begin 1) (cond (else 2)))"),
        ("(cond (a) (b 1))", "(or a (cond (b 1)))"),
        (
            "(cond (a => f))",
            "((lambda (=>) (if => (f =>) (if #f #f))) a)",
        ),
        ("(cond (a 1))", "(if a (begin 1) (if #f #f))"),
        ("(cond (else 1 2))", "(begin 1 2)"),
        (
            "(case k ((1 2) a) (else b))",
            "((lambda (case) (if (memv case (quote (1 2))) (begin a) (begin b))) k)",
        ),
        (
            "(do ((i 0 (f i)) (j 1)) ((g i) i) (h))",
            "(let do ((i 0) (j 1)) (if (g i) (begin i) (begin (h) (do (f i) j))))",
        ),
        (
            "(do ((i 0)) (#t))",
            "(let do ((i 0)) (if #t (if #f #f) (begin (do i))))",
        ),
        ("(cond-expand (r7rs 1 2) (else 3))", "(begin 1 2)"),
        (
            "(cond-expand ((and no-such-feature r7rs) 1) (else 3))",
            "(begin 3)",
        ),
        ("`(a b)", "(quote (a b))"),
        ("`(1 ,a)", "(cons (quote 1) (cons a (quote ())))"),
        ("`(a . ,b)", "(cons (quote a) b)"),
        (
            "`(1 (2) ,@a 3)",
            "(cons (quote 1) (cons (quote (2)) (append a (quote (3)))))",
        ),
        (
            "`#(1 ,a)",
            "(list->vector (cons (quote 1) (cons a (quote ()))))",
        ),
        (
            "`(1 `,(2 ,a))",
            "(cons (quote 1) (cons (cons (quote quasiquote) (cons (cons (quote unquote) \
               (cons (cons (quote 2) (cons a (quote ()))) (quote ()))) (quote ()))) (quote ())))",
        ),
    ] {
        let text = with_expander(&[], source, None, |mut expander, form| {
            let rewritten = expander
                .expand_once(form)
                .unwrap_or_else(|error| panic!("{source}: {error:?}"));
            written(&mut expander, &rewritten)
        });
        assert_eq!(text, rewritten, "{source}");
    }

    let resolver = |filename: &str, including: Option<&str>| {
        assert_eq!((filename, including), ("a.scm", Some(SOURCE_NAME)));
        Ok(("a.scm".to_owned(), "(define x 1) (f x)".to_owned()))
    };
    for source in ["(include \"a.scm\")", "(include-ci \"a.scm\")"] {
        let text = with_expander(
            &[],
            source,
            Some(Box::new(resolver)),
            |mut expander, form| {
                let once = expander.expand_once(form).expect("the form expands");
                written(&mut expander, &once)
            },
        );
        assert_eq!(text, "(begin (define x 1) (f x))", "{source}");
        let count = with_expander(
            &[],
            source,
            Some(Box::new(resolver)),
            |mut expander, form| rewrite_to_core_heads(&mut expander, form),
        );
        assert_eq!(count, 1, "{source}");
    }

    let my_or = "(define-syntax my-or \
                   (syntax-rules () ((_) #f) ((_ e) e) ((_ e r ...) (let ((t e)) (if t t (my-or r ...))))))";
    let text = with_expander(&[my_or], "(my-or a b)", None, |mut expander, form| {
        let once = expander.expand_once(form).expect("the use expands");
        written(&mut expander, &once)
    });
    assert_eq!(text, "(let ((t a)) (if t t (my-or b)))");
    let count = with_expander(&[my_or], "(my-or a b)", None, |mut expander, form| {
        rewrite_to_core_heads(&mut expander, form)
    });
    // `my-or`, the `let` it expands to, and the inner `my-or`.
    assert_eq!(count, 3);
}

#[test]
fn multiple_value_forms_check_their_syntax() {
    let mut interpreter = Interpreter::new();
    // R7RS §5.3.3: "(define-values ⟨formals⟩ ⟨expression⟩)"; §4.2.2:
    // "(let-values ⟨mv binding spec⟩ ⟨body⟩)", where "⟨Mv binding spec⟩ has
    // the form ((⟨formals1⟩ ⟨init1⟩) ...)", and the same of let*-values.
    for (source, message) in [
        ("(define-values)", "malformed define-values"),
        ("(define-values (a) 1 2)", "malformed define-values"),
        ("(define-values (a 1) 2)", "malformed define-values"),
        ("(let-values ((a)) 1)", "malformed let-values"),
        ("(let-values (((a) 1)))", "malformed let-values"),
        ("(let*-values 1 2)", "malformed let*-values"),
        (
            "(if #t (define-values (a) 1))",
            "definition not allowed here",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
    // §5.3.3: "It is an error if a variable appears more than once in the
    // set of ⟨formals⟩." §4.2.2 on let-values: "It is an error for a
    // variable to appear more than once in the set of ⟨formals⟩"; on
    // let*-values: "In each ⟨formals⟩, it is an error if any variable
    // appears more than once."
    for source in [
        "(define-values (a a) (values 1 2))",
        "(let-values (((a) 1) ((a) 2)) a)",
        "(let*-values (((a a) (values 1 2))) a)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "duplicate variable", "{source}");
        let variable = printed(
            interpreter.heap(),
            interpreter.symbols(),
            error.irritants()[0],
            PrintMode::Write,
        );
        assert_eq!(variable, "a", "{source}");
    }
}

#[test]
fn parameterize_checks_its_syntax() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define p (make-parameter 0))");
    // R7RS §4.2.6: "(parameterize ((⟨param1⟩ ⟨value1⟩) ...) ⟨body⟩)".
    for source in [
        "(parameterize)",
        "(parameterize ((p)) 1)",
        "(parameterize ((p 1)))",
        "(parameterize (p 1) 1)",
        "(parameterize ((p 1 2)) 1)",
        "(parameterize ((p 1) . 2) 1)",
        "(parameterize #0=((p 1) . #0#) 1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "malformed parameterize", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[("(parameterize ((p 1)) (define x 2) (+ x (p)))", "3")],
    );
}

#[test]
fn guard_checks_its_syntax() {
    let mut interpreter = Interpreter::new();
    // R7RS §4.2.7: "(guard (⟨variable⟩ ⟨cond clause1⟩ ⟨cond clause2⟩ ...)
    // ⟨body⟩)", where "Each ⟨cond clause⟩ is as in the specification of
    // cond".
    for source in [
        "(guard)",
        "(guard (e))",
        "(guard e 1)",
        "(guard (1) 2)",
        "(guard (e . 1) 2)",
        "(guard (e 1) 2)",
        "(guard (e (else)) 1)",
        "(guard (e (else 1) (#t 2)) 3)",
        "(guard (e (else => car)) 1)",
        "(guard (e (#t => car cdr)) 1)",
        "(guard (e (#t . 1)) 2)",
        "(guard (e #0=((#t 1) . #0#)) 2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "malformed guard", "{source}");
    }
    for source in [
        "(guard (e (#t (define x 1) x)) 2)",
        "(guard (e (else (define x 1) x)) 2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "definition not allowed here", "{source}");
    }
}

#[test]
fn delay_checks_its_syntax() {
    let mut interpreter = Interpreter::new();
    for (source, message) in [
        ("(delay)", "malformed delay"),
        ("(delay 1 2)", "malformed delay"),
        ("(delay . 1)", "malformed delay"),
        ("(delay-force)", "malformed delay-force"),
        ("(delay-force 1 2)", "malformed delay-force"),
        ("(delay-force 1 . 2)", "malformed delay-force"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn malformed_derived_forms_name_their_keyword() {
    for (source, message) in [
        ("(let ((x)) x)", "malformed let"),
        // R7RS §4.2.1 and §4.2.7: one or more clauses.
        ("(cond)", "malformed cond"),
        ("(case 1)", "malformed case"),
        ("(guard (e) 1)", "malformed guard"),
        ("(when)", "malformed when"),
        ("(when #t)", "malformed when"),
        ("(unless #t)", "malformed unless"),
        ("(let)", "malformed let"),
        ("(let x)", "malformed let"),
        ("(let ((x 1)))", "malformed let"),
        ("(let x ((y 1)))", "malformed let"),
        ("(let ((1 2)) 3)", "malformed let"),
        ("(let ((x 1 2)) x)", "malformed let"),
        ("(let ((x 1) . y) x)", "malformed let"),
        ("(let #0=((x 1) . #0#) x)", "malformed let"),
        ("(let* ((x)) x)", "malformed let*"),
        ("(let* ((x 1) (y)) x)", "malformed let*"),
        ("(let* #0=((x 1) . #0#) x)", "malformed let*"),
        ("(letrec (x) x)", "malformed letrec"),
        ("(letrec* ((x 1 2)) x)", "malformed letrec*"),
        ("(and 1 . 2)", "malformed and"),
        ("(or . #0=(1 . #0#))", "malformed or"),
        // R7RS §4.2.2: a ⟨body⟩ ends in "one or more expressions".
        ("(let ((x 1)) (define y 2))", "malformed let"),
        ("(let loop ((x 1)) (define y 2))", "malformed let"),
        ("(let* ((x 1) (y 2)) (define z 3))", "malformed let*"),
        ("(letrec ((x 1)) (define y 2))", "malformed letrec"),
        ("(letrec* ((x 1)) (define y 2))", "malformed letrec*"),
        ("(define (f) (define x 1))", "malformed define"),
        ("(cond 1)", "malformed cond"),
        // A clause the rewrite meets after the first two.
        ("(cond (a 1) (b 2) 3)", "malformed cond"),
        ("(cond (a 1) (b 2) ())", "malformed cond"),
        ("(cond (a . 1))", "malformed cond"),
        ("(cond (else))", "malformed cond"),
        ("(cond (else 1) (a 2))", "malformed cond"),
        ("(cond (a => f g))", "malformed cond"),
        ("(cond (a =>))", "malformed cond"),
        ("(cond (a 1) #0=(b . #0#))", "malformed cond"),
        ("(case)", "malformed case"),
        ("(case 1 (1 'a))", "malformed case"),
        ("(case 1 ((1)))", "malformed case"),
        ("(case 1 ((1 . 2) 'a))", "malformed case"),
        ("(case 1 (#0=(1 . #0#) 'a))", "malformed case"),
        // R7RS §4.2.1: "It is an error if any of the ⟨datum⟩s are the same
        // anywhere in the expression."
        ("(case 1 ((1) 'a) ((2 1) 'b))", "malformed case"),
        ("(case 1 ((a) 'a) ((a) 'b))", "malformed case"),
        ("(case 1 (else 'a) ((1) 'b))", "malformed case"),
        ("(case 1 ((1) => f g))", "malformed case"),
        ("(case 1 (else))", "malformed case"),
        ("(do)", "malformed do"),
        ("(do ())", "malformed do"),
        ("(do () ())", "malformed do"),
        ("(do ((i)) (#t))", "malformed do"),
        ("(do ((i 0 1 2)) (#t))", "malformed do"),
        ("(do ((1 0)) (#t))", "malformed do"),
        ("(do ((i 0) . 1) (#t))", "malformed do"),
        ("(do () (#t . 1))", "malformed do"),
        ("(quasiquote)", "malformed quasiquote"),
        ("(quasiquote 1 2)", "malformed quasiquote"),
        // R7RS §4.2.8: "It is an error if any of the identifiers
        // quasiquote, unquote, or unquote-splicing appear in positions
        // within a ⟨qq template⟩ otherwise than as described above."
        ("`(a . ,@b)", "malformed quasiquote"),
        ("`,@b", "malformed quasiquote"),
        ("`(unquote a b)", "malformed quasiquote"),
        ("`(a unquote)", "malformed quasiquote"),
        ("`(a . unquote)", "malformed quasiquote"),
        ("`#(unquote a)", "malformed quasiquote"),
        ("`(1 `(2 . ,@(3 ,a)))", "malformed quasiquote"),
        ("`(1 . #0=(2 . #0#))", "malformed quasiquote"),
        ("`#0=(1 #0#)", "malformed quasiquote"),
        ("`#0=#(1 #0#)", "malformed quasiquote"),
    ] {
        let (mut heap, mut symbols, mut top) = top_level();
        let compilation = compile_source(source, &mut heap, &mut symbols, &mut top);
        let Err(error) = compilation.result else {
            panic!("{source} compiles");
        };
        assert_eq!(error.message(), message, "{source}");
        let [Value::Pair(form)] = *error.irritants() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(form, as_pair(compilation.datum), "{source}");
        assert_eq!(error.backtrace(), [at(Some(0..source.len()))], "{source}");
    }
}

#[test]
fn expansion_built_nodes_take_the_use_span() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    let source = "(let ((x (add1 'a))) x)";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "not a fixnum");
    assert_eq!(error.backtrace(), [at(Some(span_of(source, "(add1 'a)")))]);

    // The call of the procedure the named `let` rewrites to is the one that
    // fails: its body names it as a value, so it is no loop.
    interpreter.set_recursion_limit(1);
    let source = "(add1 (let loop ((x 1)) loop x))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "recursion limit exceeded");
    assert_eq!(
        error.backtrace(),
        [at(Some(span_of(source, "(let loop ((x 1)) loop x)")))]
    );

    // A malformed `if` a rewrite built, expanded under the span of the form
    // it rewrote.
    let error = with_expander(&[], "()", None, |mut expander, _| {
        let form = Stx::list(
            vec![Stx::Identifier(Identifier::primitive(Symbol::IF))],
            Stx::of(Value::EmptyList),
        );
        let span = Span {
            source: Rc::from(SOURCE_NAME),
            range: 3..9,
        };
        expander
            .form(form, Some(span), false, None)
            .expect_err("the `if` is malformed")
    });
    assert_eq!(error.message(), "malformed if");
    assert_eq!(error.backtrace(), [at(Some(3..9))]);
}

/// R7RS tests/r7rs/4.3.scm:37-63: three ways for a macro to define a macro
/// whose rules hold an ellipsis.
const BE_LIKE_BEGIN: [&str; 3] = [
    "(define-syntax be-like-begin1
       (syntax-rules ()
         ((be-like-begin1 name)
          (define-syntax name
            (syntax-rules ()
              ((name expr (... ...))
               (begin expr (... ...))))))))
     (be-like-begin1 sequence1)",
    "(define-syntax be-like-begin2
       (syntax-rules ()
         ((be-like-begin2 name)
          (define-syntax name
            (... (syntax-rules ()
                   ((name expr ...)
                    (begin expr ...))))))))
     (be-like-begin2 sequence2)",
    "(define-syntax be-like-begin3
       (syntax-rules ()
         ((be-like-begin3 name)
          (define-syntax name
            (syntax-rules dots ()
              ((name expr dots)
               (begin expr dots)))))))
     (be-like-begin3 sequence3)",
];

#[test]
fn define_syntax_works_at_the_top_level() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax swap! \
           (syntax-rules () ((_ a b) (let ((tmp a)) (set! a b) (set! b tmp)))))",
    );
    // The `tmp` the macro binds is not the global `tmp`.
    assert_values(
        &mut interpreter,
        &[
            ("(define tmp 1) (define y 2) (swap! tmp y) tmp", "2"),
            ("y", "1"),
        ],
    );
    for definition in BE_LIKE_BEGIN {
        eval(&mut interpreter, definition);
    }
    assert_values(
        &mut interpreter,
        &[
            ("(sequence1 0 1 2 3)", "3"),
            ("(sequence2 1 2 3 4)", "4"),
            ("(sequence3 2 3 4 5)", "5"),
        ],
    );
}

#[test]
fn define_syntax_works_in_bodies() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            // tests/r7rs/4.3.scm:107-111.
            (
                "(let () \
                   (define-syntax underscore2 \
                     (syntax-rules () ((underscore2 (a _) ...) 42))) \
                   (underscore2 (1 2)))",
                "42",
            ),
            // tests/r7rs/4.3.scm:152-160: a use in the body defines a
            // keyword of the body.
            (
                "(let () \
                   (define-syntax foo \
                     (syntax-rules () \
                       ((foo bar y) (define-syntax bar (syntax-rules () ((bar x) 'y)))))) \
                   (foo bar x) \
                   (bar 1))",
                "x",
            ),
            // tests/r7rs/4.3.scm:180-188: the template names a variable the
            // body defines after the keyword.
            (
                "(let () \
                   (define-syntax foo399 (syntax-rules () ((foo399) (bar399)))) \
                   (define (quux399) (foo399)) \
                   (define (bar399) 42) \
                   (quux399))",
                "42",
            ),
            // R7RS §5.4's example.
            (
                "(let ((x 1) (y 2)) \
                   (define-syntax swap! \
                     (syntax-rules () \
                       ((swap! a b) (let ((tmp a)) (set! a b) (set! b tmp))))) \
                   (swap! x y) \
                   (list x y))",
                "(2 1)",
            ),
            // The keyword is the body's alone.
            (
                "(define (body-macro) \
                   (define-syntax local (syntax-rules () ((_) 'local))) \
                   (local)) \
                 (list (body-macro) ((lambda (local) local) 'variable))",
                "(local variable)",
            ),
        ],
    );
}

#[test]
fn a_form_shared_in_a_body_expands_once_per_occurrence() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax inc! (syntax-rules () ((_ v) (set! v (+ v 1))))) \
         (define-syntax next! (syntax-rules () ((_ v) (begin (set! v (+ v 1)) v)))) \
         (define-syntax twice (syntax-rules () ((_ e) (let () e e)))) \
         (define-syntax twice-begin (syntax-rules () ((_ e) ((lambda () (begin e e)))))) \
         (define-syntax then-list (syntax-rules () ((_ e) (let () e (list e))))) \
         (define-syntax defined-twice \
           (syntax-rules () ((_ e) (let () (define a e) (define b e) (list a b)))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(define n 0) (twice (inc! n)) n", "2"),
            ("(define n 0) (twice-begin (inc! n)) n", "2"),
            ("(define n 0) ((lambda () #0=(inc! n) #0#)) n", "2"),
            ("(define n 0) (then-list (next! n))", "(2)"),
            ("(define n 0) (defined-twice (next! n))", "(1 2)"),
            (
                "(let () \
                   (define-syntax a #0=(syntax-rules () ((_) 1))) \
                   (define-syntax b #0#) \
                   (+ (a) (b)))",
                "2",
            ),
            (
                "(let-syntax ((a #0=(syntax-rules () ((_) 1))) (b #0#)) (+ (a) (b)))",
                "2",
            ),
        ],
    );
}

#[test]
fn a_cycle_through_a_body_form_is_malformed() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax spliced (syntax-rules () ((_ x) (begin x)))) \
         (define-syntax defining (syntax-rules () ((_ x) (define y (lambda () x 1)))))",
    );
    for (source, message) in [
        ("((lambda () #0=(spliced #0#) 1))", "malformed spliced"),
        ("((lambda () #0=(defining #0#) 1))", "malformed defining"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn let_syntax_and_letrec_syntax_scope_their_keywords() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax m (syntax-rules () ((_) 'outer)))",
    );
    assert_values(
        &mut interpreter,
        &[
            // R7RS §4.3.1: in `let-syntax`, "Each binding of a ⟨keyword⟩ has
            // ⟨body⟩ as its region", and in `letrec-syntax` "the ⟨transformer
            // spec⟩s as well as the ⟨body⟩".
            (
                "(let-syntax ((m (syntax-rules () ((_) 'inner))) \
                              (n (syntax-rules () ((_) (m))))) \
                   (n))",
                "outer",
            ),
            (
                "(letrec-syntax ((m (syntax-rules () ((_) 'inner))) \
                                 (n (syntax-rules () ((_) (m))))) \
                   (n))",
                "inner",
            ),
            ("(m)", "outer"),
            // tests/r7rs/4.3.scm:145-150: the body's definitions are its own.
            (
                "(let () \
                   (define x 1) \
                   (let-syntax () (define x 2) #f) \
                   x)",
                "1",
            ),
            (
                "(let-syntax ((m (syntax-rules () ((_ a) (list a 'inner))))) \
                   (define y (m 1)) \
                   (m y))",
                "((1 inner) inner)",
            ),
        ],
    );
    let source = "(let-syntax ((k (syntax-rules () ((_) 1))) (k (syntax-rules () ((_) 2)))) 1)";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "duplicate variable");
    let irritants: Vec<String> = error
        .irritants()
        .iter()
        .map(|&irritant| {
            printed(
                interpreter.heap(),
                interpreter.symbols(),
                irritant,
                PrintMode::Write,
            )
        })
        .collect();
    assert_eq!(irritants, ["k", source]);
}

#[test]
fn malformed_local_keyword_forms_name_the_form() {
    let define_syntax = "(define-syntax x (syntax-rules () ((_) 1)))";
    let define_after = format!("(let () (define x 1) {define_syntax} x)");
    let define_before = format!("(let () {define_syntax} (define x 1) x)");
    for (source, message, irritants, part) in [
        // R7RS §4.3.1: "⟨Bindings⟩ has the form ((⟨keyword⟩ ⟨transformer
        // spec⟩) ...)", "each ⟨transformer spec⟩ is an instance of
        // syntax-rules, and ⟨body⟩ is a sequence of one or more definitions
        // followed by one or more expressions".
        ("(let-syntax (m) 1)", "malformed let-syntax", vec![], None),
        (
            "(let-syntax ((m 1)) 1)",
            "malformed let-syntax",
            vec![],
            None,
        ),
        (
            "(let-syntax ((m (lambda () 1))) 1)",
            "malformed let-syntax",
            vec![],
            None,
        ),
        ("(let-syntax ())", "malformed let-syntax", vec![], None),
        (
            "(let-syntax () (define x 1))",
            "malformed let-syntax",
            vec![],
            None,
        ),
        (
            "(letrec-syntax ((m 1)) 1)",
            "malformed letrec-syntax",
            vec![],
            None,
        ),
        // §5.4: "(define-syntax ⟨keyword⟩ ⟨transformer spec⟩)".
        (
            "(let () (define-syntax m) 1)",
            "malformed define-syntax",
            vec![],
            Some("(define-syntax m)"),
        ),
        // §5.3.2: "It is an error to define the same identifier more than
        // once in the same ⟨body⟩."
        (
            define_after.as_str(),
            "duplicate variable",
            vec!["x"],
            Some(define_syntax),
        ),
        (
            define_before.as_str(),
            "duplicate variable",
            vec!["x"],
            Some("(define x 1)"),
        ),
    ] {
        let mut interpreter = Interpreter::new();
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        let written: Vec<String> = error
            .irritants()
            .iter()
            .map(|&irritant| {
                printed(
                    interpreter.heap(),
                    interpreter.symbols(),
                    irritant,
                    PrintMode::Write,
                )
            })
            .collect();
        let form = part.unwrap_or(source);
        let expected: Vec<&str> = irritants.into_iter().chain([form]).collect();
        assert_eq!(written, expected, "{source}");
        assert_eq!(
            error.backtrace(),
            [at(Some(span_of(source, form)))],
            "{source}"
        );
    }
}

/// R7RS tests/r7rs/4.3.scm:68-75, 82-86, 90-95, 102-104, 113-118, 122-127
/// and, at the top level, 201-204, then cases of each part of the pattern
/// language.
const PATTERN_MACROS: &str = "
    (define-syntax elli-esc-1
      (syntax-rules ()
        ((_) '(... ...))
        ((_ x) '(... (x ...)))
        ((_ x y) '(... (... x y)))))
    (define-syntax part-2
      (syntax-rules ()
        ((_ a b (m n) ... x y)
         (vector (list a b) (list m ...) (list n ...) (list x y)))
        ((_ . rest) 'error)))
    (define-syntax part-2x
      (syntax-rules ()
        ((_ (a b (m n) ... x y . rest))
         (vector (list a b) (list m ...) (list n ...) (list x y)
                 (cons \"rest:\" 'rest)))
        ((_ . rest) 'error)))
    (define-syntax underscore
      (syntax-rules ()
        ((foo _) '_)))
    (define-syntax count-to-2
      (syntax-rules ()
        ((_) 0)
        ((_ _) 1)
        ((_ _ _) 2)
        ((_ . _) 'many)))
    (define-syntax count-to-2_
      (syntax-rules (_)
        ((_) 0)
        ((_ _) 1)
        ((_ _ _) 2)
        ((x . y) 'fail)))
    (define-syntax elli-lit-1
      (syntax-rules ... (...)
        ((_ x)
         '(x ...))))
    (define-syntax nested (syntax-rules () ((_ (a b ...) ...) '((b ... a) ...))))
    (define-syntax in-vector (syntax-rules () ((_ #(a ...)) '#(a ... end))))
    (define-syntax constants
      (syntax-rules () ((_ \"s\" #\\c #t 1) 'ok) ((_ . other) 'no)))
    (define-syntax leftmost (syntax-rules () ((_ x) 'first) ((_ x) 'second)))
    (define-syntax pairs (syntax-rules () ((_ a b ...) '((a b) ...))))
    (define-syntax clauses
      (syntax-rules ()
        ((_ v) (case-lambda (() v) ((x) (define y (+ x v)) y)))))";

#[test]
fn syntax_rules_follow_the_pattern_language() {
    let mut interpreter = Interpreter::new();
    for definition in BE_LIKE_BEGIN {
        eval(&mut interpreter, definition);
    }
    eval(&mut interpreter, PATTERN_MACROS);
    assert_values(
        &mut interpreter,
        &[
            ("(sequence1 0 1 2 3)", "3"),
            ("(sequence2 1 2 3 4)", "4"),
            ("(sequence3 2 3 4 5)", "5"),
            ("(elli-esc-1)", "..."),
            ("(elli-esc-1 100)", "(100 ...)"),
            ("(elli-esc-1 100 200)", "(... 100 200)"),
            (
                "(part-2 10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77)",
                "#((10 43) (31 41 51) (32 42 52) (63 77))",
            ),
            (
                "(part-2x (10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77))",
                "#((10 43) (31 41 51) (32 42 52) (63 77) (\"rest:\"))",
            ),
            (
                "(part-2x (10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77 . \"tail\"))",
                "#((10 43) (31 41 51) (32 42 52) (63 77) (\"rest:\" . \"tail\"))",
            ),
            ("(underscore foo)", "_"),
            (
                "(list (count-to-2 a b) (count-to-2) (count-to-2 a b c d))",
                "(2 0 many)",
            ),
            (
                "(list (count-to-2_ _ _) (count-to-2_) (count-to-2_ a b) (count-to-2_ a b c d))",
                "(2 0 fail fail)",
            ),
            ("(elli-lit-1 100)", "(100 ...)"),
            ("(nested (1 2 3) (4) (5 6))", "((2 3 1) (4) (6 5))"),
            ("(in-vector #(1 2))", "#(1 2 end)"),
            ("(constants \"s\" #\\c #t 1)", "ok"),
            ("(constants \"t\" #\\c #t 1)", "no"),
            ("(constants \"s\" #\\c #t 1.0)", "no"),
            ("(leftmost 1)", "first"),
            ("(pairs 1 2 3)", "((1 2) (1 3))"),
            ("(pairs 1)", "()"),
            ("((clauses 10))", "10"),
            ("((clauses 10) 5)", "15"),
            // tests/r7rs/4.3.scm:107-111 and 200-205, in bodies.
            (
                "(let () \
                   (define-syntax underscore2 \
                     (syntax-rules () ((underscore2 (a _) ...) 42))) \
                   (underscore2 (1 2)))",
                "42",
            ),
            (
                "(let () \
                   (define-syntax elli-lit-1 (syntax-rules ... (...) ((_ x) '(x ...)))) \
                   (elli-lit-1 100))",
                "(100 ...)",
            ),
        ],
    );
}

#[test]
fn ill_formed_syntax_rules_and_unmatched_uses_are_malformed() {
    for (spec, message) in [
        ("(syntax-rules () ((_ ... x) 1))", "malformed syntax-rules"),
        (
            "(syntax-rules () ((_ (... x)) 1))",
            "malformed syntax-rules",
        ),
        (
            "(syntax-rules () ((_ a ... b ...) 1))",
            "malformed syntax-rules",
        ),
        ("(syntax-rules (1) ((_) 1))", "malformed syntax-rules"),
        ("(syntax-rules () (1 2))", "malformed syntax-rules"),
        ("(syntax-rules () ((_ a ...) a))", "malformed syntax-rules"),
        (
            "(syntax-rules () ((_ a) '(a ...)))",
            "malformed syntax-rules",
        ),
        ("(syntax-rules 1 () ((_) 1))", "malformed syntax-rules"),
        ("(syntax-rules () ((_) 1 2))", "malformed syntax-rules"),
        ("(syntax-rules () ((1 a) 1))", "malformed syntax-rules"),
        (
            "(syntax-rules () ((_ a) (a . ...)))",
            "malformed syntax-rules",
        ),
        (
            "(syntax-rules () ((_ a) #0=(a . #0#)))",
            "malformed syntax-rules",
        ),
        (
            "(syntax-rules () ((_ a) #0=(a #0#)))",
            "malformed syntax-rules",
        ),
        ("(syntax-rules () ((_ a a) 1))", "duplicate variable"),
    ] {
        let source = format!("(define-syntax m {spec})");
        let (mut heap, mut symbols, mut top) = top_level();
        let compilation = compile_source(&source, &mut heap, &mut symbols, &mut top);
        let Err(error) = compilation.result else {
            panic!("{source} compiles");
        };
        assert_eq!(error.message(), message, "{source}");
        let spec_form = nth(&heap, compilation.datum, 2);
        let Some(&Value::Pair(form)) = error.irritants().last() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(form, as_pair(spec_form), "{source}");
        assert_eq!(
            error.backtrace(),
            [at(Some(span_of(&source, spec)))],
            "{source}"
        );
    }

    for (source, form) in [
        (
            "(begin (define-syntax m (syntax-rules () ((_ x) x))) (m))",
            "(m)",
        ),
        (
            "(begin \
               (define-syntax z (syntax-rules () ((_ (a ...) (b ...)) '((a b) ...)))) \
               (z (1 2) (3)))",
            "(z (1 2) (3))",
        ),
    ] {
        let (mut heap, mut symbols, mut top) = top_level();
        let compilation = compile_source(source, &mut heap, &mut symbols, &mut top);
        let Err(error) = compilation.result else {
            panic!("{source} compiles");
        };
        let keyword = &form[1..2];
        assert_eq!(error.message(), format!("malformed {keyword}"), "{source}");
        let [Value::Pair(irritant)] = *error.irritants() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(
            irritant,
            as_pair(nth(&heap, compilation.datum, 2)),
            "{source}"
        );
        assert_eq!(
            error.backtrace(),
            [at(Some(span_of(source, form)))],
            "{source}"
        );
    }

    for spec in ["1", "(lambda (x) x)"] {
        let source = format!("(define-syntax m {spec})");
        let (mut heap, mut symbols, mut top) = top_level();
        let compilation = compile_source(&source, &mut heap, &mut symbols, &mut top);
        let Err(error) = compilation.result else {
            panic!("{source} compiles");
        };
        assert_eq!(error.message(), "malformed define-syntax", "{source}");
    }
}

#[test]
fn errors_in_expansions_report_the_use_span() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    eval(
        &mut interpreter,
        "(define-syntax bad-if (syntax-rules () ((_) (if))))",
    );
    eval(
        &mut interpreter,
        "(define-syntax call-add1 (syntax-rules () ((_ v) (add1 v))))",
    );
    for (source, form, message) in [
        ("(begin 1 (bad-if))", "(bad-if)", "malformed if"),
        ("(begin 1 (call-add1 'a))", "(call-add1 'a)", "not a fixnum"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        assert_eq!(
            error.backtrace(),
            [at(Some(span_of(source, form)))],
            "{source}"
        );
    }
}

#[test]
fn an_include_chain_costs_logarithmic_lookups() {
    const DEPTH: usize = 512;
    let chain = |cycle: bool| {
        move |filename: &str, _: Option<&str>| {
            let index: usize = filename
                .strip_prefix('f')
                .and_then(|rest| rest.strip_suffix(".scm"))
                .and_then(|index| index.parse().ok())
                .ok_or_else(|| format!("no {filename} for test"))?;
            let text = match index + 1 {
                next if next < DEPTH => format!("(include \"f{next}.scm\")"),
                _ if cycle => "(include \"f0.scm\")".to_owned(),
                _ => "1".to_owned(),
            };
            Ok((filename.to_owned(), text))
        }
    };

    let steps = with_expander(
        &[],
        "(include \"f0.scm\")",
        Some(Box::new(chain(false))),
        |mut expander, form| {
            rewrite_to_core_heads(&mut expander, form);
            expander.spans.open_steps
        },
    );
    // An AVL tree of n keys is at most 1.4405 log2(n + 2) high, so a lookup
    // visits at most that many keys plus one.
    let height = (1.4405 * ((DEPTH + 2) as f64).log2()).floor() as usize;
    assert!(
        steps <= DEPTH * (height + 1),
        "{steps} steps for {DEPTH} nested includes"
    );

    let error = with_expander(
        &[],
        "(include \"f0.scm\")",
        Some(Box::new(chain(true))),
        |mut expander, form| {
            let mut pending = vec![form];
            loop {
                let form = pending.pop().expect("the chain ends in an error");
                match expander.expand_once(form) {
                    Ok(expanded) => pending.extend(
                        expanded
                            .spine(expander.heap)
                            .skip(1)
                            .map(|element| element.stx),
                    ),
                    Err(error) => {
                        let irritants = error
                            .irritants()
                            .iter()
                            .map(|&irritant| {
                                printed(expander.heap, expander.symbols, irritant, PrintMode::Write)
                            })
                            .collect::<Vec<_>>();
                        break (error.message().to_owned(), irritants);
                    }
                }
            }
        },
    );
    assert_eq!(
        error,
        (
            "cannot include".to_owned(),
            vec![
                "\"f0.scm\"".to_owned(),
                "\"the file includes itself\"".to_owned()
            ]
        )
    );
}
