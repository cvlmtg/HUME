# HUME — Scheme Interpreter

`hume-scheme` is HUME's Scheme implementation. Its goals, in order, are correctness,
speed and a small code base. This page sets its conformance target, the design
decisions that span more than one module, and the plan that builds it in small
steps. A decision with one implementing site is documented at that site once the
code exists.

## Target

R7RS-small: every required language feature and the standard libraries, with two
exceptions.

- **Escape-only continuations.** A continuation captured by `call/cc` can be invoked
  while the `call/cc` that captured it is still on the stack, to leave the
  computation early. Invoking it after that raises an error. Re-entry, the mechanism
  behind generators, coroutines and backtracking, is not supported.
- **Two number types.** Exact integers are `i64`, and an exact operation whose
  result does not fit raises an error instead of wrapping. Inexact numbers are
  `f64`. There are no rationals, bignums or complex numbers, and `(scheme complex)`
  is not provided. `/` on exact integers returns an exact integer when the quotient
  is one, and an inexact number otherwise. The report lets an exact constant that
  has no exact representation read as an inexact number. One that is not an
  integer, such as `1/2` or `#e1.5`, does, in the same way as `/`. An exact integer
  constant that does not fit, or a ratio with a part past 64 bits, is an error, as
  an exact operation that overflows is. The report makes all three omitted types
  optional.

Characters are Unicode scalar values and strings hold any of them.

The crate is `#![forbid(unsafe_code)]` and depends on `std` and `rustc-hash` only.

## Following the report

The report's text decides every behaviour it specifies: what a procedure returns,
which errors it signals, and how `write` and `display` print each value. That text
is read from the official copy of the report
(<https://standards.scheme.org/official/r7rs.pdf>) and quoted where the decision is
made. A recollection of what the report says is not evidence.

A question goes to the user only when the report does not settle it: the text is
silent, calls the behaviour unspecified or implementation-dependent, or offers a
choice with "may". The answer is recorded under **Design** or at its implementing
site.

## Design

**Collection.** The heap is collected when allocation since the last collection
exceeds a share of the live heap. The roots are the VM's value stack and frames,
the global tables, and the values an embedder roots.

Collection runs only at VM safe points, never inside a native procedure, and a
native procedure never re-enters the VM. A native can therefore hold `Value`s in
Rust locals while it allocates. Every procedure that calls back into Scheme
(`map`, `vector-map`, `string-for-each`, ...) is Scheme code or a VM call protocol.

**Pipeline.** Source goes through four stages:

1. The reader turns text into data, recording source spans in a side table.
2. The expander applies hygienic macros and derived forms, down to the core forms:
   `quote`, `if`, `define`, `define-values`, `set!`, `lambda`, `case-lambda`,
   `begin` and application. The same walk resolves each variable and finds each
   lambda's free variables and the variables assigned with `set!`.
3. The compiler emits bytecode, with a tail call for each call in a tail position.
4. The VM runs it.

**VM.** Frames and values live on explicit stacks, so running Scheme never recurses
on the Rust stack. Calls in tail position replace their frame. Non-tail recursion
deeper than a configurable limit raises an error. Locals are addressed by frame
slot. A closure holds a flat copy of the variables it captures, and a captured
variable that is also assigned lives in a box both sides share. Global references
resolve at compile time to a table slot, which holds an unbound marker until the
variable is defined.

**Primitive inlining.** In a program or a library the report makes imported
bindings immutable. A call whose operator resolves to the `(scheme base)` binding
of `car`, `+`, `eq?` or another primitive therefore compiles to an opcode, with a
fixnum fast path for arithmetic. At `Interpreter::eval`'s top level a global can be
rebound, as a REPL permits (§5.2), so the opcode checks that its operator is still
the builtin and otherwise makes the ordinary call. A name shadowed by a local
binding stays an ordinary call. The two-operand calls of `+`, `-`, `*`, `=`, `<`,
`>`, `<=`, `>=`, `cons` and `eq?` and the one-operand calls of `car`, `cdr`,
`null?`, `pair?` and `not` run inline; any other operand count is an ordinary call.

**Top level.** `Interpreter::eval` evaluates as a REPL does (§5.7). Its
environment starts with the core syntax and the builtin procedures bound and takes
no import, so it is no program (§5.1). The builtin procedures are the numeric
procedures of `(scheme base)` and `(scheme inexact)`, the pair, list, symbol,
boolean, equivalence, character, string, vector and bytevector procedures of
`(scheme base)` and `(scheme char)`, the `(scheme cxr)` procedures, and
`procedure?`, `apply`, `map`, `for-each`, `string-map`, `string-for-each`,
`vector-map`, `vector-for-each`, `values`, `call-with-values`,
`call-with-current-continuation` and its abbreviation `call/cc`, `dynamic-wind`,
`with-exception-handler`, `raise`, `raise-continuable`, `error`, `error-object?`,
`error-object-message`, `error-object-irritants`, `make-parameter`, `make-promise`,
`promise?` and `force`.
A top-level `define` of a keyword binds it to a new location (§5.3.1). §5.2
permits that in a REPL and makes it an error in a program or a library.

**Literal constants.** The data of a `quote` and of a self-evaluating literal are
immutable (§3.4). Compiling a form marks every pair, vector, string and bytevector
reachable from its constants. The mark is a flag of the object's heap slot and
costs no memory. `set-car!`, `set-cdr!` and `list-set!` raise on a marked pair,
`string-set!`, `string-fill!` and `string-copy!` on a marked string, and
`vector-set!`, `vector-fill!` and `vector-copy!` on a marked vector, and
`bytevector-u8-set!` and `bytevector-copy!` on a marked bytevector. The string
`symbol->string` returns is marked too (§6.5).

**No nested VM runs.** `apply`, `call/cc`, `call-with-values`, `dynamic-wind`,
`with-exception-handler`, `raise`, `raise-continuable`, `error`, `make-parameter`,
`force`, `eval` and `load` are call protocols of the VM, and `parameterize` and
`guard` expand to a call of one. `eval` and `load` compile their input, and the VM
calls the result as a thunk on the same stacks. This is what keeps collection out
of native procedures.

**Dynamic environment.** The wind list, the handler stack and the parameter
bindings are each a persistent linked list, threaded through the control frames
that extend it. A frame keeps the link it extended, so entering one allocates
nothing, and saving or restoring the dynamic environment copies three links.

**`guard`.** When `raise` calls a guard's handler, the frames up to the raise point
are still on the stack. The after-thunks between the raise point and the guard
run, and the clauses are evaluated in the guard's dynamic environment. A matching
clause truncates the stack to the guard's frame and returns its value from there.
With no match, the before-thunks run again and `raise-continuable` is called in the
dynamic environment of the raise, with the handler that was current when the guard
was entered as the current one.
Nothing that was popped is ever re-entered, so this is the report's semantics
without re-entrant continuations. Continuations captured between the guard and the
raise point are dead while the clauses run.

**Errors.** A native procedure returns a `Result`. The VM raises an `Err` as an
error object, so `guard` and `with-exception-handler` catch errors from Rust as
they catch errors from Scheme. An error no handler catches reaches the embedder
with its message, its irritants and a backtrace of source spans.

**Strings.** Stored one unit per character, at the width of the widest character the
string has held: one byte for ASCII text, two for text within the Basic Multilingual
Plane, four otherwise. A new string starts at the narrowest width that holds its
characters, and a string that has held only ASCII reads as UTF-8 with no copy.
`string-length`, `string-ref` and `string-set!` take constant time. A write of a
character wider than the string converts the whole string once, so a string widens
at most twice in its life; it never narrows, since narrowing after each write would
make a loop of alternating writes quadratic. `string-map` and `string-for-each` read
character k of each string in round k, as the text is when the round starts.

**Host capabilities.** The crate reads no clock and does not read or change the
process's arguments, environment, working directory, standard streams or exit status
on its own. Its only process-wide state is the counter that gives each heap and
symbol table a distinct id. The clock behind `(scheme time)`, the procedures of
`(scheme process-context)` (`exit`, `command-line`, environment variables), the
initial current ports and the library resolver come from a host value the embedder
supplies. Tests supply a clock they control.

**Libraries.** `define-library` and `import`, with every kind of import set. The
host's resolver maps a library name to its source text.

## Testing

- Each module has in-crate unit tests: heap, reader, printer, compiler, VM,
  expander.
- Conformance comes from chibi-scheme's `r7rs-tests.scm`, which follows the
  report's own examples section by section. It is vendored with its license beside
  it, after checking that license, and split into one file per report section.
  Each sub-step enables its sections before it implements them, and sees them fail
  first.
- One skip file names every excluded case (re-entrant continuations, rationals,
  bignums, complex numbers), each with its reason.
- Printer output that is appearance (how `write` renders a float, a character or a
  cycle) is tested with `insta` inline snapshots. Everything else asserts values.

## Plan

Each sub-step is one commit that builds and passes `scripts/test-all.sh` on its
own.

1. [x] **Crate, values, heap.** `hume-scheme` joins the workspace with its
   `docs/CRATES.md` entry. `Value`, the arenas, the symbol table, mark-sweep and
   rooted handles. Tests: unreachable data is reclaimed, rooted data and cycles
   reachable from a root are kept.
2. [x] **Reader.** The full lexical syntax: block comments `#| |#`, datum comments `#;`,
   `#!fold-case` and `#!no-fold-case`, `|symbol|` syntax, character names and
   `#\x41`, string escapes, bytevectors `#u8(`, datum labels `#0=` and `#0#`, and
   number prefixes `#x #o #b #d #e #i`. Source spans, and read errors that carry a
   position. `#!fold-case` uses full Unicode case folding, from a checked-in fold
   table.
3. [x] **Printer.** `display`, `write` with labels for cycles, `write-shared` and
   `write-simple`. Flonums print as the shortest text that reads back to the same
   value, in Scheme syntax (`+inf.0`, `+nan.0`, exponent form).
4. [x] **Compiler and VM core.** The core forms, bytecode, flat closures, boxes, tail
   calls, global tables, `case-lambda` dispatch on arity, registration of native
   procedures, and errors with source spans. A minimal embedding API: evaluate a
   string, call a procedure, root a value. The conformance harness lands here.
5. [x] **Expander.** Hygienic `syntax-rules` (nested and custom ellipses, `_`,
   literals, vector patterns, patterns after an ellipsis), `define-syntax`,
   `let-syntax`, `letrec-syntax` and `syntax-error`. Internal definitions become
   `letrec*`. The derived forms: `let`, `let*`, `letrec`, `letrec*`, named `let`,
   `cond` and `case` with `=>`, `and`, `or`, `when`, `unless`, `do`, nested
   `quasiquote`, `cond-expand`, `include` and `include-ci`.
6. [x] **Numbers.** Every numeric procedure of `(scheme base)` and `(scheme inexact)`
   but `floor/`, `truncate/` and `exact-integer-sqrt`, exactness, overflow errors,
   `number->string` and `string->number` with a radix, and the opcode fast paths.
7. [x] **Lists, symbols, equivalence.** Pairs and lists, `(scheme cxr)`, symbols,
   the booleans' `not`, `boolean?` and `boolean=?`, `eq?`, `eqv?`, and `equal?`,
   which terminates on circular data. `apply`, and `map`, `for-each` and the other
   list procedures that call back.
8. [x] **Characters and strings.** `(scheme char)` and the string procedures. Case
   mapping uses the Unicode tables in `std`, plus generated tables for the one-to-one
   mappings `std` does not give. Folding reuses the crate's fold table from step 2.
9. [x] **Vectors, bytevectors, records.** The vector and bytevector procedures
   (`utf8->string`, `bytevector-copy!`, ...) and `define-record-type`.
10. [x] **Control.** Multiple values (`values`, `call-with-values`, `define-values`,
    `let-values`, `let*-values`) and the numeric procedures that return two
    (`floor/`, `truncate/`, `exact-integer-sqrt`), `dynamic-wind`, escape-only
    `call/cc`, `with-exception-handler`, `raise`, `raise-continuable`, `error` and
    error objects, `guard`, parameter objects and `parameterize`, and promises
    (`delay`, `delay-force` forced iteratively, `make-promise`, `force`).
11. [ ] **Libraries and environments.** `define-library`, import sets (`only`,
    `except`, `prefix`, `rename`), renamed exports, programs, immutable imports,
    `eval`, `environment` and `interaction-environment`. The standard libraries
    `(scheme ...)`: `base`, `case-lambda`, `char`, `cxr`, `eval`, `file`,
    `inexact`, `lazy`, `load`, `process-context`, `read`, `repl`, `time`, `write`
    and `r5rs`.
12. [ ] **Ports and I/O.** Textual and binary ports, string and bytevector ports,
    `read`, `read-error?` and `file-error?`, the read and write procedure families,
    `(scheme file)`, and the host's current ports, clock and process context.
13. [ ] **Conformance close-out.** Every suite section enabled and the skip list final.
    The concepts that came up along the way (an arena heap with handles, a bytecode
    VM, hygiene) written up in `docs/learning/` if they are not yet.

## Later steps

- Keyword arguments with defaults.
- Persistent maps and sets.
- Embedding for `hume-scripting`: natives that reach the editor, opaque host types
  with their own printing, equality and hashing, values rooted across evaluations,
  an interrupt another thread can raise and no handler can catch, and error spans
  mapped back to their source file.
- `hume-scripting`, `runtime/` and the plugins moved onto `hume-scheme`, with the
  reader extensions and library procedures they use.
- Benchmarks.
