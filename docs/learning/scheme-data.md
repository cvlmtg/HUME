# Scheme Data: Cycles, Strings, and Numbers That Differ by Machine

## Cyclic data is ordinary

Scheme lets a program build a list whose tail points back into itself, and the
reader accepts datum labels such as `#0=(a b . #0#)` that write one. Any
procedure that walks a list until it reaches `()` would run forever on such a
list. The report asks several procedures, `list?` and `length` among them, to
cope with a circular list instead of hanging. So every walk the interpreter
makes along a list or a nested structure has to know when it has been round.

## The tortoise walk

A list walk keeps a second pointer, the tortoise, that trails the walk. The
walk advances one pair per step and the tortoise one pair for every two steps.

```
a -> b -> c -> d -> e
          ^         |
          +---------+      (the cycle is c d e)
```

In a list that ends, the walk reaches the end and the tortoise is never met. In
a circular list the walk eventually laps the tortoise, and the two are at the
same pair. A comparison of handles then proves the list is circular. For a list
with a tail of μ pairs before a cycle of λ pairs, the walk has returned every
pair once and detects the cycle within 2(μ+λ) + 1 steps.

The walk costs a pointer and a counter of extra state, and no allocation. It
does not mark the pairs it visits, so it works on a heap that is free to change
between two steps: if the tortoise's own tail has stopped being a pair, it
restarts from where the walk is.

The expander finds a circular form in two ways. The tortoise walk finds a form
whose spine loops back on itself. A cycle through a form's subforms is found by
the set of pairs open on the path from the top-level form to the form being
expanded: a spine that meets one of them is circular.

## Comparing structures with `equal?`

`equal?` compares two values as trees: pairs and vectors element by element,
strings by their text, bytevectors by bytes, and everything else with `eqv?`.
With cycles, or with a structure that shares a large subtree many times, the
trees are infinite or exponentially large. The report requires `equal?` to
terminate anyway, and to say whether the two infinite unfoldings agree.

The pending pairs of values wait on a stack, as [the VM page](scheme-vm.md)
describes for every stage. The comparison runs in two phases:

1. For the first 256 comparisons, the stack is a fixed array and nothing is
   remembered. Small trees, the common case, compare with no allocation at all.
2. Past that, or when an expansion would overflow the array, the comparison goes
   on from the same pending pairs and tracks every container it has expanded in
   a union-find (Adams and Dybvig, "Efficient nondestructive equality checking
   for trees and graphs", 2008).

The union-find groups containers into classes. Expanding two containers merges
their classes, and two containers that are already in one class are taken as
equal without looking inside them again. That is sound because the largest
relation under which the two unfoldings agree is an equivalence relation, and
any mismatch below ends the whole comparison with `false`. Every expansion
merges two classes, so the number of expansions is bounded by the containers
both arguments reach, circular or shared.

## Fixed-width strings

A Scheme string supports `string-ref` and `string-set!` by index, and
characters are Unicode scalar values. Storing UTF-8 makes indexing a scan,
because characters take one to four bytes. Storing four bytes per character makes
every string four times larger than ASCII text needs.

The interpreter stores one unit per character, at the width of the widest
character the string has held:

| Widest character held | Unit |
|---|---|
| ASCII | 1 byte |
| Within the Basic Multilingual Plane | 2 bytes |
| Anything else | 4 bytes |

Character `k` is always unit `k`, so indexing takes constant time. A string that
has held only ASCII is its own UTF-8 text, and can be read as a `&str` with no
copy.

Writing a character wider than the string converts the whole string to the
wider width first. A string never narrows. Narrowing after a write removed the
widest character would need a rescan to know the new widest character, and a
loop that alternates a wide write with a narrow one would pay the length of the
string on every write. With widening only, a string widens at most twice in its
life: 1 to 2 to 4 bytes.

## Lesson: `HashSet::clear` costs the set's capacity

A set that is cleared between uses looks free to reuse. But `HashSet::clear`
visits the whole allocation, not only the elements. Once one very wide list has
grown the set, every later `clear` pays for that capacity, even when the next
list has three elements.

Reusing one cleared set for each list a compiler walks therefore makes compiling a
wide list cost its width again for every later list form. The circular-spine
check avoids the set entirely. The tortoise walk finds the cycle with one
extra pointer, however wide the list is.

## Lesson: a NaN's sign bit depends on the CPU

IEEE 754 gives a NaN a sign bit, and the hardware chooses it. The same
operation, `0.0 / 0.0`, sets the bit on x86_64 and leaves it clear on aarch64.
A `write` that printed the sign would print `-nan.0` on one machine and
`+nan.0` on the other for the same program.

The interpreter prints every NaN as `+nan.0`, whatever its sign bit. The report
allows that: section 6.2.4 says "The use of signs in the written
representation does not necessarily reflect the underlying sign of the NaN
value", and it gives no way to tell two NaNs apart. Output then agrees across
machines.
