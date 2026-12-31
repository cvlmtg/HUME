# HUME — Learning Notes

How HUME works inside, one concept at a time: the text model, selections and
motions, rendering, languages, plugins, and the Scheme interpreter. Each page
explains an idea and the reasoning behind it, without assuming you have the
source open. To learn how to use the editor, read the
[user manual](../user-manual/docs/index.md) instead.

---

## Index

### Core text model

How text is stored and mutated, how edits are built and how stored positions
follow them, and the invariants that must always hold.

| Topic | File |
|-------|------|
| Unicode Position Model: Bytes, Chars, and Grapheme Clusters | [learning/unicode-position-model.md](learning/unicode-position-model.md) |
| Changesets: Describing Edits as Data | [learning/changesets.md](learning/changesets.md) |
| The Undo Tree: Branches, Not a Stack | [learning/undo-tree.md](learning/undo-tree.md) |
| Buffer Invariants and Plugin Safety | [learning/buffer-invariants.md](learning/buffer-invariants.md) |

### Selection & motion

How the cursor model works, how movements are classified, and how text objects
produce selections.

| Topic | File |
|-------|------|
| Edit Operations: Acting on Selections | [learning/edit-operations.md](learning/edit-operations.md) |
| Motions vs Text Objects | [learning/motions-vs-text-objects.md](learning/motions-vs-text-objects.md) |
| Move vs Extend: Separating Position from Anchor Semantics | [learning/motion-mode.md](learning/motion-mode.md) |
| Word Motions: Selecting the Whole Word | [learning/word-motions.md](learning/word-motions.md) |
| Character Classes: Word Boundaries and the Eol Split | [learning/charclass.md](learning/charclass.md) |
| Inner vs Around: The Text Object Convention | [learning/inner-vs-around.md](learning/inner-vs-around.md) |
| Quote Scanning: Parity Instead of Depth | [learning/quote-scanning.md](learning/quote-scanning.md) |
| Matching Pairs: Depth Tracking and Two Accepted Limitations | [learning/matching-pairs.md](learning/matching-pairs.md) |

### Architecture

How rendering, input dispatch, command dispatch, and the engine/editor
boundary are structured.

| Topic | File |
|-------|------|
| The Command/Keymap/Dispatch Architecture | [learning/command-keymap-dispatch.md](learning/command-keymap-dispatch.md) |
| Dot-Repeat: Re-run the Deterministic, Record the Interactive | [learning/dot-repeat.md](learning/dot-repeat.md) |
| The Rendering Pipeline: Engine, Providers, and the 4-Stage Pipeline | [learning/rendering-pipeline.md](learning/rendering-pipeline.md) |
| Display Lines and Soft Wrap | [learning/display-lines-and-soft-wrap.md](learning/display-lines-and-soft-wrap.md) |
| Conceals and the Markdown Preview | [learning/conceals-and-preview.md](learning/conceals-and-preview.md) |
| Splits and Panes: One Buffer, Many Views | [learning/splits-and-panes.md](learning/splits-and-panes.md) |

### Languages & syntax

How buffers learn their language, how tree-sitter grammars produce syntax
highlighting — including embedded languages via injections — and how
language servers add semantic features like diagnostics and completion.

| Topic | File |
|-------|------|
| Language Identity and Detection | [learning/language-identity.md](learning/language-identity.md) |
| Tree-sitter: Grammars, Queries, and Plum | [learning/tree-sitter-pipeline.md](learning/tree-sitter-pipeline.md) |
| LSP: One Protocol Between Editors and Languages | [learning/lsp.md](learning/lsp.md) |
| Trigger Tables: Who Fires on Which Character | [learning/trigger-tables.md](learning/trigger-tables.md) |

### Plugins & registers

How plugins interact with editor state, and how HUME thinks about captured
text and paste.

| Topic | File |
|-------|------|
| Plugin Architecture: Loading, Activation, and Isolation | [learning/plugin-architecture.md](learning/plugin-architecture.md) |
| Plugin Attribution: Who Owns What | [learning/plugin-attribution.md](learning/plugin-attribution.md) |
| Runaway-Script Protection: The Watchdog Timer | [learning/runaway-script-protection.md](learning/runaway-script-protection.md) |
| Folder Trust: What May Run for a File You Only Opened | [learning/folder-trust.md](learning/folder-trust.md) |
| Gates and Halves: Narrowing a Capability with Trait Upcasting | [learning/trait-upcasting.md](learning/trait-upcasting.md) |
| Registers, the Kill Ring, and Smart-p | [learning/kill-ring-and-smart-p.md](learning/kill-ring-and-smart-p.md) |

### Scheme interpreter

How HUME's Scheme interpreter stores objects, runs code, handles control flow
and macros, and the decisions behind its data representations.

| Topic | File |
|-------|------|
| The Scheme Heap: Arenas, Handles, and Safe Points | [learning/scheme-heap.md](learning/scheme-heap.md) |
| The Scheme VM: Explicit Stacks and Call Protocols | [learning/scheme-vm.md](learning/scheme-vm.md) |
| Escape-Only Continuations: Leaving Early Without Coming Back | [learning/escape-only-continuations.md](learning/escape-only-continuations.md) |
| Hygiene: What a Name Means Where a Macro Was Written | [learning/hygiene.md](learning/hygiene.md) |
| Scheme Data: Cycles, Strings, and Numbers That Differ by Machine | [learning/scheme-data.md](learning/scheme-data.md) |

### Vimgolf

How HUME's editing model compares on real challenges, and what the idioms look like in practice.

| Topic | File |
|-------|------|
| HUME as a Golf Club | [learning/vimgolf.md](learning/vimgolf.md) |
