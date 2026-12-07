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

A SRFI that `hume-scheme` implements is followed the same way: its text, read from
its copy at <https://srfi.schemers.org/> with its post-finalization notes, decides
the behaviour it specifies.

## Design

**Collection.** The heap is collected each time the bytes allocated since the
last collection reach a fixed floor, 4 MiB. The roots are the VM's value stack and
frames, what the interpreter's top level holds (its standard and interaction
environments and the environment of each loaded library), and the values an
embedder or the interpreter roots. A global variable's location lives while a reachable
environment or the compiled code of a reachable procedure names it, and its slot
is reused once neither does. Objects never move, and the free slots at the end of
an arena are given back once collections have not needed them for a while.
The storage an object owns beyond its slot, such as a string's characters, a
record's fields or a closure's captures, is kept when a collection frees the
object, up to the floor's bytes, and serves the objects allocated before the next
collection, which then cost no allocation.

Collections are generational. An object that survived a collection is old. Most
collections are young: they take every old object as live, trace what a write
stored in an old object since the last collection and every global variable's
value, and free only the objects allocated since. A full collection, which also
frees old objects and locations, runs once the young collections since the last
full one have kept the largest of what that one kept, the floor, and an eighth of
the slot bytes it swept. So a young collection's pause follows the floor, not the
size of the live heap, and an old object the program lets go stays until the heap
has doubled. An embedder calls `Interpreter::collect_idle` when it has been idle
a while: it runs a full collection once the young collections have kept the
floor's bytes since the last full one, and a young one when anything was
allocated, so the collections an evaluation would run fall in the pause instead.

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
on the Rust stack. Calls in tail position replace their frame, and a closure that
tail-calls itself restarts its own. A procedure a body defines that is only
called, once from that body and otherwise in tail positions of its own body, as
the procedure of a named `let` or a `do` is, is a loop: it runs in the frame of
the call that enters it, and each call in its body jumps back to its start, so it
needs no closure and its iterations make no call. Non-tail recursion
deeper than a configurable limit raises an error. Instructions name registers of
their frame: its arguments, the variables its scopes bind and the intermediate
values of its expressions. A variable that is assigned and captured lives in a
cell of the frame instead. So does one a body defines that code can reach before
its definition has run, which is read and assigned with a check that raises
`unassigned variable`. A body definition no code can reach early needs no check:
code that runs before it is the code of the earlier inits, and no continuation
re-enters an init, so a variable that occurs in none of them, or follows only
inits that run no code, is an ordinary variable. A closure holds a flat copy of
the variables it captures, and a captured variable that is also assigned lives in
a box both sides share. A closure made before a variable it captures is defined,
the value of an earlier definition or of the variable's own, gets the value once
the definition has run. Global references
resolve at compile time to a location of an environment, a slot of one table the
heap owns, which holds an unbound marker until the variable is defined.

**Primitive inlining.** The standard environment's variables sit at locations no
Scheme code assigns: an import, the REPL's binding of a builtin and a name a
derived form inserts all reach one. A call whose operator resolves to a standard
location therefore evaluates no operator. The two-operand calls of `+`, `-`, `*`,
`=`, `<`, `>`, `<=`, `>=`, `char=?`, `char<?`, `char>?`, `char<=?`, `char>=?`,
`cons`, `eq?`, `eqv?`, `vector-ref` and `string-ref`, the one-operand calls of
`car`, `cdr`, `null?`, `pair?`, `not`, `zero?`, `positive?`, `negative?`,
`vector-length`, `string-length`, `char-alphabetic?`, `char-numeric?` and
`char-whitespace?`, and the
three-operand calls of `vector-set!` compile to an opcode that runs the op on
its operands, with a fixnum fast path for arithmetic. A call of any other builtin
that runs as a native function compiles to a direct call of that function on its
operands' registers, which takes no frame and needs no check of the operator at
run time. The function matches its operand count, and a count it takes none of
raises the wrong-number error at the call. A builtin the VM
carries out, such as `apply`, `values`, a print or a port procedure whose port the call
leaves out, is an ordinary call. So is a call through any other location, a
variable of the REPL or of a library that holds a builtin, and a call through a
name a local binding shadows.

**Top level.** `Interpreter::eval` evaluates as a REPL does (§5.7). Its
environment starts with the core syntax and the builtin procedures imported from
the standard environment, so it is no program (§5.1). It takes import
declarations anywhere among its forms. `import` is no reserved identifier, so a form
headed by it is a declaration only while the environment binds no `import`, and a
call of what the environment binds otherwise. An import binds each name its import
sets yield to the library's binding, in place of what the name was bound to, and code
compiled before keeps the binding it was compiled against. A `set!` of an imported
binding is the error `immutable binding`; a definition of an imported name binds it
to a location of the environment's own, as a REPL permits (§5.2). The name means that
location before the definition's expression is evaluated, and the location is unbound
until the definition has run, so a redefinition that calls itself recurses, and
`(define car car)` raises `unbound variable`. A procedure compiled before the
definition follows it where it can. The first procedure of the environment that reads
a variable of a provided library or of a library of natives reads a location of the
environment's own that holds the import's value, and a definition of the name binds
that location. A standard procedure, whose call is compiled into the op or the native
it runs, and an export of a library written in Scheme, which its library may assign,
are read where they are, and a definition of one after a procedure of the environment
read it is the error `imported binding defined after its use`. A reference outside
every procedure and binding form runs once with its form, and is no such read. The
standard libraries importable are
`(scheme base)`, `(scheme case-lambda)`, `(scheme char)`, `(scheme cxr)`, `(scheme
eval)`, `(scheme file)`, `(scheme inexact)`, `(scheme lazy)`, `(scheme load)`,
`(scheme process-context)`, `(scheme r5rs)`, `(scheme read)`, `(scheme repl)`,
`(scheme time)` and `(scheme write)`, each binding a standard identifier to the one
binding it has in every library. `(scheme r5rs)` lacks the names of `(scheme
complex)` and adds the R5RS keywords the report's list omits. The builtin procedures
are the numeric procedures of `(scheme base)` and `(scheme inexact)`, the pair, list,
symbol, boolean, equivalence, character, string, vector and bytevector procedures of
`(scheme base)` and `(scheme char)`, the `(scheme cxr)` procedures, the port and I/O
procedures of `(scheme base)`, `(scheme file)`, `(scheme read)` and `(scheme write)`,
the procedures of `(scheme time)` and `(scheme process-context)`, and
`procedure?`, `apply`, `map`, `for-each`, `string-map`, `string-for-each`,
`vector-map`, `vector-for-each`, `values`, `call-with-values`,
`call-with-current-continuation` and its abbreviation `call/cc`, `dynamic-wind`,
`with-exception-handler`, `raise`, `raise-continuable`, `error`, `error-object?`,
`error-object-message`, `error-object-irritants`, `make-parameter`, `make-promise`,
`promise?`, `force`, `features`, `eval`, `environment`, `interaction-environment`,
`scheme-report-environment`, `null-environment`, `load`, and `exact->inexact` and
`inexact->exact`, the R5RS names of `inexact` and `exact`.
A top-level `define` of a keyword binds it to a new location (§5.3.1). That is
an error only for an imported keyword in a program or a library (§5.2), which
cannot redefine an imported binding; a definition of the environment's own keyword
binds a new location everywhere.

`Interpreter::run_program` evaluates a program (§5.1) in a new environment that
binds nothing, so a core form is recognized only where an import binds its name to
it. Its form loop is `eval`'s, with one rule more: one or more import declarations
come first. A first form that is none is `program has no import declaration`, and a
declaration after another form is `import declaration after the start of a
program`. An open environment, which a program's forms are compiled in, keeps every
imported binding. Importing a name twice with different bindings is `identifier
imported twice`, and a `set!`, a definition or a `define-syntax` of an imported name
is `immutable binding`. The environment is a heap object rooted for the run, and
its variables are freed with it unless a closure the program returned still names
them.

`eval`, `environment` and `load` run as evaluation frames of the running VM, never
as a run of their own. `eval` compiles its datum in its environment as a top-level
form and calls the form's procedure in its place, with the form's last expression
in a tail context, so an `eval` in a tail context takes no frame. The datum is no
source text: its constants keep their mutability, and an `include` in it has no
including source. In the interaction environment a datum that is an import declaration
imports, as a REPL form does. `environment` starts a frame that imports each
of its sets into a new open environment, which it seals. A sealed environment
accepts no definition (`immutable environment`) and binds no name, so a reference to
a name it lacks is a location only the referencing code names, which is freed with
that code. `scheme-report-environment` and `null-environment` return one sealed
environment each, built once: the `(scheme r5rs)` exports, and those of them that
are syntax. Only the version 5 is accepted.

`load` asks the include resolver for the file, with no including source, and its
frame reads one datum at a time: it compiles each form after the one before it
has run, in the environment it was given, the interaction environment by default,
where an import declaration imports as a REPL form does. Between two datums the
frame keeps the text with the state of the reader that reads it, its position, its
case folding and its buffers, so one reader's buffers serve every datum.

**Literal constants.** The data of a `quote` and of a self-evaluating literal are
immutable (§3.4). Compiling a form marks every pair, vector, string and bytevector
reachable from its constants. The mark is a flag of the object's heap slot and
costs no memory. `set-car!`, `set-cdr!` and `list-set!` raise on a marked pair,
`string-set!`, `string-fill!` and `string-copy!` on a marked string, and
`vector-set!`, `vector-fill!` and `vector-copy!` on a marked vector, and
`bytevector-u8-set!`, `bytevector-copy!` and `read-bytevector!` on a marked
bytevector. So do the SRFI 132 procedures that store into an argument: `vector-sort!`,
`vector-stable-sort!`, `vector-merge!`, `vector-delete-neighbor-dups!`,
`vector-select!`, `vector-separate!` and `vector-find-median!` on a marked vector,
and `list-merge!` and `list-delete-neighbor-dups!` on a marked pair of their lists.
The string `symbol->string` returns is marked too (§6.5), and so are the
strings of `command-line` (its list stays mutable), the string of
`get-environment-variable` and the whole alist of `get-environment-variables`: its
spine, entries and strings (§6.14). No source text holds a mapping, hashmap, set or
bag, so none is ever a literal constant, and a key or element stored in one keeps
its mutability.

**No nested VM runs.** `apply`, `call/cc`, `call-with-values`, `dynamic-wind`,
`with-exception-handler`, `raise`, `raise-continuable`, `error`, `make-parameter`,
`force`, `eval`, `environment`, `load`, `call-with-port`, `call-with-input-file`,
`call-with-output-file`, `with-input-from-file`, `with-output-to-file`, `exit` and
`emergency-exit` are call protocols of the VM, and `parameterize` and `guard` expand
to a call of one. `eval`, `environment`, `load`, an import declaration and the loading
of a library are evaluation frames, which read, compile and import in rounds. A frame
calls the code it compiled as a thunk on the same stacks, and the form after it is
compiled once that thunk has returned. This is what keeps collection out of native
procedures.

The procedures of SRFI 128, 146 and 113 that may call a procedure back are carried
out by the VM in operation frames, which keep a stack of pending entries beside their
slots. An operation calls a native that runs without the VM in place and starts its
frame at its first call that needs the VM, or when the heap asks for a collection
between two answers, so one whose callees are all such natives and that meets no
collection starts none. An operation called while another is being carried on starts
in a frame of its own, so a chain of operations calling operations takes frames, which
the recursion limit bounds, and no Rust stack. Every Scheme value an operation holds
lies on the value stack, where a collection finds it, and operation code never collects
and never runs code. SRFI 1, 132 and 152 add one family each, list, sorting and string
operations, which
run the same way.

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

**Interrupts.** An embedder stops a run from any thread through the `Interrupter`
`Interpreter::interrupter` hands out: the run ends with `Halt::Interrupted`, which no
handler sees and which runs no `dynamic-wind` after thunk, since an after thunk could
run on as long as what it interrupts. The interrupt holds until
`Interpreter::clear_interrupt`, so every run halts at its start meanwhile and an
interrupt that lands between two runs of one embedder's call still stops the next.
The VM tests it where a run can go on without bound: the loop that steps frames, a
call the dispatch loop makes, the restart of a self tail call, an operation between two
answers, and each jump back. The compiler makes every jump back a `JumpBack`, or the
back twin of a loop's test that it repeats at the loop's end, and the verifier refuses
a jump of any other kind that goes back, so a forward jump pays nothing. A native runs
to its end.

**Printing.** The label pass and the text of a print each walk a bounded number of
steps at a time. `write`, `write-shared`, `write-simple` and `display` take their first
round where they are called, and a print that has not ended by then goes on in a frame
of its own, one round of text written to its port per round of the VM, so the
safe point and the interrupt check run between two. The ceiling admits that frame
before the first round, so a print it refuses writes nothing. A print is never a direct
call. The
public `print` takes a limit in bytes, past which it cuts the text at a character
boundary and says so. A cut text is the start of the whole text, though it may lack
the `#n=` of a label whose first `#n#` falls past the cut, and the work it takes follows
the limit, so an embedder that prints an irritant is bounded too. The message of an
uncaught error object is printed so, up to 4096 bytes.

**Errors.** A native procedure returns a `Result`. The VM raises an `Err` as an
error object, so `guard` and `with-exception-handler` catch errors from Rust as
they catch errors from Scheme. A native raises an error `file-error?` holds for
with `Error::file`. An error no handler catches reaches the embedder
with its message, its irritants and a backtrace of source spans, and `Heap::error_of`
reads the same message and irritants from an error object a handler caught. The code
compiled from a text keeps the text, the one the reader already copied, so each entry
gives its source's name, its byte range and, from the text, the line and the column
in characters it starts at with the text of that line, which an embedder shows as it
counts columns. A datum handed to `eval` has no text, and its entries no range.

**Results.** `eval`, `run_program` and `call` return their value or halt as a
`Fresh`, which holds a shared borrow of the interpreter beside it and reads it
through the interpreter's heap. While one lives no later
evaluation compiles, so no collection can sweep the value or an irritant of the
halt's error before it is read; one kept longer is rooted through the `Fresh`. A
`Value` copied out of a `Fresh` is not kept: once a later collection sweeps its
object, reading it panics, as a read through any handle to a swept object does.
`call` takes the procedure and each argument as a `Rooted` and reads every one
before it pushes anything, so a holder of another interpreter's object panics
with the VM untouched. Rooting an object of another heap, or one a collection swept,
panics at once rather than in the next collection. A heap interns the symbols
its values name, so a symbol belongs to the interpreter whose heap interned it,
and a predefined one to every interpreter. A read, a print or a native gets one
heap, so none can pair one interpreter's objects with another's symbols.
Rooting a symbol or an object of another interpreter panics, and so does storing
one through a public heap write or returning or raising one from a native, so a
symbol never reaches a comparison where it would read as a different symbol, and
an object never reaches a read far from where it entered. A value no
heap owns, such as a number, is rooted without a root table entry, so rooting one
to pass to `call` costs no allocation.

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
on its own. Its only process-wide state is the counter that gives each heap a
distinct id. The embedder supplies a `Host` to
`Interpreter::with_host`: the streams behind the initial current input, output and
error ports, the clock behind `(scheme time)`, and the command line and the
environment behind `(scheme process-context)`. Each stream is asked for once, when
the interpreter is built. An interpreter built with `Interpreter::new` has no host:
its current ports are open and raise on any input or output, and a procedure that
needs the clock, the command line or the environment raises an error that names the
capability. Files are the one thing the crate reaches itself, through `std::fs`
(`(scheme file)`). `exit` and `emergency-exit` end the evaluation with `Halt::Exit`
of their status, beside `Halt::Error` for an error, after flushing the output ports;
the crate never ends the process. Tests supply a host whose clock and streams
they control. The library resolver is set on the interpreter, as the include
resolver is.

**Libraries.** `define-library` and `import`, with every kind of import set. The
library resolver the embedder sets on the interpreter maps a library name that is
neither standard, nor provided, nor a library of natives to its source name and text,
which hold one `define-library` of that name. A library's declarations are `export`,
with `rename` specs, `import`, `begin`, `include`, `include-ci`, `include-library-declarations`
and `cond-expand`. A library loads once per interpreter, on its first import, in
frames of the running VM; one whose loading fails is not registered and loads
afresh at the next import. A library that imports itself, directly or through
another, is `library imports itself`, and exporting two different bindings under
one name is `identifier exported twice`. A library's declarations may come in any
order, so an `import` of a name a definition or a reference of its body bound first
is `identifier used before its import`. A standard library is an export list over the
standard environment, so a standard identifier has the one binding in every library
that exports it. A name that starts with `scheme` and is none of those this crate
provides is an unknown library, and the resolver is not asked for it. A `(library
⟨name⟩)` feature requirement asks the resolver for a library that is not loaded,
and the next import of that name loads from the source it gave.

**Libraries of natives.** An embedder gives Scheme natives one way, as a library of
natives: `Interpreter::define_library` names the library and lists its natives,
each a name, the calls it takes and a function. A native takes the argument counts
of an arity, or declares parameters: required and optional positional ones, named
ones, and rest arguments. The VM binds a call to them in the closure-call binder, so
such a native takes and refuses the calls a closure of the same formals does, and it
is given the slots a closure's body would read: a value for each required parameter,
a value and a supplied flag for each optional and each named one, then the rest
arguments. A program, a library and
the interaction environment import one as they import a standard library, the
resolver is never asked for it, and a `(library ⟨name⟩)` feature requirement finds
it. Its name is not empty, starts with neither `scheme` nor `srfi` and is no library's
already defined. `Interpreter<E>` is generic over an `Embedding`, which names the context
each run of `eval`, `run_program` and `call` lends the natives, so the context can
borrow the embedder's state for that run alone. A native is a plain function of the
context, the heap and its arguments, and calls no Scheme. Every path that makes a
call holds the context of the run, so a native runs where it is called, as a builtin
does: on the registers for a call instruction, and in place of the call for `map`'s,
`apply`'s or an operation's, which needs no frame for it. The call of a native that
declares parameters is made out of line, where the binder runs, so the call of every
other native keeps its code, and an operation that calls one starts its frame for the
call. `Heap::accepts` tells whether a
procedure takes a count of arguments that holds no keyword object, for an embedder
that checks a callback before it stores it: each kind of procedure answers by the
rule its call checks, and an escape procedure takes any count. It answers nothing for
a value that is no procedure.

**Opaque values.** A Rust value of a type that implements `Opaque` enters Scheme as
an opaque value, made by `Heap::alloc_opaque` and read back as its own type by
`Heap::opaque`. It holds no Scheme value, so the collector traces nothing in it.
`eqv?` and `eq?` take it for itself alone, `equal?` takes two for equal when they are
of one type that `Eq` calls equal, and `default-hash` hashes one by its `Hash`, through
a hasher that gives the same hash in every run, so a hashed collection finds a key by
an equal value. `write` and `display` print the text its type writes, such as
`#<pane 1>`. The default comparator ranks opaque values among every other value, so a
registered comparator can order them, and two that none orders have no order, as two
mappings have none: an order by identity would contradict their equality.
`Interpreter::make_rooted` builds a value with the heap between runs and roots it,
for an argument of a later `call`, such as an opaque value a callback receives.

**Keyword arguments.** A keyword object is the value written `#:name`: the reader
makes it from the name as it makes an identifier, folded under `#!fold-case`, and
`write` prints it back as `#:` and the name in the form a symbol's name takes, so a
name that is no identifier is in bars. It evaluates to itself, `eqv?` compares it by
name, and `syntax-rules` matches it in a pattern as a constant. `keyword?`,
`keyword->string` and `string->keyword` are bound in the interaction environment and
in no library. `lambda` and `define` take extended formals: positional parameters,
the required ones `v` and then the optional ones `(v default)`; named parameters,
each `#:name v` or `#:name (v default)`, which a call may give in any order; and a
rest parameter after a dot. The two sections are contiguous and come in either order, a
variable or a name appears once, and a malformed list is a syntax error. A call binds
by SRFI 89's procedure: each section, in the order the formals write them, takes
from the head of the arguments, the positional parameters in order and the named ones
by the keyword objects they meet, and the rest parameter takes what remains. A default
runs only when its parameter is absent, in a scope that holds the parameters before
it. An optional positional parameter takes the
next argument whatever it is, so with a named section after it a keyword object in
that place is its value. `hume-scheme` follows SRFI 88 for the keyword object type and
its three procedures, and SRFI 89 for the sections, the binding order, the evaluation
of defaults and the error cases. Where this page says "keyword" alone it means the
syntactic keyword of the report; the SRFI 88 value is a keyword object.

The expander rewrites a lambda with extended formals into a lambda over raw
parameter slots, each optional and named parameter with a slot for its value and one
for whether it was supplied, whose body binds the written variables with `let*` and
evaluates a default only where its supplied slot is false. The compiled code carries
a descriptor of the formals, which the rewrite and the VM both read to find a slot.
The VM binds the arguments into the slots in the closure-call funnel, as a third kind
of clause beside a lambda's and a `case-lambda`'s. The self tail call, loop inlining
and the other formals keep their code, and the ordinary call adds only the test for
the third kind of clause, with the binder out of line.

It differs from the standards in what it leaves out and where it is stricter. Its
notation is `#:name` and extended `define` and `lambda` formals, in place of SRFI
88's `name:` and SRFI 89's `define*` and `lambda*`, and so it provides no `srfi-88`
or `srfi-89` feature identifier. Every case SRFI 89 calls an error is signaled, as an
error object with the procedure among its irritants, and the keyword object for a
named argument: too few arguments, arguments left with no rest parameter, a keyword
object with no value after it, one no named parameter has, one given twice, and a
required one missing. These errors are raised before any default runs. `case-lambda`,
`define-values`, `let-values` and `let*-values` take identifier formals only.
The standard procedures and the syntactic forms take no keyword options. A native of
a library of natives takes them when it declares named parameters.

**Brackets.** The report says "the following four characters from the ASCII
repertoire are reserved for future extensions to the language: `[ ] { }`" (§7.1.1).
`hume-scheme` extends the reader with the first two, which `runtime/` and the plugins
write: `[` and `]` read as `(` and `)`, so `(let ([x 1]) x)` is `(let ((x 1)) x)`.
This is R6RS's syntax (§4.2), which pairs brackets as it pairs parentheses, lists
both among its delimiters and reserves `{` and `}`. Racket reads brackets the same
way but reads braces as lists too. A
list closes with the kind of bracket that opened it, and a closing bracket of the
other kind is a read error, also in a vector or a bytevector, which open with `#(` and
`#u8(` only: `#[` and `#u8[` are unknown `#` syntax. The mismatch is reported at the
closing bracket, ahead of a missing datum after a dot, so `[a . )` fails at its `)`.
Inside `#u8(`, `[` is not a byte, as `(` is not. `[` and `]` are delimiters, as
`(` and `)` are, so `a[b]` is the symbol `a` and a list. `write` prints every list
with parentheses. `{` and `}` are reserved: a token that starts with one is a read
error, and neither is a delimiter, so `a{b` is an invalid identifier.

**Maps and sets.** `hume-scheme` implements three SRFIs in full: SRFI 128
comparators, SRFI 146 mappings, and SRFI 113 sets and bags. SRFI 146 comes in both
of its libraries, `(srfi 146)`, whose keys are ordered by the comparator, and
`(srfi 146 hash)`, whose keys are hashed. `cond-expand` recognizes `srfi-113`,
`srfi-128` and `srfi-146`. The four libraries are provided by the crate: importing
one never asks the include resolver, its names are bound by that import only, and a
name two of them export, such as `comparator?`, is one binding. `(srfi 146 hash)`
names are `(srfi 146)`'s, but the ones for ordered keys, with `mapping` replaced by
`hashmap`, so the hashed twin of `mapping-map->list` is `hashmap-map->list`.

Mappings, hashmaps, sets and bags are persistent: no procedure changes one, and an
update of one entry returns a new collection that shares all but O(log n) of its
structure with its argument. A mapping is a weight-balanced tree and the hashed
kinds are hash tries, both of heap nodes. A procedure of these libraries that may
call a procedure back, a comparator's or one its caller passes, is carried out by
the VM in an operation frame (see "No nested VM runs"). A comparator nested in
comparators, and a key located with no comparator question, take no Rust stack.

A native asks no comparator, since asking may call a procedure. `Heap::alloc_hashmap`
builds a hashmap under the default comparator from keys that are symbols or strings,
which the heap alone hashes and equates as that comparator does, and
`Heap::hashmap_entries` walks the entries of a hashmap of any comparator.
`Heap::alloc_list` builds a list, and `Heap::list` reads one whole, or raises for an
improper or circular one: a native runs to its end, so it never walks a list itself.

**Linear updates and iteration.** A linear-update procedure, whose name ends in `!`,
returns a new collection as its pure twin does. It also takes every mapping and
hashmap it is given: any later procedure of these libraries that takes one as its
mapping or hashmap raises `mapping used after a linear update` or `hashmap used
after a linear update`, while `mapping?`, `hashmap?`, `default-hash`, `equal?` and
`write` still accept it. A set or bag is never taken, so `set-adjoin!` leaves its
argument as it was and a program must use the result.
An iteration walks the collection as it was when the iteration started, whatever its
procedure does: a `set-for-each` whose procedure adjoins to the set it walks visits
the original elements and nothing more, and a `mapping-for-each` whose procedure
calls `mapping-set!` on the mapping it walks finishes over the original entries, and
a `mapping-ref` on that mapping afterwards raises. A mapping iterates in key order
(`mapping-fold/reverse` in reverse), the hashed kinds in hash order, and a bag once
per occurrence of an element except in the `-unique` procedures and in `bag-filter`,
`bag-remove` and `bag-partition`, which decide once for an element and all its
occurrences.

**`equal?` and hashes.** The SRFIs leave `equal?` on these types unspecified. Here
it compares by content and calls no comparator. Two mappings, two hashmaps, two sets
or two bags are `equal?` when they are one object, or when they have the same
comparator object, the same size and entries that agree in the collection's
canonical order, with keys, elements and values, a bag's counts among them, compared
by `equal?`. The canonical order of a mapping is its key order. That of the hashed
kinds is their hash order, the entries that share a hash taken as a multiset. A
mapping and a hashmap are never `equal?`. Two consequences follow. The comparator
object decides: `make-default-comparator`, `make-eq-comparator`,
`make-eqv-comparator` and `make-equal-comparator` each return one object per
interpreter, so sets built under two calls of one of them can be `equal?`, and sets
built under two comparators made by `make-comparator` never are. And the stored
hashes decide the pairing: keys are compared by `equal?` even when the comparator's
own equality is coarser, so under a case-insensitive comparator the sets `{"a"}` and
`{"A"}` are not `equal?` though `set=?` calls them equal, and under the eq or eqv
comparator, whose hashed collections hash a heap object by identity, two sets holding
distinct but `equal?` strings are not `equal?` while two holding the same symbols are.

`default-hash` reads a collection that no registered comparator accepts through what
`equal?` compares: a mapping's size, keys and values in key order, and for a hashed
kind its size and the stored hash of each key in hash order, never the keys or values
themselves. It examines at most 64 values of its argument, in print order, so it
returns on a circular value and gives `equal?` values one hash, and it hashes a NaN by
its bits instead of raising. Every built-in hash is below 2^32, so `(hash-bound)` is
4294967296 and `(hash-salt)` is 0, and every one but the identity hash of a heap
object is a function of content only. The identity hash of a heap object is a function
of the object's place among the allocations of its kind, never of the heap's own
identity. A collection whose keys hash by content therefore prints in the same order
in every run and interpreter, and one keyed by heap objects hashed by identity takes
the order its allocation order gives it. A hash a made comparator's procedure returns
must be an exact non-negative integer, and a hashed collection keeps it modulo 2^32.

**Argument order and printing.** `set-map`, `bag-map`, `set-unfold` and `bag-unfold`
take SRFI 125's argument order, `(set-map proc comparator set)` and `(set-unfold
stop? mapper successor seed comparator)`, which SRFI 146's `mapping-map` and
`mapping-unfold` use and SRFI 113's post-finalization note 2 encourages, in place of
the order SRFI 113's text gives. A call in SRFI 113's order raises. The SRFIs give
these types no printed form. `write` and `display` print the kind and the contents,
as `#<mapping (a . 1) (b . 2)>`, `#<hashmap ...>`, `#<set 1 2 3>` and `#<bag 1 1 2>`,
with elements printed as a pair's are, cycle labels included. An ordered mapping
prints in key order, the others in the order of their hashes, and a bag prints an
element once per occurrence. A comparator prints as `#<comparator>`.

**Errors the SRFIs leave open.** Every case an SRFI calls an error is signaled as an
error object, the comparator's type test on every key or element an operation takes
included, but for four. The four cases are not signaled:
- A key or element mutated while a collection holds it, as other Schemes leave it:
  SRFI 113 and 146 make it an error only while the object is contained, which only
  a garbage collection can tell for a persistent collection. A change a
  comparator reads leaves the collection's order or hashing stale, so a lookup can
  miss. A key may even come to reach its own collection; `equal?`, `write` and
  `default-hash` still end on it.
- A comparator whose procedures have a side effect or disagree with each other, such
  as an ordering that is no total order. A collection answers by what its procedures
  returned when it asked, and nothing checks them.
- Registered comparators whose type tests overlap. The default comparator gives a
  value to the first registered comparator whose type test accepts it. Registering a
  comparator whose type test accepts every value, the default comparator or an eq,
  eqv or equal comparator, raises `comparator accepts every value`: it accepts the
  values of the types SRFI 128 forbids a registered comparator to accept.
- A NaN or a cycle inside an object that a made comparator's procedures receive.

A NaN or a cycle is checked only where the crate's own code walks the object. A NaN
that is a key or an argument of a comparator procedure raises `comparator given a
NaN` under every comparator but the eq, eqv and equal ones, which accept it. A NaN
inside an object raises where the default comparator's walk meets it, and a circular
structure raises `circular structure` where the default comparator's walk or a list
comparator's walk meets the same objects again.

**Readings of the SRFIs.** Where an SRFI's text can be read two ways or says nothing,
the code does this.
- Comparators. A vector comparator orders lexicographically, a shorter vector first
  and, for equal lengths, by the first pair of elements that the element equality
  tells apart: SRFI 128 says the vector is less "if any pair of elements returns
  #t", which is not antisymmetric. `=?` and its siblings apply the comparator's
  predicates to adjacent objects and run no type test, as the text gives them none.
  `comparator-if<=>` evaluates its comparator, which is the default comparator when
  omitted, and its two objects once, raises unless the comparator's type test accepts
  each object, then asks the ordering, then the equality, and evaluates one branch.
  A made comparator given #f as its ordering or hash has a procedure that raises in
  its place, and `comparator-ordered?` or `comparator-hashable?` is #f. A made
  comparator given no hash whose equality is `eq?`, `eqv?`, `equal?`, `string=?` or
  `string-ci=?` hashes, in a hashed collection only, with the identity hash, the
  identity hash, `default-hash`, `string-hash` or `string-ci-hash`;
  `comparator-hashable?` stays #f for it.
- The default comparator ranks values by kind: the empty list, pairs, booleans,
  characters, strings, symbols, numbers, vectors, bytevectors, keyword objects, the
  values of registered comparators in registration order, then every other value. A
  lower rank precedes. Within a rank pairs and vectors compare by the default
  comparator again, strings and symbols by their text, bytevectors by length and then
  bytes, and every other value by `equal?` and, for order, by kind and then by
  identity. Two mappings, two hashmaps, two sets or two bags have no order. Its hash
  is `default-hash` for every value, which hashes a value a registered comparator's
  type test accepts by that comparator's hash, so two values it calls equal are one
  key of a hashed collection; `default-hash` raises what that type test or hash
  raises. A registered comparator whose hash is `default-hash` itself, a set, bag
  or hashmap comparator or one made with `default-hash` as its hash or with `equal?`
  and no hash, is not asked: `default-hash` hashes the value as an unregistered one.
  The eq, eqv and equal comparators are unordered, and their hash function is
  `default-hash`, as SRFI 128 says. A hashed collection of the eq or eqv comparator
  hashes its keys by identity, as it does under a made comparator of `eq?` or `eqv?`
  with no hash: both hashes agree with `eq?` and `eqv?`, and only the order of
  iteration, which no procedure specifies, tells them apart.
- Ordered construction. `mapping/ordered`, `alist->mapping/ordered`,
  `mapping-unfold/ordered` and `mapping-map/monotone` need strictly ascending keys:
  an equal adjacent key raises, as SRFI 146 says "strictly monotone" of
  `mapping-catenate` and `mapping-map/monotone`.
  The keys of `alist->mapping/ordered!` ascend among themselves, and each is then
  added to the mapping when it is missing, as `alist->mapping!` adds it.
  `mapping-catenate` needs `m1` and `m2` to share one comparator object; under that
  comparator only the new key is checked, against the greatest key of `m1` and the
  least of `m2`, and under another every key is checked, `m1`'s, the new one and
  `m2`'s, as one ordered sequence. `mapping-catenate!` takes the four arguments the
  text gives it and uses the mappings' comparator.
- Bags. `bag-delete` and `bag-delete-all` remove every occurrence of an element. A
  bag stores the first element added of those its comparator calls equal, with a
  count; `bag-replace` and the `update` and `remove` of `bag-search!` act on that
  stored element and its count. Union keeps the largest count of an element,
  intersection the smallest, difference subtracts the counts of the other bags down
  to 0, xor takes the absolute difference, `bag-sum` adds counts and `bag-product`
  multiplies them. Counts are fixnums, and arithmetic that passes them raises
  `exact integer overflow`. The count of `alist->bag` and the factor of `bag-product`
  must be an exact non-negative integer; `bag-increment!` and `bag-decrement!` take
  any exact integer and leave a count no lower than 0.
- Searches. `mapping-search`, `set-search!` and their twins check what `failure` and
  `success` return: one of the two continuations must have been invoked once, and what
  the procedure returns must be the two values it computed, so a procedure that
  invoked none, or invoked one outside tail position and returned something else,
  raises.
- Comparators of collections. `make-mapping-comparator` orders two mappings of one
  key comparator by comparing their key sequences first, lexicographically under the
  key comparator with a proper prefix first, and only when the sequences are equal by
  their values in key order under the value comparator's ordering, so the mapping of
  `a` to 2 and `b` to 1 precedes the mapping of `a` to 1 and `c` to 1. Two mappings
  of distinct key comparators raise. A mapping comparator has no hash, a hashmap,
  set or bag comparator no ordering, and the hash of the last three is
  `default-hash`'s. `mapping-comparator` and `hashmap-comparator` are the makers
  applied to the default comparator, and none of the four is registered with the
  default comparator. `mapping=?` and `hashmap=?` return #f for distinct key
  comparators, and every other relation, `set=?` and `bag=?` included, raises.
  `set=?` and its siblings accept one set, which gives #t, as `mapping=?` accepts one
  mapping.

**Lists, strings, boxes, sorting.** `hume-scheme` implements four more SRFIs in full:
SRFI 1 lists, SRFI 111 boxes, SRFI 132 sorting and SRFI 152 strings, as the libraries
`(srfi 1)`, `(srfi 111)`, `(srfi 132)` and `(srfi 152)`, each exporting exactly its
SRFI's index. `cond-expand` recognizes `srfi-1`, `srfi-111`, `srfi-132` and
`srfi-152`. The crate provides them as it provides the libraries of the maps and sets:
importing one never asks the include resolver, and its names are bound by that import
only.

A name one of them shares with the standard environment is that standard binding, so a
program that imports `(scheme base)` and `(srfi 1)` binds `map` once. They are
SRFI 1's `cons`, `list`, `car`, `cdr`, the 28 compositions `caar` to `cddddr`,
`length`, `append`, `reverse`, `list-ref`, `map`, `for-each`, `member`, `assoc` and
their siblings, and the 28 names of SRFI 152 that its index marks as R5RS, R5RS+ or
R7RS-small, with `string-map`. The standard `string-map` follows SRFI 152: each value
`proc` returns is a character or a string, and the result is their concatenation; any
other value raises. An R7RS program whose `proc` returns a string by mistake therefore
gets a longer string and no error. `(srfi 1)` exports neither `list-tail` nor `list?`.

A box is a type disjoint from every other. `eqv?`, `eq?` and `equal?` compare boxes by
identity. A box prints as `#<box 42>`, with datum labels where it reaches itself, and
evaluates to itself as a datum. `freeze` does not enter it, as it does not enter a
record. There is no `#&` syntax, no `immutable-box` and no autoboxing.

A procedure of the four libraries that may call a procedure back runs each call through
the VM, so an interrupt stops it between two calls and a collection runs between two
answers. None is bounded by the recursion limit in the length of its argument: `fold-right`,
`unfold`, `filter`, `list-merge!`, the sorts and `string-unfold` complete on a million
elements. Where the text leaves the order open, a procedure argument is called left to
right, once per element. A sort asks its ordering at most n⌈log₂ n⌉ questions, a merge or
a sortedness check n - 1, and the selections and medians a number linear in n whatever
the order of the vector.

Choices the texts leave to the implementation:
- The linear-update procedures of SRFI 1, `list-sort!` and `list-stable-sort!` are their
  pure twins: they change no argument and take a literal constant. The other `!`
  procedures of SRFI 132 change their argument, `list-merge!` and `list-delete-neighbor-dups!`
  by relinking its pairs.
- `lset-union` conses onto the front in the second list's order, as the text's algorithm
  does. `lset-xor` follows the text's two-sided definition and assumes no symmetry of its
  equality: it keeps an element of one list by that list's own test.
- A result shares with an argument only where the text requires it: `take` and
  `drop-right` of a non-empty list return fresh pairs, `drop` and `take-right` a tail of
  their argument, and every non-empty string of SRFI 152 is newly allocated.
- A search that finds its element in a dotted list succeeds. `list=` raises on a
  circular list.
- Every sort is stable. `vector-find-median` and `vector-find-median!` give `mean` the two
  middle elements in the order of their positions in the vector as the caller passed it.
- `string-split` with an empty delimiter counts its splits against `limit`. `string-map`
  copies each string `proc` returns when it returns it.

Every case a text calls an error is signaled as an error object, among them a dotted or
circular list where the procedure takes no such list, an index or range out of bounds, a
non-procedure where a procedure is taken, `unbox` and `set-box!` of a non-box, and a
`vector-merge!` target that overlaps a source. Four kinds of case are not signaled, as no
check can find them:
- A procedure argument with side effects or one that is not functional, as the `pred` of
  SRFI 152 and every procedure SRFI 1 takes.
- An equality not consistent with `eq?` (`list=`, the `lset` procedures).
- An ordering or equality that breaks SRFI 128's requirements (SRFI 132). A procedure
  answers by what its arguments returned, terminates, and returns a permutation of its
  input where it sorts or selects.
- A `ridentity` that is no right identity (`reduce`).

`null-list?` answers from its argument alone, `()` with #t, a pair with #f and any
other value by raising `not a list`: a walk per call to find a dotted tail would make
the loop that ends on it quadratic.

## Testing

- Each module has in-crate unit tests: heap, reader, printer, compiler, VM,
  expander.
- Conformance comes from chibi-scheme's `r7rs-tests.scm`, which follows the
  report's own examples section by section. It is vendored with its license beside
  it, after checking that license, and split into one file per report section.
  Each sub-step enables its sections before it implements them, and sees them fail
  first.
- One skip file names every excluded case (re-entrant continuations, rationals,
  bignums, complex numbers), each with its reason. Twelve forms of section 6.13
  test an output or syntax of chibi-scheme that the report does not require: the
  text of a written symbol with a backslash or one that looks like `+NaN.0`, the
  exponent markers `s`, `f`, `d` and `l`, and the `e+308` layout of a flonum. Each
  skipped form states how it fails, by raising an error with a given message or by
  giving another value, and must fail that way; a text the file names as unreadable
  must still be rejected by the reader. Otherwise the run fails.
- chibi-scheme's tests of SRFI 128, 146, 146 hash and 113 (release 0.12) are vendored
  unchanged under `hume-scheme/tests/srfi/` and run through the same skip discipline,
  each test judged under its own datum. The skips are the four `comparator-min` and
  `comparator-max` tests, which name procedures SRFI 128 does not define; five in
  SRFI 146 that key or compare mappings under the default comparator, which orders
  none;
  twenty-five in SRFI 113 that call `set-map`, `set-unfold`, `bag-map` or `bag-unfold`
  in SRFI 113's order or read the argument of a linear update after dropping its
  result; and none in SRFI 146 hash.
- chibi-scheme's tests of SRFI 1 and SRFI 132 are vendored the same way, with no skip.
  The runner supplies `(chibi test)`, `(srfi 8)` and `(chibi)` itself, and a file that
  imports `(srfi 1)` gets the crate's.
- No chibi test exists for SRFI 111 or SRFI 152, so in-crate tests cover every
  procedure of SRFI 1, 111, 132 and 152: a check over the export lists and the test
  sources reports a name that no test of these libraries calls.
- Printer output that is appearance (how `write` renders a float, a character or a
  cycle) is tested with `insta` inline snapshots. Everything else asserts values.

## The scripting API

What steps 23 to 26 build for `init.scm` and the plugins. A call this section
does not name keeps its name, its arguments and its behaviour.

**Layers.** A script runs on R7RS-small, the SRFIs `hume-scheme` provides, and
HUME's libraries. `init.scm` and every plugin find all three already imported, and
import none of them. `init.scm` and each plugin run in an interaction environment of
their own, so a top-level definition is private to the file or plugin that makes it,
and the files a plugin's body loads share that plugin's environment. A definition of
an imported name binds it as the REPL's does, so the procedures written above it call
it too, but a definition of a standard procedure, or of a procedure of HUME's
libraries written in Scheme, is an error once one of them calls it:

| Library | Holds |
|---|---|
| `(hume editor)` | Settings, keys, commands, plugins, hooks, registers, buffers, edits, widgets, decorations, completion, syntax, language servers, timers, `log!`, `error-text`, `command-exists?` |
| `(hume fs)` | Directories, paths, files, locks, `read-data-file`, `data-file`, `data-file-names` |
| `(hume process)` | `run-capture!`, `spawn-async!`, `cancel-async!`, `run-inline-output!`, `find-program`, `path-programs` |
| `(hume platform)` | `platform-os`, `platform-arch`, `hume-version`, `hume-version>=?` |
| `(hume text)` | `regex`, `string-matches`, `split-words`, `string-common-prefix`, `string-fit`, `string-width`, `diff-lines`, `diff-words`, the `json-` procedures |

A library whose procedures are all natives is a library of natives. One with
procedures written in Scheme (`call!`, `load-plugin!`, `debounce`, `debounce-by`,
`live-picker!`, `picker-command-source`, `read-data-file`) is source the library
resolver serves, over a private library of natives that no script imports.

**Dispatch stays in Scheme.** `call!`, the finishing of a paste and the activation of
a plugin call procedures back, which a native cannot, so they are Scheme procedures
over natives of the private library. A plugin's file is loaded with `load` through
the include resolver, which takes its path as a value, so a path or a command name
may hold any character.

**Keyword arguments.** An editor function with keyword arguments is one native that
declares them, and the VM binds them (step 18). No Scheme procedure exists only to
turn keyword arguments into positional ones: the natives behind `define-command!`,
`lsp-request!`, `picker!`, `buffer-text`, `run-capture!` and the other such
functions take their public names, and `define-language!`, `configure-language!`
and `register-grammar!` are natives too.

**Structured values.** A value with named parts that a script passes or receives (a
decoration entry, a diagnostic, a request's error, a program's result, a plugin's
configuration) is a SRFI 146 hashmap over the default comparator, with symbol keys,
or string keys where it mirrors JSON. A native builds one over the heap's default
comparator and reads one by walking its entries, so a hashmap of any comparator
reads (step 19). A list a native takes is read whole first, and an improper or
circular one is an error.

**JSON.** A JSON handle stays an opaque value read with `json-ref`. JSON `null`
decodes to the symbol `null`, which `eq?` tests, and encodes from it; any other
symbol encodes as its name.

**Symbols.** A symbol the editor hands a script is `eq?` to the same symbol written
in the script.

**Callbacks.** A call that takes a procedure to call later checks it with
`Heap::accepts`, whatever kind of procedure it is. A handler of
`on-before-buffer-save` accepts one argument or two, not both, and one that accepts
two is given `done`.

**Errors.** A failure to read, write, create, rename or delete a file raises an error
object `file-error?` holds for (step 20). `error-text` is the text HUME reports for a
raised value: an error object's message, then its irritants as `write` prints them,
and any other value as `display` prints it. The report of an error no handler took
uses the same function.

**Messages.** `(log! severity message irritant ...)` reports `message` and its
irritants as `error-text` reports an error object's message and irritants, so a
script puts a value in a message without making a string of it first. `to-string` is
not provided: an error names a value as an irritant of `error`, a message as one of
`log!`.

**Output.** The editor holds the text a script writes to the current output port.
In an `#:inline-output` command it writes the text to the terminal before each
program the command runs and when the command ends, so the text and the program's
output keep their order. Anywhere else each line is a `'trace` message in
`:messages`. Text written to the current error port follows the same rule, as an
`'error` message. No write raises, and `print!` is not provided.

**Filesystem.** `(scheme file)` opens, tests and deletes files. `(hume fs)` adds the
rest, each path taken as a HUME call takes one, a relative path against the editor's
working directory:

| Call | Meaning |
|---|---|
| `(dir? path)`, `(file? path)` | Whether `path`, links followed, is a directory or a regular file |
| `(symlink? path)` | Whether `path` itself is a symbolic link |
| `(dir-entries dir)` | The names in `dir`, sorted. Raises when `dir` cannot be read, a missing one included |
| `(make-dir! dir)` | Creates `dir` and its missing parents. A directory already there is success |
| `(remove-dir! dir)` | Deletes `dir` and everything in it. A missing `dir` is success |
| `(remove-file! path)` | Deletes the file. A missing one is success, where `delete-file` raises |
| `(rename-file! from to)` | Renames as the operating system does |
| `(read-file path)` | The file's whole text |
| `(write-file! path text)` | Creates the file with `text`, or replaces its content |
| `(path-parent path)`, `(path-file-name path)` | The parts Rust's `Path` gives, `#f` where there is none |
| `(path-absolute? path)` | Rust's `Path::is_absolute` |
| `(path-separator)` | The operating system's separator |

`data-dir`, `runtime-dir`, `home-dir`, `cwd`, `set-cwd!`, `path-join`,
`path->display`, `safe-path-segment?`, `replace-dir!`, `try-lock-file!`,
`unlock-file!`, `first-path-outside` and `path-entries` are as they are. The script
budget stops for a tree delete, for `replace-dir!`, for `first-path-outside` and
while a program runs, and counts everything else.

**Platform.** `(platform-os)` is `macos`, `linux` or `windows`, and
`(platform-arch)` the target architecture, both symbols. The feature identifiers of
`cond-expand` name no Linux but a GNU one, so they cannot stand in for the first.

**Standard procedures in place of HUME's and Steel's.** `file-exists?`,
`delete-file`, `get-environment-variable` and `current-jiffy` take the place of
Steel's `path-exists?`, `delete-file!`, `maybe-get-env-var` and
`current-milliseconds`. The environment is the one HUME started with, and the clock
is the editor's. SRFI 1's `find` and `concatenate` take the place of `stdlib/find`
and `stdlib/concat`, and `write-file!`, `remove-dir!`, `remove-file!`, `dir-entries`
and `path-absolute?` those of `stdlib/write-file!`, `stdlib/delete-dir!`,
`stdlib/delete-file!`, `stdlib/list-entries` and `stdlib/path-absolute?`.
`read-data-file` reads with `read`, which raises on malformed text, and keeps its
own contract: one top-level datum, and an error that names the file.
`command-exists?` answers from the command registry and the export lists of HUME's
libraries, and evaluates nothing. `resolve-plugin-path` is not provided: `plugin-dir`
gives a plugin its own files.

**Programs.** HUME's four calls are the only way to run a program, and none writes to
its input.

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
11. [x] **Libraries and environments.** `define-library`, import sets (`only`,
    `except`, `prefix`, `rename`), renamed exports, programs, immutable imports,
    `eval`, `environment`, `interaction-environment`, `scheme-report-environment`,
    `null-environment` and `load`. The standard libraries `(scheme ...)`: `base`
    without its port and I/O procedures, `case-lambda`, `char`, `cxr`, `eval`,
    `inexact`, `lazy`, `load`, `repl` and `r5rs`.
12. [x] **Ports and I/O.** Textual and binary ports, string and bytevector ports,
    `read`, `read-error?` and `file-error?`, the read and write procedure families,
    and the host's current ports, clock and process context. The standard libraries
    `(scheme file)`, `(scheme process-context)`, `(scheme read)`, `(scheme time)`
    and `(scheme write)`, and the port and I/O names of `(scheme base)` and
    `(scheme r5rs)`.
13. [x] **Conformance close-out.** Every suite section enabled and the skip list final.
    The concepts that came up along the way (an arena heap with handles, a bytecode
    VM, hygiene) written up in `docs/learning/` if they are not yet.
14. [x] **Keyword arguments with defaults.** Keyword objects, and `lambda` and `define`
    formals with optional positional and named parameters, rest parameters and
    defaults, bound by SRFI 89's procedure. The bench table gains the keyword calls row.
15. [x] **Maps and sets.** SRFI 128 comparators, SRFI 146 mappings, ordered and
    hashed, and SRFI 113 sets and bags, all persistent, with `equal?` comparing them
    by content, `write` printing their contents, and SRFI 125's argument order for
    `set-map` and `set-unfold`.
16. [x] **Embedding.** What `hume-scripting` needs from the interpreter: natives
    that reach the editor, opaque host types with their own printing, equality and
    hashing, values rooted across evaluations, an interrupt another thread can raise
    and no handler can catch, and error spans mapped back to their source file.
    An embedder provides libraries of natives under names of its own, which a
    program, a library or the interaction environment imports as it imports a
    standard library, since a program's environment binds no name it does not
    import. Printing becomes a call protocol that prints a bounded part of the value each
    round and hands it to the port, so a print whose text has no end, such as
    `write-simple` of a circular list, or whose text is far larger than the value it
    prints, can be interrupted between rounds.
17. [x] **Lists, strings, boxes, sorting.** SRFI 1 lists, SRFI 111 boxes, SRFI 132
    sorting and SRFI 152 strings, each in full and provided by the crate as the
    SRFIs of step 15 are: importing one never asks the include resolver, and
    `cond-expand` recognizes `srfi-1`, `srfi-111`, `srfi-132` and `srfi-152`.
18. [x] **Named parameters of natives.** A native of a library of natives declares
    optional positional parameters, named parameters and rest arguments, and the VM
    binds a call's arguments to them as it binds a closure's extended formals. The
    bench gains the native keyword calls row.
19. [x] **Lists and hashmaps for natives.** The heap builds a list from a slice and
    reads a proper list whole, builds a hashmap over the default comparator from
    symbol and string keys, and walks the entries of any hashmap.
20. [x] **Errors natives raise and read.** A native raises a file error, and reads
    from an error object the error a run would end with.
21. [x] **Brackets.** The reader extensions `runtime/` and the plugins use: `[` and
    `]` read as `(` and `)`. A list closes with the kind of bracket that opened
    it, and `{` and `}` stay reserved.
22. [ ] **The editor names no interpreter.** `hume-editor` reaches a script through
    `hume-scripting`'s types alone and depends on no interpreter crate. No Rust
    item, setting or message that outlives the Steel host keeps a Steel name: the
    types the editor holds, the two budget settings, the statusline prefix, and so
    on for every type, macro and setting. Scripts still run on Steel.
23. [ ] **A host on `hume-scheme`.** `hume-scripting` stays a separate crate and
    gains a second host beside the Steel one, which the editor does not use yet:
    `ScriptCtx`, the context its `Embedding` names; evaluation, calls and rooted
    callbacks; the script budget on the interrupter; error reports with their
    source spans; the `Host` behind the current ports, the clock and the
    environment; the include and library resolvers; the editor's handles as opaque
    values; argument decoding; and JSON. Its tests run it without an editor.
24. [ ] **HUME's small libraries.** `(hume fs)`, `(hume process)`, `(hume platform)`
    and `(hume text)` as libraries of natives of the new host: the filesystem,
    processes, the platform, and the text procedures SRFI 152 lacks, with the API
    **The scripting API** sets.
25. [ ] **`(hume editor)`.** The editor API as a library of natives of the new host,
    each native declaring its keyword arguments, and the private library of
    natives under the procedures written in Scheme.
26. [ ] **The switch.** The editor runs the new host, and the Steel host goes, with
    every dependency on Steel but the bench's. `bootstrap.scm`, `runtime/`, the
    core plugins with their READMEs and the Scheme of the Rust tests are ported to
    `hume-scheme`, and the Scheme they run has three layers: R7RS-small, the SRFIs
    `hume-scheme` provides, and HUME's own libraries. No Steel name survives
    unless R7RS or one of those SRFIs gives it the same meaning, so Steel's modules
    become libraries, its structs records, its hash maps and sets SRFI 146
    hashmaps and SRFI 113 sets, and its other procedures the standard ones or a
    procedure of HUME's libraries. `core:steel-server` is removed, since its
    language server reads Steel. The lints that guard Steel values guard
    `hume-scheme`'s.
27. [ ] **Manual and docs.** The user manual, `CHANGELOG.md`, `CLAUDE.md` and the
    pages under `docs/` describe scripting on `hume-scheme`, and the changelog
    says what a configuration must change.
28. [ ] **What Steel's bugs and gaps left.** Code that exists only for a bug or a
    gap of Steel is removed, in Scheme and in Rust: a box emptied before its hash
    map is updated, a helper SRFI 1 or SRFI 152 provides, `equal?` on a symbol the
    editor hands a script, a set intersected before its difference is taken.
29. [ ] **What Steel's speed left.** Code that exists only because Steel was slow
    is measured on `hume-scheme` and removed where the plain form is fast enough:
    text scanned as a list of characters, a native that stands in for a few lines
    of Scheme, a cap on what a script reads or renders.
