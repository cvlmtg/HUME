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
    owner: HeapId,    // which heap allocated it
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

A slot the collector has given back, as the section on giving memory back
tells, takes the generations with it. So each arena remembers the highest
generation a released slot held, and a slot that grows back at the end starts
above it. No handle to an object a released slot held can match the slot's next
object.

Each slot keeps its generation beside its object: a free slot remembers the
count of the object it last held, and an occupied slot stores the count with
the object. It costs 4 more bytes per slot. That layout was measured against a
vector of slots with a separate vector of generations beside it, in a release
build with alternating rounds, and was faster on every benchmark:

- building and walking a list took 8% less time;
- a countdown loop took 7% less;
- a recursive Fibonacci took 2% less;
- programs with boxed captures took 4% to 12% less.

A third layout, an `Option<T>` in each slot beside a separate vector of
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

The heap counts the bytes of its live objects: each object's slot plus the
payload it owns, such as a string's characters. A collection runs each time the
program has allocated 4 MiB since the last one.

Most collections are young. An object that survived a collection is old, and a
young collection takes every old object as alive and sweeps only the slots
filled since the last collection. A young object that only an old one reaches
must survive too, so a young collection starts from more than the roots:

- every global variable's value;
- whatever the program stored into an old object since the last collection,
  which each such store records.

Most objects die soon after they are made, so a young collection finds most of
its slots free, and its pause follows the 4 MiB allocated, not the size of the
live heap.

An old object the program drops stays until a full collection, which marks
every live object and sweeps every slot. A full collection runs once the young
collections since the last full one have kept as many bytes as that one kept, or
4 MiB if that is more. So the heap peaks near twice its live size, and a full
pause grows with the live heap. The next section adds one more condition.

A fixed allocation budget suits an editor, whose scripts make small objects that
die at once and where a pause the user sees matters more than total time. In a
measured session of short scripts over 33 MiB of live data, young collections
took under a millisecond, where a budget that grew with the live heap made each
one take about 4 ms.

The budget costs time on a program that keeps a large structure alive for a
while: the structure outlives several young collections, becomes old, and is
freed only by a full one. Mapping and reversing a 300,000-element list runs
about a quarter more instructions this way.

A program that embeds the interpreter can also ask for a collection when it has
nothing else to do, as an editor between keystrokes. That runs a full collection
once the young collections have kept 4 MiB since the last full one, and a young
one when anything was allocated. The collections a later evaluation would have
run then come during the pause, as Emacs's gcmh package does for Emacs Lisp.

## Giving memory back

A program that builds a list of ten million pairs and drops it leaves ten
million free slots behind. The collector moves nothing, so it cannot close the
holes between live objects. It can only shorten an arena from its end. Two
rules make the end free:

- After a full collection, allocation takes the lowest free slot. Objects that
  outlive a spike fill the slots at the start of the arena, and the spike's
  slots end up at its end. Between full collections, allocation first takes
  back the slots the last young collection freed.
- After each full sweep, the free slots after an arena's last live one are
  released, so the next sweep does not visit them.

The storage behind released slots goes back to the system allocator only after
several full collections have not needed it. Each arena keeps a high-water
mark: the most slots any full collection found, shrinking by an eighth at each
one that finds fewer. Storage beyond twice the larger of that mark and what the
allocation before the next full collection could add is given back.

Giving it back at the first collection that needs less was measured first. A
program whose live data rises and falls between collections then shrinks an
arena and grows it straight back, and the copies cost more resident memory than
the storage saved. A loop that builds and drops a million-element list ended
24 MB to 61 MB above the arena that never shrank. With the decayed mark, that
loop ends 11 MB below it.

An object allocated after a spike is dropped but before the next collection
still lands above the dead spike, and keeps its slots until it dies. The
memory comes back once the program's later allocations have filled the low
slots and that object has gone. After a 10-million-pair spike, the loop above
ran at 595 MB without these rules and settled at 192 MB with them, four rounds
of the loop later.

Timing was measured with alternating rounds in a release build. Building and
walking lists, a countdown loop, a recursive Fibonacci and a boxed counter all
stayed within the run-to-run spread, between 2% faster and 1% slower.

Such an object also makes full collections dearer while it lasts. A full sweep
visits every slot, free or not, so a full collection would sweep all the slots
below the object after every few megabytes kept. So a full collection also
waits until the young collections have kept at least an eighth of the bytes of
the slots the last one swept. Sweeping then costs a bounded amount per byte
they keep.

## Reusing payload storage

A slot has a fixed size, so what varies in size lives outside it: a string's
characters, a vector's elements, a record's fields, the variables a closure
captured. Each such object owns a block of memory for them, its payload, taken
from the system allocator when the object is made and given back when the
object is swept.

The system allocator handles that pattern badly. It keeps a small cache of the
blocks a program freed last, so a program that frees a block and soon asks for
one of the same size gets it at once. The heap does the opposite. It allocates
until 4 MiB are gone without freeing a block, then frees everything that died
in one sweep. Every allocation finds the cache empty, and every release finds
it full.

Measured on a loop that splits lines into strings, each string cost 208
instructions to allocate and 156 to free, more than copying its characters.

So the heap keeps the blocks itself. A sweep puts the payload of each object it
frees on a list instead of giving it back, and the next object that needs a
payload of that size takes it from the list. The lists are kept by size:

- a string's block serves any string that fits the same 16-byte step, the step
  the system allocator rounds to anyway;
- a block of elements serves a payload of the same number of elements;
- a block over 4 KiB, or of more than 256 elements, is not kept: filling one
  costs far more than allocating it.

Two rules bound the lists:

- They hold at most 4 MiB. The program allocates no more than that before the
  next collection, so more could not be used.
- Every collection first gives back what is still on the lists, then refills
  them from what it frees. A size the program stopped asking for is held for
  one round, and no size can crowd out another.

Nothing else about an object changes. It owns its payload for as long as it
lives, and reads and writes go straight to it.

A loop that turns numbers into strings runs 15% fewer instructions this way,
one that splits lines 12% fewer, and loops that make records, closures or hash
map entries about 13% fewer. The price is memory: a process peaks up to 4 MiB
higher, the size of the lists.

A design that put every new payload in one shared buffer, and moved the
survivors out at each collection, was measured first. It saved the same
allocations, but a string then had two places its characters could be, and
every read had to ask which. Loops that read strings without making any ran 4%
to 14% slower, so it was dropped.

## Safe points

Allocation never collects. The only operation that frees anything is the
collection itself, and the VM runs it at two moments: before an instruction, and
when a run ends with its value alone on the stack. The idle collection an
embedder asks for runs between evaluations, when no program is running at all.

That restriction is what makes the collector simple to trust. At those moments,
no instruction is half done and no value lives only in a Rust local variable.
Every value the program can still reach is on the stack, in a frame, or in a
root.

One argument therefore covers every allocating step, and a native procedure may
hold values in locals while it allocates, because nothing can free them until
it returns. A native procedure that calls back into Scheme is not written as a
native at all; it is a protocol of the VM, as [The Scheme VM](scheme-vm.md)
explains.

The timing was measured against collecting after each allocating step. On a
countdown loop of 20 million iterations, collecting at safe points ran about 4%
faster. A recursive Fibonacci and allocation-heavy loops showed no difference
beyond the spread between runs. The simpler argument costs nothing.
