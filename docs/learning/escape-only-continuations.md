# Escape-Only Continuations: Leaving Early Without Coming Back

## What a continuation is

`call/cc` hands a procedure the rest of the computation as a value, the
continuation. Calling it abandons whatever is running and carries on from where
`call/cc` returned, with the arguments as the result.

```scheme
(call/cc (lambda (return)
  (for-each (lambda (x) (if (negative? x) (return x))) numbers)
  #f))
```

Here `return` leaves the loop at the first negative number. This is the
common use, an early exit, and every other use of an escape looks like it.

A full continuation can do more. The Scheme report lets a program keep one past
the end of the `call/cc` that made it and call it later, which jumps back into a
computation that has already finished. That re-entry is the mechanism behind
generators, coroutines and backtracking search. It needs the interpreter to
keep a copy of the stacks, or to run on stacks that are not discarded when a
call returns.

## The choice: escape only

HUME's interpreter supports the first use and not the second. A continuation is
live while the frame of the `call/cc` that made it is still on the stack, and not
in an extent being left. Calling it then cuts both stacks back to that frame and
delivers the arguments there. Calling it after that frame is gone raises
`inactive continuation`.

That keeps the VM's stacks a plain stack. Nothing is ever copied or kept alive
past its return, and a frame never needs to know whether someone might jump back
into it.

```
call/cc frame  <- a live continuation names this frame
  ...
  deeper frames
  call k       -> frames above the call/cc frame are cut, the value is delivered

call/cc returned: its frame is gone, calling k raises an error
```

A continuation names its frame by the frame's position and by a number that no
later frame at that position has. A different frame that happens to reuse the
position therefore cannot be mistaken for the one the continuation was made in.

## Why not full continuations

Re-entrant continuations are the one feature the report requires that HUME's
interpreter leaves out. Three reasons decide it.

- **The editor's scripts do not re-enter.** They leave loops early, catch errors
  with `guard` and clean up with `dynamic-wind`, and escapes cover all three. No
  script suspends a computation to resume it later.
- **Re-entry costs every call, not only the ones that use it.** To jump back into
  a finished computation, the interpreter must copy the stacks each time a
  continuation is captured, or keep frames on the heap so that a return discards
  nothing. Either way the ordinary call and return, which every program makes
  constantly, gets slower to pay for a feature few programs use.
- **Rust code cannot be resumed.** A native function that calls into Scheme is
  gone once it returns, and nothing can put its frame back. An escape across such
  a frame only has to unwind it, which Rust can do. Re-entry would have to resume
  it, which Rust cannot.

What re-entry would buy is still within reach in other ways. A generator is a
closure that keeps its position in a variable, and a backtracking search is a
recursion that returns its alternatives instead of jumping back to them.

## Leaving winds

`dynamic-wind` runs a before thunk, a body and an after thunk, and promises the
after thunk runs however the body is left. An escape that crosses a `dynamic-wind`
calls its after thunk first, innermost first, and only then cuts the stacks back.
A raise that nothing handles ends the run the same way, so cleanup code runs
before the interpreter reports the error.

## The dynamic environment

Three things follow the flow of control instead of the text of the program: the
list of active `dynamic-wind`s, the stack of exception handlers and the bindings
made by `parameterize`. Together they are the dynamic environment.

Each is a persistent linked list that the control frames thread together. A frame
that extends one remembers the link it extended, so entering a handler, a wind
or a parameterize allocates nothing, and saving or restoring the whole dynamic
environment copies three links. An escape restores the links of the frame it
returns to, and the lists are right again with no separate unwinding.

## `guard` without re-entry

`guard` catches a raised object and chooses a clause by its tests. The report
defines it with continuations, in a way that does re-enter: it escapes to the
guard, evaluates the clauses, and if none matches it jumps back into the raise
to call `raise-continuable`. An implementation with escape-only continuations
cannot do the jump back.

HUME reaches the same behavior by running the clauses before the stacks are cut
back. When `raise` calls a guard's handler, the frames up to the raise point are
still on the stack:

1. The after thunks between the raise point and the guard run, and the clauses
   are evaluated in the guard's dynamic environment.
2. If a clause matches, the stacks are cut back to the guard's frame and the
   clause's value is returned from there.
3. If none matches, the before thunks run again, and `raise-continuable` is
   called in the dynamic environment of the raise. The handler that was current
   when the guard was entered is the current one, so the next guard out gets its
   turn.

Nothing that was popped is ever re-entered. The frames of the raise were never
popped while the clauses ran, so the "jump back" is only a return to a frame
that is still there. Continuations captured between the guard and the raise are
dead while the clauses run.
