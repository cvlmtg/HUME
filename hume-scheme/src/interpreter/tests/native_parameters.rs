use super::*;
use crate::embedding::{Bound, BoundNative, NamedParameter, Parameters};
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

/// A native of `parameters` whose value is its arguments as it receives
/// them: the list of its required arguments, of its optional ones, of its
/// named ones and of its rest arguments, the symbol `absent` standing for
/// a parameter the call left out.
struct Received(Parameters);

impl BoundNative<()> for Received {
    fn parameters(&self) -> Parameters {
        self.0
    }

    fn call(&self, _: &mut (), heap: &mut Heap, arguments: Bound<'_>) -> Result<Value, Error> {
        let absent = Value::Symbol(heap.intern("absent"));
        let optional: Vec<Value> = (0..self.0.optional)
            .map(|index| arguments.optional(index).unwrap_or(absent))
            .collect();
        let named: Vec<Value> = (0..self.0.named.len())
            .map(|index| arguments.named(index).unwrap_or(absent))
            .collect();
        let lists = [
            heap.alloc_list(arguments.required()),
            heap.alloc_list(&optional),
            heap.alloc_list(&named),
            heap.alloc_list(arguments.rest()),
        ];
        Ok(heap.alloc_list(&lists))
    }
}

const KEYED_NATIVE: Received = Received(KEYED);
const STRICT_NATIVE: Received = Received(STRICT);
const OPTIONAL_NATIVE: Received = Received(OPTIONAL);

/// An interpreter that imports the natives `keyed`, `strict` and `optional`,
/// of the parameters above, and binds closures of the same formals to
/// `keyed-closure` and `strict-closure`.
fn parameters_interpreter() -> Interpreter {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::<()>::with_parameters("keyed", &KEYED_NATIVE),
            Native::<()>::with_parameters("strict", &STRICT_NATIVE),
            Native::<()>::with_parameters("optional", &OPTIONAL_NATIVE),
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
            ("(keyed 1 2 #:k 3)", "((1) (2) (3 absent) ())"),
            ("(keyed 1 2 #:r 4 #:k 3)", "((1) (2) (3 4) ())"),
            ("(keyed 1 2 #:k 3 5 6)", "((1) (2) (3 absent) (5 6))"),
            ("(strict 1)", "((1) () (absent) ())"),
            ("(strict 1 #:k 2)", "((1) () (2) ())"),
            ("(strict 1 #:k #f)", "((1) () (#f) ())"),
            ("(optional 1)", "((1) (absent) () ())"),
            ("(optional 1 2)", "((1) (2) () ())"),
        ],
    );
}

#[test]
fn without_named_parameters_a_keyword_object_is_an_ordinary_argument() {
    let mut interpreter = parameters_interpreter();
    assert_values(
        &mut interpreter,
        &[("(optional 1 #:x)", "((1) (#:x) () ())")],
    );
}

#[test]
fn a_native_with_parameters_binds_on_every_call_path() {
    let mut interpreter = parameters_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("((lambda () (strict 1 #:k 2)))", "((1) () (2) ())"),
            ("(apply strict 1 '(#:k 2))", "((1) () (2) ())"),
            (
                "(map optional '(1 2))",
                "(((1) (absent) () ()) ((2) (absent) () ()))",
            ),
            (
                "(call-with-values (lambda () (values 1 #:k 2)) strict)",
                "((1) () (2) ())",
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
            &[Native::<()>::with_parameters("twice", &Received(TWICE))],
        );
    });
    assert_eq!(message, "the native twice names the parameter k twice");
}
