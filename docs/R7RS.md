# HUME — Scheme Interpreter

`hume-scheme` is HUME's Scheme implementation. Its goals, in order, are correctness,
speed and a small code base. This page sets its conformance target and the design
decisions that span more than one module. A decision with one implementing site is
documented at that site.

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
  is one, and an inexact number otherwise. An exact constant that is not an integer,
  such as `1/2` or `#e1.5`, reads as an inexact number in the same way, and an exact
  integer constant past 64 bits is an error. The report makes all three omitted
  types optional.

Characters are Unicode scalar values and strings hold any of them.

Beyond the report, `hume-scheme` provides SRFI 1, 111, 113, 128, 132, 146 and 152 in
full, keyword objects and extended formals after SRFI 88 and 89, and `[ ]` as
parentheses.

The crate is `#![forbid(unsafe_code)]` and depends on `std` and `rustc-hash` only.

## Following the report

The report's text decides every behaviour it specifies: what a procedure returns,
which errors it signals, and how `write` and `display` print each value. That text
is read from the official copy of the report
(<https://standards.scheme.org/official/r7rs.pdf>) and quoted where the decision is
made. A recollection of what the report says is not evidence.

A question goes to the user only when the report does not settle it: the text is
silent, calls the behaviour unspecified or implementation-dependent, or offers a
choice with "may". The answer is recorded at its implementing site.

A SRFI that `hume-scheme` implements is followed the same way: its text, read from
its copy at <https://srfi.schemers.org/> with its post-finalization notes, decides
the behaviour it specifies.

## Design

**Pipeline.** The reader turns text into data, recording source spans in a side
table. The expander applies hygienic macros and derived forms down to the core forms
`quote`, `if`, `define`, `define-values`, `set!`, `lambda`, `case-lambda`, `begin`
and application, and the same walk resolves each variable and finds each lambda's
free and assigned variables. The compiler emits bytecode, with a tail call for each
call in a tail position, and the VM runs it.

**VM.** Frames and values live on explicit stacks, so running Scheme never recurses
on the Rust stack, and non-tail recursion deeper than a configurable limit raises an
error. Calls in tail position replace their frame. Instructions name registers of
their frame, closures hold a flat copy of what they capture, and a variable that is
captured and assigned lives in a box both sides share. Global references resolve at
compile time to a location of an environment, a slot of one table the heap owns,
which holds an unbound marker until the variable is defined.
[The Scheme VM](learning/scheme-vm.md) explains frames, boxes, loops and tail calls.

**Primitive inlining.** No Scheme code assigns a location of the standard
environment, so a call whose operator resolves to one evaluates no operator. The
common operand counts of the hot primitives compile to an opcode, with a fixnum fast
path for arithmetic, and a call of any other builtin that runs as a native compiles
to a direct call of that function on its operands' registers. A builtin the VM
carries out (`apply`, `values`, a print), a call through any other location and a
call through a shadowed name are ordinary calls.

**Collection.** A non-moving, generational mark-sweep that collects each time 4 MiB
have been allocated since the last collection. The roots are the VM's value stack
and frames, the interpreter's environments and those of its loaded libraries, and the
values an embedder or the interpreter roots. An embedder calls
`Interpreter::collect_idle` when it has been idle a while, so the collections an
evaluation would run fall in the pause instead. Collection runs only at VM safe
points, never inside a native procedure, so a native can hold `Value`s in Rust locals
while it allocates. [The Scheme heap](learning/scheme-heap.md) explains the design.

**No nested VM runs.** A native procedure never calls Scheme and never re-enters the
VM. Every builtin that calls a procedure back (`apply`, `map`, `call/cc`,
`dynamic-wind`, `with-exception-handler`, `raise`, `force`, ...) is Scheme code or a
call protocol of the VM. `eval`, `environment`, `load`, an import declaration and the
loading of a library are evaluation frames, which read, compile and import in rounds
and call each compiled form as a thunk on the same stacks. The SRFI procedures that
may call a procedure back run in operation frames, which hold every Scheme value on
the value stack, so a chain of operations takes frames, bounded by the recursion
limit, and no Rust stack. This is what keeps collection out of native procedures.

**Dynamic environment and `guard`.** The wind list, the handler stack and the
parameter bindings are persistent linked lists threaded through the control frames,
so saving or restoring the dynamic environment copies three links. `guard` evaluates
its clauses while the frames of the raise are still on the stack, so it keeps the
report's semantics without re-entrant continuations.
[Escape-only continuations](learning/escape-only-continuations.md) explains both.

**Interrupts.** An embedder stops a run from any thread through the `Interrupter`
`Interpreter::interrupter` hands out. The run ends with `Halt::Interrupted`, which no
handler sees and which runs no `dynamic-wind` after thunk. The interrupt holds until
`Interpreter::clear_interrupt`. The VM tests it wherever a run can go on without
bound, a print included, and a native runs to its end.

**Errors.** A native procedure returns a `Result`, and the VM raises an `Err` as an
error object, so `guard` and `with-exception-handler` catch errors from Rust as they
catch errors from Scheme. An error no handler catches reaches the embedder with its
message, its irritants and a backtrace of source spans, each naming its source, byte
range, line and column. `Heap::error_of` reads the same from an error object a
handler caught.

**Results.** `eval`, `run_program` and `call` return a `Fresh`, which borrows the
interpreter so no later evaluation, and so no collection, runs before its value is
read. A `Value` copied out of a `Fresh` is not kept: reading it after a collection
swept its object panics. Objects and symbols belong to one heap, and rooting,
storing or returning another heap's object or symbol panics where it enters.

**Host capabilities.** The crate reads no clock and does not touch the process's
arguments, environment, working directory, standard streams or exit status. The
embedder supplies a `Host` to `Interpreter::with_host` for the current ports, the
clock and the process context, and without one those procedures raise an error that
names the capability. Files are the one thing the crate reaches itself, through
`std::fs`. `exit` ends the evaluation with `Halt::Exit` and never the process. The
library and include resolvers are set on the interpreter.

**Libraries of natives.** An embedder gives Scheme natives one way:
`Interpreter::define_library` names a library and lists its natives, which programs,
libraries and the interaction environment import as they import a standard library.
A native takes an arity, or declares positional, named and rest parameters that the
VM binds in the closure-call binder, so it accepts and refuses the calls a closure
of the same formals does. `Interpreter<E>` is generic over an `Embedding`, which
names the context each run lends the natives.

## Testing

- Each module has in-crate unit tests.
- Conformance comes from chibi-scheme's `r7rs-tests.scm`, vendored with its license
  and split into one file per report section.
- One skip file names every excluded case (re-entrant continuations, rationals,
  bignums, complex numbers, and chibi-scheme behaviour the report does not require),
  each with its reason and the way it must fail. A skipped case that stops failing
  that way fails the run.
- chibi-scheme's tests of SRFI 1, 113, 128, 132, 146 and 146 hash are vendored
  unchanged under `hume-scheme/tests/srfi/` and run through the same skip discipline.
  SRFI 111 and 152 have no chibi tests, so a check reports any name of SRFI 1, 111,
  132 and 152 that no in-crate test calls.
- Printer output that is appearance is tested with `insta` inline snapshots.
  Everything else asserts values.

## Plan

Each step was one commit that built and passed `scripts/test-all.sh` on its own.

1. [x] **Crate, values, heap.** `Value`, the arenas, the symbol table, mark-sweep
   and rooted handles.
2. [x] **Reader.** The full lexical syntax, source spans, and read errors that carry
   a position.
3. [x] **Printer.** `display`, `write` with cycle labels, `write-shared`,
   `write-simple`, and shortest round-trip flonums.
4. [x] **Compiler and VM core.** The core forms, bytecode, flat closures, boxes, tail
   calls, natives, a minimal embedding API and the conformance harness.
5. [x] **Expander.** Hygienic `syntax-rules`, `define-syntax` and its siblings, and
   the derived forms.
6. [x] **Numbers.** The numeric procedures of `(scheme base)` and `(scheme
   inexact)`, overflow errors, radix conversion and the opcode fast paths.
7. [x] **Lists, symbols, equivalence.** Pairs, `(scheme cxr)`, symbols, booleans,
   `eq?`/`eqv?`/`equal?`, `apply` and the list procedures that call back.
8. [x] **Characters and strings.** `(scheme char)` and the string procedures, with
   Unicode case mapping and folding.
9. [x] **Vectors, bytevectors, records.** Their procedures and
   `define-record-type`.
10. [x] **Control.** Multiple values, `dynamic-wind`, escape-only `call/cc`,
    exceptions and `guard`, parameters, and promises.
11. [x] **Libraries and environments.** `define-library`, import sets, programs,
    `eval`, `environment`, `load` and the standard libraries without I/O.
12. [x] **Ports and I/O.** Textual and binary ports, `read`, and the host's current
    ports, clock and process context.
13. [x] **Conformance close-out.** Every suite section enabled, the skip list final,
    and the concepts written up in `docs/learning/`.
14. [x] **Keyword arguments with defaults.** Keyword objects and extended `lambda`
    and `define` formals, bound by SRFI 89's procedure.
15. [x] **Maps and sets.** SRFI 128 comparators, SRFI 146 mappings and hashmaps, and
    SRFI 113 sets and bags, all persistent.
16. [x] **Embedding.** Natives that reach the editor, opaque host types, rooted
    values, interrupts, libraries of natives, and interruptible printing.
17. [x] **Lists, strings, boxes, sorting.** SRFI 1, 111, 132 and 152 in full.
18. [x] **Named parameters of natives.** A native declares optional, named and rest
    parameters, which the VM binds as it binds a closure's.
19. [x] **Lists and hashmaps for natives.** The heap builds and reads lists and
    hashmaps for natives.
20. [x] **Errors natives raise and read.** File errors from natives, and reading the
    error an error object carries.
21. [x] **Brackets.** `[` and `]` read as `(` and `)`.
22. [x] **The editor names no interpreter.** `hume-editor` reaches scripts through
    `hume-scripting` alone, with no Steel names left.
23. [x] **A host on `hume-scheme`.** A second scripting host beside Steel's, tested
    without an editor.
24. [x] **HUME's small libraries.** `(hume fs)`, `(hume process)`, `(hume
    platform)` and `(hume text)` as libraries of natives.
25. [x] **`(hume editor)`.** The editor API as a library of natives.
26. [x] **The switch.** The editor runs on `hume-scheme`, Steel goes, and the
    runtime and core plugins are ported.
27. [x] **Manual and docs.** The manual, changelog and docs describe scripting on
    `hume-scheme`.
28. [x] **What Steel's bugs and gaps left.** Code that existed only for a Steel bug
    or gap removed.
29. [x] **What Steel's speed left.** Code that existed only because Steel was slow
    measured and removed where the plain form is fast enough.
