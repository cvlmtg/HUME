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
   variables it captures and which are assigned with `set!`.
   [Hygiene](hygiene.md) explains how it decides what a name means.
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
  far, and builds a list's node after its children;
- the compiler walks the tree with a task stack and patches jump targets once it
  knows where they land;
- the collector's marker keeps a worklist, as [the heap page](scheme-heap.md)
  describes;
- the printer keeps a stack of open containers;
- `equal?` keeps the pairs of values still to compare, and must also terminate
  on circular structures, which [Scheme Data](scheme-data.md) covers with the
  other cycle-safe walks;
- the VM keeps a value stack and a frame stack.

Deep data, deep expressions and deep Scheme recursion therefore cost heap
memory, never Rust stack. Scheme's own recursion limit, described below, is the
only thing that stops runaway recursion.

## Frames and registers

The value stack holds every local variable and every intermediate result. The
frame stack holds one frame for each active call.

A frame owns a window of the value stack, its registers, and every instruction
names the registers it reads and writes. The compiler decides every register
when it compiles the code:

- the first registers are the call's arguments;
- after them come the variables the frame's `let`s bind, each in the register
  its initial value was computed into;
- then the intermediate values of expressions.

So a local variable is a number, with no name lookup at run time, and `(+ n 1)`
is one instruction that reads `n` where it lives and writes the sum to its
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

Two kinds of variable live in a cell of the frame instead, beside the value
stack:

- a variable that a closure captures and code assigns. It needs a box, as the
  next section explains, and a register holds only a plain value;
- a body's definition that code may read before the definition has run. Every
  read of such a variable checks that it has a value.

Most definitions cannot be read early, and are plain registers. Only the values
of the earlier definitions are computed before a definition. So a definition
that none of the earlier ones mentions, or that follows only definitions of
procedures and constants, has its value before anything reads it. A procedure
defined before a variable it uses gets that variable's value once the
variable's definition has run.

A procedure that returns one value is the common case, and the VM does not look
at where the value goes. A procedure that returns another count, through
`values`, is checked against its continuation:

- a continuation that discards the value accepts any count;
- a continuation that receives values takes them as its formals;
- anything else raises `wrong number of values`.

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
called once to start, then only from tail positions of its body. The compiler
sees that and gives it no closure. The first call puts the arguments in the
registers of the frame it runs in, and every call in the body puts the new
arguments there and jumps back to the start of the body. Each iteration's
variables are still new, as the report requires: a variable that a closure
captures and code assigns gets a fresh box every time round.

Any call that is not a tail call starts a new frame, and starting one raises
`recursion limit exceeded` when the active frames have reached a configurable
limit, 100,000 by default.

## Overflow headroom

A raise, an escape or an error that starts just under the limit would have no
room to run its handler. The handler is a call, and a call needs a frame, so it
would fail against the same limit.

So when a raise, an escape or a failing frame starts in the last two frames
under the limit, the VM grants it 1,000 more frames while it is active. The
handler or the after thunk of a `dynamic-wind` it calls then has frames to run
in. A raise that overflows even that headroom ends the run without calling a
handler.

## Call protocols instead of re-entry

Many standard procedures call a procedure they were given: `apply`, `map`,
`for-each`, `vector-map`, `call/cc`, `dynamic-wind`, `with-exception-handler`,
`call-with-values`, `force` and the procedures that make or bind parameters.

The direct way to write them is a Rust function that calls back into the VM.
That has two costs:

- it nests one VM run inside another on the Rust stack, which brings back the
  stack overflow the explicit stacks avoid;
- it stops the collector from running until the native returns, because the
  native holds values in Rust locals that no root can see.

The VM instead implements each of these as a call protocol. A procedure such as
`map` starts a frame of its own on the VM's stacks. The frame runs in rounds.
Each round takes the value the last call returned and makes at most one new
call, an ordinary call that pushes a frame above it, or it ends the frame. No
call ever nests inside another on the Rust stack, and a collection can run
between any two rounds. A raise works the same way: a raise frame above the
frame that erred calls the current handler.

`eval`, `environment` and `load` follow the rule too, and so do imports and the
loading of a library. They need to compile a form only after the form before it
has run, because that form may define the macro or import the name the next one
needs. Each runs as an evaluation frame in rounds: read a datum, compile it,
call the compiled code as a thunk on the same stacks, and when it returns go on
with the next.

These frames keep tail position, so an `eval` in a tail context takes no frame.
They count against the recursion limit like any frame, and the state they hold,
such as the environment, stays rooted for the collector.

## Names the compiler can inline

The standard names of `car`, `+`, `eq?` and the like are bound at locations that
no Scheme code assigns, in a program, in a library and at the REPL alike. A
REPL definition of `car` binds a new location, which the definition's body and
the code compiled after it call. A procedure compiled before it would keep the
standard `car`, so the definition is refused once such a procedure exists.

A name from an SRFI or from the editor's libraries is not compiled this way: a
call to it reads a location each time. The REPL gives such a name its own
location the first time a procedure reads it, and a later definition binds that
location, so it reaches the procedures compiled before it.

So the compiler knows what a call to one of the standard locations will run,
and compiles it one of three ways:

- **A dedicated instruction**, for the common operand count of the busiest
  procedures. The instruction runs the operation on its operands directly,
  with a fast path for fixnum arithmetic, and evaluates no operator. The
  counts are:
  - two operands for `+`, `-`, `*`, numeric and character comparisons, `cons`,
    `eq?`, `eqv?`, `vector-ref` and `string-ref`;
  - one for `car`, `cdr`, `null?`, `pair?`, `not`, the sign tests, the vector
    and string lengths and the character class tests;
  - three for `vector-set!`.
- **A direct call**, for any other standard builtin that is a plain function,
  such as `cadr`, and for one of the names above with another operand count,
  such as `(+ a b c)`. The compiled code holds the function itself, so the
  call evaluates no operator, checks no arity while it runs and takes no
  frame.
- **An ordinary call**, for a builtin the VM carries out itself, such as
  `apply` or `call/cc`.

A call through any other location that holds a builtin, such as `add` after
`(define add +)`, is an ordinary call as well, and so is a call through a name
shadowed by a local binding.

## Why changing one instruction moves another

The VM runs bytecode in one loop. Each turn reads the next instruction, jumps
to the code that carries it out, and comes back for the next. The jump goes
through a table that holds the address of each arm's code. In outline:

```rust
loop {
    let instruction = code[pc];
    pc += 1;
    match instruction {
        Add { .. } => { /* add two of the frame's registers */ }
        Call { .. } => { /* start a frame */ }
        MakeClosure { .. } => { /* allocate a closure */ }
        // ... one arm for each of the other instructions
    }
}
```

The arms look independent. A program that never makes a closure never runs the
closure arm. Yet how that arm is written decides how fast a recursive Fibonacci
runs, and Fibonacci makes no closure: one way of writing the arm gives 2% fewer
machine instructions and 7% to 13% more processor cycles than another,
depending on the measurement.

Two things tie the arms together. They share the processor's registers, and
they share one stretch of memory. From here on a register is one of the
processor's, not one of a frame's.

### One loop, one set of registers

The loop has few registers to keep its own values in:

- A 64-bit Arm processor has thirty-one general registers ([AAPCS64]).
- A function that is called may overwrite most of them. By the platform's
  calling rules it gives back only ten as it found them, besides the frame
  pointer ([AAPCS64]).
- The VM's loop calls other functions from many arms: to allocate, to compare,
  to raise an error.

A value the loop keeps from one turn to the next, such as the program counter
or the base of the running frame, has to survive those calls. So the compiler
keeps it in one of those ten registers, or in memory. Memory costs a load at
each use: on the fast cores of Apple's M1, a loaded value reaches the
instruction waiting for it three or four cycles after the load starts
([Johnson]).

The part of the compiler that decides which values get the registers is its
register allocator. Rust compiles through LLVM, a compiler back end that many
languages share ([rustc guide]), and the author of LLVM's allocator described
it when it became the default ([Olesen]):

- Each value has a weight: "Spill weights are computed as use densities".
- When registers run short the weights decide, and a value can lose a register
  it was already given: "already assigned live ranges with lower spill weight
  can be evicted".
- A value that loses is first split into pieces that are tried again, and "is
  only spilled when the splitter decides that splitting it won't help". A
  spilled value lives in memory.

The allocator weighs the loop as a whole. Mike Pall wrote the interpreter of
LuaJIT, an implementation of the Lua language, in assembly ([Haberman]). He
gives this as what a compiler faces in a loop like the one above ([Pall]):

- it "sees this as a single giant control-flow graph", in which "Anything in
  this loop could potentially influence anything else";
- "The standard register allocation heuristics fail at this scale, so the
  compiler has trouble keeping important variables in registers."

So each arm takes part in a contest for registers with every other arm. An arm
that uses a value adds to its weight. An arm that stops using it takes that
weight away. An arm that brings a new value into the loop adds a contender.

### The closure arm as an example

The closure arm can be written two ways. It can build its closure in place,
with code that reads the unit, the compiled code the frame is running, in two
places. Or it can call a separate function to build the closure, and read the
unit once.

The loop's machine code differs between the two, in places the closure arm
never runs:

| | closure built in place | closure built by a function |
|---|---|---|
| address of the jump table | computed on every turn, two machine instructions | kept in a register |
| the unit | kept in a register | kept in memory, loaded at each call and each return |

With the closure built in place, one path, the call, sets the unit aside in
memory for a few instructions and loads it back well before it is needed. That
looks like the splitting quoted above: the value keeps its register where it
matters.

The compiler does not report why it chooses differently for the other shape.
The reading that fits is the contest: read once instead of twice, the unit has
less weight, and its register goes to another value.

The two differences pull opposite ways. With the closure built by a function:

- Every turn of the loop is two machine instructions shorter. A loop that
  counts to five million without a call runs 5% fewer instructions, with its
  cycles within 3%.
- Fibonacci does little but call and return. It runs 2% fewer instructions and
  takes 7% to 13% more cycles.

The second is the direction the load predicts. After a call or a return the
unit leads to the code, and the code to the next instruction, so the next
instruction cannot be found until the load has finished. The measurements are
of whole runs, not of that load on its own.

A third shape shows the same mechanism more plainly. It needs one fact about
Rust. A small function written inside another one, which Rust calls
a closure as Scheme does, can use a variable of the code around it in two
ways: it takes the value for itself, or it borrows the variable
([Rust Book: closures]). To borrow a variable is to hold its address
([Rust Book: references]).

In that shape the arm hands its helper a closure, the `|register| ...` part
below, that borrows the frame's base:

```rust
let base = frame.base; // read by every instruction that names a frame register

MakeClosure { .. } => build_closure(|register| stack[base + register]),
```

A value has an address only in memory. The loop then reads the base through
its address, two loads, on every instruction that names a frame register, and
Fibonacci runs 9% more instructions. The arm passes plain copies to its
function for that reason.

### The same instructions in another place

The count of instructions does not settle the cycles either. Two builds of
HUME's loop can run the counting loop with the same operations in the same
order and differ by 9% to 10% in cycles, measurement after measurement.
Nothing in the instructions explains such a difference.

Published measurements give a candidate: where the code lies in memory.
Processors speed programs up with caches and branch predictors, and those "are
sensitive to the addresses of the objects they manage". So "Small changes to
code, such as adding or removing a stack variable, or changing the order of
heap allocations, can have a ripple effect that alters the placement of every
other function, stack frame, and heap object" ([Curtsinger and Berger]).

Three results show the size this can reach:

- Mytkowicz and others changed the size of an environment variable their
  program never read. Its run time changed "frequently by about 33% and once
  by almost 300%". They also varied the order in which a program's files are
  linked, and report that "changing the experimental setup often leads to
  contradictory conclusions about the speedup of O3", a compiler's higher
  optimization level ([Mytkowicz]).
- Curtsinger and Berger found "that simply changing the link order of object
  files can cause performance to decrease by as much as 57%". With the layout
  made random again and again while a program runs, the gain of that
  optimization level over the one below it was "indistinguishable from random
  noise" ([Curtsinger and Berger]).
- Bakhvalov removed a function that stood before a loop he was timing. The
  loop's "generated assembly" was "identical", and it ran about 10% slower. He
  could not give the whole cause either: "This is probably some other
  architectural subtle detail that I don't know about" ([Bakhvalov]).

The first and the third of these ran on Intel processors. They show that
placement alone can move a measurement by this much. They do not show that
placement is what slows a given build of HUME's loop. Mytkowicz and others
expect such causes to stay out of reach, "because hardware manufacturers do not
reveal full details of their hardware".

### Ways out, and what HUME does

Other interpreters leave the contest in one of two ways.

**Assembly.** The author writes the loop's machine code by hand and can "Keep
a fixed register assignment for all instructions" ([Pall]). LuaJIT does.

**A function per instruction.** Each instruction's code is a separate function
whose last act is to call the function of the next instruction. A call that is
a function's last act is a tail call, the kind the section on proper tail calls
describes for Scheme: it needs no space, so a chain of them runs like a loop.
The values the loop kept are then the functions' arguments, and the calling
rules fix which registers hold them.

This works only if the compiler is certain to give such a call no space, which
C does not promise on its own. Haberman built a parser this way in C with
`musttail`, an annotation that makes the Clang compiler guarantee it. He
writes that the machine code of a fast path "is effectively frozen, unaffected
by any changes we make to other parts of the parser" ([Haberman]).

CPython 3.14 added an interpreter built the second way, and its story shows
how much a compiler's choice in such a loop is worth:

- The first reports gave a gain of 10% to 15%.
- Elhage found that these gains were "primarily due to inadvertently working
  around a regression in LLVM 19". A new version of the compiler had changed
  one optimization. With it the existing interpreter ran its benchmarks 9%
  slower on an Intel processor and 12% slower on an Apple M1, with no change
  to Python's source ([Elhage]).
- He draws the general point: "Our compilers typically only promise to emit
  code with 'the same behavior' as the code we write; performance is something
  of a best-effort feature on top of that guarantee."

HUME's VM takes neither way. It is written in Rust with no assembly. Rust's
guaranteed tail call, written `become`, is an unstable feature, one that code
has to switch on with a flag ([Unstable Book]), and the VM uses no such
feature. It works with the effect instead:

- The bench counts both the machine instructions and the cycles of each
  workload. Instructions repeat from run to run. Cycles follow time, and move
  for every reason on this page. A change is judged on its instructions first,
  and on its cycles across many workloads, never on one workload's cycles.
- When a workload moves the wrong way, the machine code it ran is read before
  a cause is named.
- An arm with much to do calls a separate function and passes it copies, so
  the loop keeps few values and lends none.

[AAPCS64]: https://github.com/ARM-software/abi-aa/blob/main/aapcs64/aapcs64.rst
[Johnson]: https://dougallj.github.io/applecpu/firestorm.html
[rustc guide]: https://rustc-dev-guide.rust-lang.org/backend/codegen.html
[Olesen]: https://blog.llvm.org/2011/09/greedy-register-allocation-in-llvm-30.html
[Pall]: http://lua-users.org/lists/lua-l/2011-02/msg00742.html
[Rust Book: closures]: https://doc.rust-lang.org/book/ch13-01-closures.html
[Rust Book: references]: https://doc.rust-lang.org/book/ch04-02-references-and-borrowing.html
[Curtsinger and Berger]: https://people.cs.umass.edu/~emery/pubs/stabilizer-asplos13.pdf
[Mytkowicz]: https://doi.org/10.1145/1508244.1508275
[Bakhvalov]: https://easyperf.net/blog/2018/01/18/Code_alignment_issues
[Haberman]: https://blog.reverberate.org/2021/04/21/musttail-efficient-interpreters.html
[Elhage]: https://blog.nelhage.com/post/cpython-tail-call/
[Unstable Book]: https://doc.rust-lang.org/unstable-book/language-features/explicit-tail-calls.html
