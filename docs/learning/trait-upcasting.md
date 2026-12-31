# Gates and Halves: Narrowing a Capability with Trait Upcasting

Script code runs in places that may not do everything. While the
configuration loads there is no buffer or pane yet, so a call that reads one
has nothing to answer. While a paste handler or a row renderer runs, the code
may look at the editor but must not change it. Every call a script makes on
the editor falls into one of a few kinds: it reads or it writes, and it is
safe while the configuration loads or it needs the live editor.

## One check per kind, not per call

The editor could check each call where it is made: this one is refused while
the configuration loads, that one is refused inside a paste handler. With
hundreds of calls, one missing check is a bug nobody sees until a script
trips over it.

HUME checks the kind instead. A running script never holds the editor
itself. It holds a session, and the session has one gate per kind of call:
the reads every script may make, the writes, the live reads, the live writes,
and so on. A gate checks where the script is running and either refuses, with
the error the script sees, or hands out a view of the editor that offers the
calls of its kind and nothing else.

## Splitting a capability into halves

For the views to offer only their own calls, each group of editor calls is
split into traits by kind. Here is the idea in Rust syntax, with made-up
names:

```rust
trait NoteReads {
    fn note(&self, id: NoteId) -> Option<String>;
}

trait NoteWrites {
    fn set_note(&mut self, id: NoteId, text: String);
}

// The whole capability is the union of its halves, and every type with
// both halves has it, so no type implements it by hand.
trait Notes: NoteReads + NoteWrites {}
impl<T: NoteReads + NoteWrites + ?Sized> Notes for T {}
```

The editor still hands out the whole capability, `&mut dyn Notes`. The read
gate returns it as `&mut dyn NoteReads`, and the write gate, once it has
checked that writing is allowed, as `&mut dyn NoteWrites`.

## Trait upcasting

Turning `&mut dyn Notes` into `&mut dyn NoteReads` is *trait upcasting*: a
reference to a trait object coerces to a reference to one of its supertraits.
A trait object carries a table of the functions it can call. The table of a
trait with supertraits also holds or points at the table of each
supertrait, so the coercion only swaps one table pointer for another.
Nothing is copied or allocated. Rust has allowed it since version 1.86.

```rust
fn read_gate(whole: &mut dyn Notes) -> &mut dyn NoteReads {
    whole // coerced to the supertrait
}
```

## Why it is worth the extra traits

An editor function that tries to write through the read gate does not compile,
because `set_note` is not a method of `dyn NoteReads`. The rule "a read-only
script cannot write" stops being something every call has to remember and
becomes something the compiler checks for every call. Adding a new call means
putting it in the right half once, and every gate treats it correctly from
then on.
