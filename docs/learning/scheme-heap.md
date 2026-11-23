# The Scheme Heap: Arenas, Handles, and Safe Points

## Objects the interpreter owns

A Scheme program makes pairs, vectors, strings, closures and more, and most of
them die young. HUME's Scheme interpreter keeps all of them in one heap that it
manages itself. Rust's ownership does not fit here, because Scheme data forms
graphs: two pairs can point at each other, and a list can be its own tail. A
tracing collector handles that shape, where reference counting would leak every
cycle.

## One arena per kind

The heap holds one arena per object kind: one for pairs, one for vectors, one
for strings, and so on. An arena is a vector of slots, and a slot holds one
object. Because a handle's type says which arena its object is in, reading an
object never has to ask what kind it is.

```
pairs arena     [ slot 0 ][ slot 1 ][ slot 2 ] ...
vectors arena   [ slot 0 ][ slot 1 ] ...
```

A value that is not an object, such as a fixnum, a boolean or a character,
stays an immediate inside the value itself and never touches the heap.

## Handles with a generation

A Scheme value points at an object through a handle, which is three numbers:

```rust
struct Handle {
    index: u32,       // which slot of the arena
    generation: u32,  // which object has lived in that slot
    heap: HeapId,     // which heap allocated it
}
```

When the collector frees an object, its slot goes on a free list and the next
allocation reuses it. Each slot counts how many objects it has held, and the
count advances on every reuse. A handle remembers the count it was created
with, and every access compares the two.

```
alloc A in slot 3          slot 3: generation 1   handle(3, gen 1)
collector frees A          slot 3: free, gen 1
alloc B in slot 3          slot 3: generation 2   handle(3, gen 2)
use handle(3, gen 1)       1 != 2  -> panic
```

A stale handle is a bug in the Rust code that kept it. Instead of reading
whichever object moved in, the access panics, in release builds too. The heap
number in the handle catches the other mistake, a handle from one heap used on
another. A handle has no order, and its debug form prints `..` instead of its
number, so nothing can depend on the number.

Each slot keeps its generation beside its object: a free slot remembers the
count of the object it last held, and an occupied slot stores the count with
the object. That layout was measured against a vector of slots with a separate
vector of generations beside it, in a release build with alternating rounds.
The slot layout was faster on every benchmark: building and walking a list took
8% less time, a countdown loop 7% less, a recursive Fibonacci 2% less, and
programs with boxed captures 4% to 12% less. It costs 4 more bytes per slot. A
third layout, an `Option<T>` in each slot beside a separate vector of
generations, ran 2% to 13% slower than the separate-vector layout.

## Mark and sweep without moving

The collector is a non-moving mark-sweep. It starts from the roots and marks
every object it can reach, then sweeps each arena and frees the unmarked
slots. A live object keeps its handle through every collection, so no value has
to be rewritten afterwards.

Marking keeps its pending objects on a worklist, a `Vec`, instead of recursing.
That is what lets a program build a list a million pairs long: marking it takes
constant Rust stack, where a recursive marker would overflow. Two details keep
the worklist small. Immediate values never enter it, and a pair's car is traced
before its cdr. Walking a list's spine then pops one pair and pushes at most
the next one, so the worklist stays the same size however long the list is.

## Roots

The collector needs a starting set of objects that the running program can
still reach:

- the VM's value stack and its frames, which hold every local variable and
  every intermediate result;
- the values an embedder or the interpreter itself has registered as roots,
  including the interpreter's environments;
- global variables, which live in locations of their own. A location stays
  alive while a reachable environment names it or the compiled code of a
  reachable procedure does. Once neither does, the collector frees it and its
  slot is reused.

Everything else is garbage, even when it points at live objects.

## When to collect

The heap counts the bytes of its live objects, each object's slot plus the
payload it owns. A collection records the bytes it kept and sets the next
threshold at that figure plus the larger of the same figure and a 4 MiB floor.
The next collection runs once the count reaches the threshold.

So a collection runs after the program has allocated as many bytes as the last
collection kept, or 4 MiB if that is more. A bigger live heap collects less
often and each pause covers more, and the heap peaks near twice its live size.
The floor stops a small heap from collecting after every burst of allocation, as
happens while the interpreter starts up.

An arena never shrinks, and a sweep visits every slot, free or not. After a
program builds a large structure and drops it, the arenas keep its slots, and a
threshold set from the live bytes alone would sweep all of them after every few
megabytes of allocation. So the gap between two collections is also at least an
eighth of the bytes of the slots the last one swept. Sweeping then costs a
bounded amount per byte the program allocates.

## Safe points

Allocation never collects. The only operation that frees anything is the
collection itself, and the VM runs it at two moments: before an instruction, and
when a run ends with its value alone on the stack.

That restriction is what makes the collector simple to trust. At those moments,
no instruction is half done and no value lives only in a Rust local variable.
Every value the program can still reach is on the stack, in a frame, or in a
root. One argument therefore covers every allocating step, and a native
procedure may hold values in locals while it allocates, because nothing can
free them until it returns. A native procedure that calls back into Scheme is
not written as a native at all; it is a protocol of the VM, as
[The Scheme VM](scheme-vm.md) explains.

The timing was measured against collecting after each allocating step. On a
countdown loop of 20 million iterations, collecting at safe points ran about 4%
faster. A recursive Fibonacci and allocation-heavy loops showed no difference
beyond the spread between runs. The simpler argument costs nothing.
