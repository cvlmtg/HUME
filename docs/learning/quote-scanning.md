# Quote Scanning: Parity Instead of Depth

## Why quotes are different from brackets

Brackets use distinct open and close characters (`(` vs `)`), which allows a
depth-tracking scan: increment depth on open, decrement on close, stop at
depth zero. This handles nesting correctly.

Quotes use the *same* character for open and close (`"..."`, `'...'`). There
is no depth to track, and nesting is ambiguous anyway (most languages do not
allow nested same-character quotes). A different algorithm is needed.

## The syntax tree first

A syntax tree removes the ambiguity, because it knows which quote characters
delimit a string literal. When the buffer has a tree, a quote text object
asks it for the innermost string literal of that quote character around the
cursor, and takes the literal's quotes as the pair.

This covers what no scan of characters can: a raw string, a triple-quoted
string, a string that spans several lines. A quote escaped inside the
literal is content, because the grammar already read it that way.

A "string literal" here is whatever the grammar's highlighting marks as a
string. The surround family (`ms"`, `ms'`, ``ms` ``) finds its pair the same
way.

## The parity scan

With no literal around the cursor, the pair comes from a scan of the cursor's
line. That is the case in a buffer with no grammar, and for quotes the
grammar does not read as a string: an apostrophe pair in a comment, quoted
words in prose, an inline code span in Markdown.

The scan walks the line and uses parity to assign roles:

```
Position:  0   1   2   3   4   5   6   7
           "   h   e   l   l   o   "   !
           ↑                       ↑
         odd (open)              even (close)
```

The scan goes left to right. Each quote character it finds alternates
between "opening" (odd occurrence) and "closing" (even occurrence). When a
complete pair is found, the scan checks whether the cursor falls inside it,
on either quote included. If it does, the pair is returned; if not, the pair
is discarded and the search continues with the next pair.

Two kinds of quote are skipped, so they never shift the count: a quote
inside a string literal the tree found on the line, and a quote escaped by a
backslash (`\"`).

A cursor *on* a quote character is handled by the same parity logic: whether
that quote is the opener or the closer depends on how many counted quotes
precede it on the line.

## Why the parity scan stays on one line

Bracket text objects walk the whole buffer and track depth. They work across
lines because `(` and `)` are asymmetric: the scanner can always tell which
direction it is going. See [Matching Pairs](matching-pairs.md) for how the
same asymmetry is used to jump between a bracket and its partner.

The parity scan cannot be extended to several lines with the same
guarantee. Suppose line 1 has an unmatched `"` (an apostrophe in a comment,
a stray character). The parity count is then off by one for every line that
follows: every pair assignment downstream is inverted, and the text object
selects the wrong region.

So the parity scan is bounded to the cursor's line, for all three quote
characters. A backtick text object does not reach across a multiline inline
code span in Markdown (CommonMark allows `` `foo\nbar` ``), because Markdown's
grammar does not mark a code span as a string. A quote pair that spans lines
is found only through the syntax tree.

## Empty pairs

An empty pair (`""`, `''`, ``` `` ```) has no inner range in the
inclusive-selection model, so `mi"` inside `""` is a no-op rather than a
zero-width selection.

---

*See also: [Matching Pairs](matching-pairs.md) for the depth-tracking scan
brackets use; [Tree-sitter: Grammars, Queries, and Plum](tree-sitter-pipeline.md)
for syntax trees.*
