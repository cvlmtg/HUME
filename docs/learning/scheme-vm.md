# The Scheme VM: Explicit Stacks and Call Protocols

## From text to a running program

HUME's Scheme interpreter turns source text into a result in four stages:

```
text --reader--> data --expander--> core forms --compiler--> bytecode --VM--> value
```

1. The reader turns text into data and records where each datum came from in a
   side table, so an error can point at source.
2. The expander applies macros and rewrites derived forms such as `let` and
   `cond` down to a handful of core forms: `quote`, `if`, `define`,
   `define-values`, `set!`, `lambda`, `case-lambda`, `begin` and application.
   The same walk resolves each variable and finds, for every lambda, which
   variables it captures and which are assigned with `set!`. [Hygiene](hygiene.md)
   explains how it decides what a name means.
3. The compiler emits bytecode, one code object per lambda, and turns every call
   in tail position into a tail call.
4. The VM runs the bytecode.

## No recursion on the Rust stack

Each stage has to cope with input nested as deeply as the program writer
likes: a list of a million nested lists, or a function that recurses a million
times. If a stage called itself on the Rust stack for each level, a deep enough
program would overflow the stack and abort the whole editor.

So every stage keeps its pending work in a `Vec`, an explicit stack on the heap
that grows as far as memory allows:

- the reader keeps a frame for each open list and vector;
- the expander keeps a stack of tasks still to do and a stack of nodes built so
  far, and builds a list's own node after its children;
- the compiler walks the tree with a task stack and patches jump targets once it
  knows where they land;
- the collector's marker keeps a worklist, as [the heap page](scheme-heap.md)
  describes;
- the printer keeps a stack of open containers;
- `equal?` keeps the pairs of values still to compare;
- the VM keeps a value stack and a frame stack.

Deep data, deep expressions and deep Scheme recursion therefore cost heap
memory, never Rust stack. Scheme's own recursion limit, described below, is the
only thing that stops runaway recursion.

The `equal?` stack has one more job: it must terminate on circular structures.
That part is told with the other cycle-safe walks in
[Scheme Data](scheme-data.md).

## Frames and registers

The VM runs on two stacks. The value stack holds every local variable and every
intermediate result. The frame stack holds one frame for each active call.

A frame owns a window of the value stack, its registers, and every instruction
names the registers it reads and writes. The first registers are the call's
arguments. After them come the variables the frame's `let`s bind, each in the
register its initial value was computed into, then the intermediate values of
expressions. The compiler decides every register when it compiles the code, so
a local variable is a number, with no name lookup at run time, and `(+ n 1)` is
one instruction that reads `n` where it lives and writes the sum to its
destination.

To call, the compiler puts the procedure in a free register and the arguments
in the registers after it. The callee's frame starts right there, so its
arguments are already its first registers and nothing is copied. When the call
returns, its result goes into the register where the procedure was.

```
value stack
  ... | n | proc | arg0 | arg1 | temp |
        ^   ^      ^
        |   |      callee's frame: its registers start at arg0
        |   the caller's register the result lands in
        caller's frame
```

A variable that is captured and assigned lives in a cell of the frame instead,
beside the value stack, since it needs a box and a register holds only a plain
value. So does a body's definition that code may read before the definition has
run, which every read checks. Most definitions cannot be read early: only the
earlier definitions' values are computed before them, so a definition that none
of those mentions, or that follows only definitions of procedures and constants,
is a plain register. A procedure defined before a variable it uses gets that
variable's value once the variable's definition has run.

A procedure that returns one value is the common case, and the VM does not look
at where the value goes. A procedure that returns another count, through
`values`, is checked against its continuation: a continuation that discards the
value accepts any count, one that receives values takes them as its formals,
and anything else raises `wrong number of values`.

## Flat closures and boxes

When a lambda is evaluated, the VM builds a closure. The closure holds a copy of
the value of each variable it captures from the surrounding code. Such a flat
closure reads a captured variable in one step, without walking a chain of
enclosing scopes.

Copying is wrong for a variable that is assigned, because the closure and the
code around it would each change their own copy. The expander finds those
variables, the ones that are both captured and assigned with `set!`, and the
compiler puts each in a box, a small heap object. The variable's cell holds the
box, the closure copies the box, and both sides read and write through it.

```
(define (counter)
  (let ((n 0))                       ; n is captured and assigned: boxed
    (lambda () (set! n (+ n 1)) n))) ; the closure and counter share the box
```

A captured variable that is never assigned needs no box: its value never
changes, so a copy is as good as the original.

## Proper tail calls

The report requires that a call in tail position take no space, so that a loop
written as recursion runs forever without growing. The compiler marks each call
in tail position. A tail call replaces the running frame with the callee's
frame, of whatever kind, so a loop of tail calls runs in one frame.

The VM builds the callee's frame and checks its arguments before it drops the
caller's registers. If the check fails, for instance on a wrong argument count,
the error is raised from a frame that still has all its registers. A procedure
that tail-calls itself keeps its frame: the new arguments take the place of the
old ones and its code starts again.

Most loops need no call at all. The procedure a named `let` or a `do` makes is
called once to start, then only from tail positions of its own body. The
compiler sees that and gives it no closure: the first call puts the arguments in
the registers of the frame it runs in, and every call in the body puts the new
arguments there and jumps back to the start of the body. Each iteration's
variables are still new, as the report requires: one a closure captures and
code assigns gets a fresh box every time round.

Any call that is not a tail call starts a new frame, and starting one raises
`recursion limit exceeded` while the active frames have reached a configurable
limit, 100,000 by default.

## Overflow headroom

A raise, an escape or an error that starts just under the limit would have no
room to run its own handler. The handler is a call, and a call needs a frame,
so it would fail against the same limit.

So the VM grants a raise, an escape or a failing frame that starts in the last
two frames under the limit 1,000 more frames while it is active. The handler or
the after thunk of a `dynamic-wind` it calls has frames to run in. A raise that
overflows even that headroom ends the run without calling a handler.

## Call protocols instead of re-entry

Many standard procedures call a procedure they were given: `apply`, `map`,
`for-each`, `vector-map`, `call/cc`, `dynamic-wind`, `with-exception-handler`,
`call-with-values`, `force` and the procedures that make or bind parameters. The
direct way to write them is a Rust function that calls back into the VM. That
nests one VM run inside another on the Rust stack, which brings back the stack
overflow the explicit stacks avoid. It also stops the collector from running
until the native returns, because the native holds values in Rust locals that no
root can see.

The VM instead implements each of these as a call protocol. A procedure such as
`map` starts a frame of its own on the VM's stacks. The frame runs in rounds. Each
round takes the value the last call returned and makes at most one new call, an
ordinary call that pushes a frame above it, or it ends the frame. No call ever
nests inside another on the Rust stack, and a collection can run between any two
rounds. A raise is the same: a raise frame above the one that erred calls the
current handler.

`eval`, `environment` and `load` follow the rule too, and so do imports and the
loading of a library. They need to compile a form only after the form before it
has run, because that form may define the macro or import the name the next one
needs. Each runs as an evaluation frame in rounds: read a datum, compile it, call
the compiled code as a thunk on the same stacks, and when it returns go on with
the next. These frames keep tail position, so an `eval` in a tail context takes
no frame. They count against the recursion limit like any frame, and the state
they hold, such as the environment, stays rooted for the collector.

## Names the compiler can inline

The standard names of `car`, `+`, `eq?` and the like are bound at locations that
no Scheme code assigns, in a program, in a library and at the REPL alike. A
REPL that defines `car` binds a new location, which the definition's own body
and code compiled after it call, while code compiled before keeps the standard
one. When the compiler sees a call to one of the standard locations it emits a
dedicated instruction instead of an ordinary call. The instruction runs the
operation on its operands directly, with a fast path for fixnum arithmetic, and
evaluates no operator.

Only calls with the common operand count get an instruction of their own: two
operands for `+`, `-`, `*`, `=`, `<`, `>`, `<=`, `>=`, `cons`, `eq?` and `eqv?`, and
one for `car`, `cdr`, `null?`, `pair?`, `not`, `zero?`, `positive?` and `negative?`. A call of any other standard builtin that
is a plain function, such as `vector-ref` or `cadr`, or of one of these with
another operand count, such as `(+ a b c)`, is a direct call: the compiled code
holds the function itself, so the call evaluates no operator, checks no arity
while it runs and takes no frame. A builtin the VM carries out itself, such as
`apply` or `call/cc`, is an ordinary call. So is a call through any other
location that holds a builtin, such as `add` after `(define add +)`, and a call
through a name shadowed by a local binding.
