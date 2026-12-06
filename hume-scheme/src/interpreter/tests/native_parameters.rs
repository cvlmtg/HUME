use super::*;
use crate::embedding::{NamedParameter, Parameters};
use crate::testing::import_natives;

/// `a (b) #:k k #:r (r) . rest`: every kind of parameter.
const KEYED: Parameters = Parameters {
    required: 1,
    optional: 1,
    named: &[
        NamedParameter {
            name: "k",
            required: true,
        },
        NamedParameter {
            name: "r",
            required: false,
        },
    ],
    rest: true,
};

/// `a #:k (k)`: no rest arguments.
const STRICT: Parameters = Parameters {
    required: 1,
    optional: 0,
    named: &[NamedParameter {
        name: "k",
        required: false,
    }],
    rest: false,
};

/// `a (b)`: no named section.
const OPTIONAL: Parameters = Parameters {
    required: 1,
    optional: 1,
    named: &[],
    rest: false,
};

/// A vector of the arguments as the native receives them.
fn received(_: &mut (), heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Vector(heap.alloc_vector(arguments.to_vec())))
}

/// An interpreter that imports the natives `keyed`, `strict` and `optional`,
/// of the parameters above, and binds closures of the same formals to
/// `keyed-closure` and `strict-closure`.
fn parameters_interpreter() -> Interpreter {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::<()>::with_parameters("keyed", KEYED, received),
            Native::<()>::with_parameters("strict", STRICT, received),
            Native::<()>::with_parameters("optional", OPTIONAL, received),
        ],
    );
    eval(
        &mut interpreter,
        "(define (keyed-closure a (b #f) #:k k #:r (r #f) . rest) 'bound)
         (define (strict-closure a #:k (k #f)) 'bound)
         (define (caught thunk procedure)
           (guard (e (#t (let ((irritants (error-object-irritants e)))
                           (list (error-object-message e)
                                 (length irritants)
                                 (eq? (car irritants) procedure)
                                 (cadr irritants)))))
             (thunk)))",
    );
    interpreter
}

#[test]
fn a_native_receives_each_parameter_and_whether_the_call_supplied_it() {
    let mut interpreter = parameters_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("(keyed 1 2 #:k 3)", "#(1 2 #t 3 #t #f #f)"),
            ("(keyed 1 2 #:r 4 #:k 3)", "#(1 2 #t 3 #t 4 #t)"),
            ("(keyed 1 2 #:k 3 5 6)", "#(1 2 #t 3 #t #f #f 5 6)"),
            ("(strict 1)", "#(1 #f #f)"),
            ("(strict 1 #:k 2)", "#(1 2 #t)"),
            ("(optional 1)", "#(1 #f #f)"),
            ("(optional 1 2)", "#(1 2 #t)"),
        ],
    );
}

#[test]
fn without_named_parameters_a_keyword_object_is_an_ordinary_argument() {
    let mut interpreter = parameters_interpreter();
    assert_values(&mut interpreter, &[("(optional 1 #:x)", "#(1 #:x #t)")]);
}

#[test]
fn a_native_with_parameters_binds_on_every_call_path() {
    let mut interpreter = parameters_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("((lambda () (strict 1 #:k 2)))", "#(1 2 #t)"),
            ("(apply strict 1 '(#:k 2))", "#(1 2 #t)"),
            ("(map optional '(1 2))", "(#(1 #f #f) #(2 #f #f))"),
            (
                "(call-with-values (lambda () (values 1 #:k 2)) strict)",
                "#(1 2 #t)",
            ),
        ],
    );
}

#[test]
fn a_native_and_a_closure_of_the_same_formals_refuse_the_same_calls() {
    let mut interpreter = parameters_interpreter();
    let cases = [
        ("keyed", "", "(\"wrong number of arguments\" 2 #t 0)"),
        ("keyed", "1", "(\"missing keyword argument\" 2 #t #:k)"),
        (
            "keyed",
            "1 2 #:k",
            "(\"keyword argument without a value\" 2 #t #:k)",
        ),
        (
            "keyed",
            "1 2 #:zoo 5",
            "(\"unknown keyword argument\" 2 #t #:zoo)",
        ),
        (
            "keyed",
            "1 2 #:k 3 #:k 4",
            "(\"keyword argument given twice\" 2 #t #:k)",
        ),
        ("strict", "1 2", "(\"wrong number of arguments\" 2 #t 2)"),
        (
            "strict",
            "1 #:k 2 3",
            "(\"wrong number of arguments\" 2 #t 4)",
        ),
    ];
    for (native, arguments, expected) in cases {
        for procedure in [native.to_owned(), format!("{native}-closure")] {
            let source = format!("(caught (lambda () ({procedure} {arguments})) {procedure})");
            assert_eq!(
                eval_written(&mut interpreter, &source),
                expected,
                "{source}"
            );
        }
    }
}

#[test]
fn accepts_tells_the_counts_of_plain_arguments_a_native_with_parameters_takes() {
    let mut interpreter = parameters_interpreter();
    let cases: [(&str, &[(usize, bool)]); 3] = [
        ("keyed", &[(1, false), (2, false), (5, false)]),
        ("strict", &[(0, false), (1, true), (2, false)]),
        ("optional", &[(0, false), (1, true), (2, true), (3, false)]),
    ];
    for (native, counts) in cases {
        let procedure = eval(&mut interpreter, native);
        for &(count, taken) in counts {
            assert_eq!(
                interpreter.heap().accepts(procedure, count),
                Some(taken),
                "{native} with {count}"
            );
        }
    }
}

#[test]
fn a_native_that_names_a_parameter_twice_panics() {
    const TWICE: Parameters = Parameters {
        required: 0,
        optional: 0,
        named: &[
            NamedParameter {
                name: "k",
                required: false,
            },
            NamedParameter {
                name: "k",
                required: true,
            },
        ],
        rest: false,
    };
    let message = panic_message(|| {
        Interpreter::new().define_library(
            &[LibraryNamePart::Identifier("test".into())],
            &[Native::<()>::with_parameters("twice", TWICE, received)],
        );
    });
    assert_eq!(message, "the native twice names the parameter k twice");
}
