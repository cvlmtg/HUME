# Scheme Crash Course

This page teaches enough Scheme to read and write an `init.scm` or a plugin. Each example shows its result after `; →`. Everything here is standard R7RS or one of the SRFIs HUME provides, so it is already imported. [Scripting Language](../scripting.md) covers what HUME adds and where it differs from the standard.

## Reading Scheme

Everything is an expression in parentheses. The first word names the procedure and the rest are its arguments, so arithmetic is written prefix:

```scheme
(+ 1 2 3)                       ; → 6
(* 2 (+ 3 4))                   ; → 14
(string-append "foo" "bar")     ; → "foobar"
```

A `;` starts a comment that runs to the end of the line.

The values you meet most:

| Written | Is |
|---------|----|
| `42`, `-7`, `2.5` | numbers |
| `"text"` | a string |
| `#\a`, `#\space`, `#\newline` | characters |
| `#t`, `#f` | true and false |
| `'info` | a symbol: a name, used for fixed choices such as a log level or a mode |
| `'(1 2 3)` | a list |
| `'()` | the empty list |

The quote `'` means "this, as written": `'info` is the symbol `info`, not a variable named `info`, and `'(1 2 3)` is a list, not a call to a procedure named `1`. Nothing inside a quoted list is evaluated. To put a variable's value in a list, build it with `list`:

```scheme
(define branch "main")
'("checkout" branch)            ; → ("checkout" branch), the symbol, not the value
(list "checkout" branch)        ; → ("checkout" "main")
```

## Naming things

`define` names a value, and `lambda` makes a procedure. `(define (name args …) body)` is short for defining a `lambda`:

```scheme
(define width 4)
(define double (lambda (n) (* 2 n)))
(define (triple n) (* 3 n))

(double width)                  ; → 8
(triple width)                  ; → 12
```

A procedure returns the value of the last expression in its body. There is no `return`.

Where a `define` sits decides who sees its name. At the top of a file, the whole file sees it. At the start of a procedure's body, only that body does:

```scheme
(define (file-stem name)
  (define dot (string-index name (lambda (c) (char=? c #\.))))
  (substring name 0 dot))

(file-stem "notes.md")          ; → "notes"
dot                             ; error: dot is not defined here
```

`let` also names values, but only for the expressions inside its own parentheses. The names are gone after its closing parenthesis, and the whole `let` gives back the value of its last expression:

```scheme
(let ((a 1) (b 2))
  (+ a b))                      ; → 3
```

A `define` is not an expression, so it cannot go where a value is expected. A `let` is one, so it can go anywhere, such as an argument to another call:

```scheme
(string-append "line "
               (let ((n 41))
                 (number->string (+ n 1))))   ; → "line 42"
```

`let*` works like `let`, but sets its names one after another, so a later name can use an earlier one. This computes the same as `file-stem` above:

```scheme
(let* ((name "notes.md")
       (dot (string-index name (lambda (c) (char=? c #\.)))))
  (substring name 0 dot))       ; → "notes"
```

As a rule, `define` what a whole file or a whole procedure uses, and `let` a value that only one expression needs.

## Truth and choices

Only `#f` is false. Every other value counts as true, `0`, `""` and `'()` included.

```scheme
(if (> 3 2) "yes" "no")         ; → "yes"
(if 0 "true" "false")           ; → "true"

(define (size-name n)
  (cond ((< n 10) "small")
        ((< n 100) "medium")
        (else "large")))
(size-name 42)                  ; → "medium"
```

`when` runs its body only when the test is true, and `unless` only when it is false. Use them for side effects, where there is no "else" value:

```scheme
(register-hook! 'on-language-set
  (lambda (pane lang)
    (when (equal? lang "go")
      (set-buffer-option! pane "indent-style" "hard"))))
```

`and` returns its first false value, or its last value when none is false. `or` returns its first true value, or `#f`. So they do more than combine tests:

```scheme
(and 1 2 3)                     ; → 3
(and 1 #f 3)                    ; → #f
(or #f "fallback")              ; → "fallback"
```

A hook that returns either a new value or `#f` often reads `(and previous (string-append previous ": " pasted))`: `#f` when there is no `previous`, the new text when there is.

## Equality

Scheme has several equality tests. Pick by what you compare:

| Compare | With |
|---------|------|
| numbers | `=`, `<`, `>`, `<=`, `>=` |
| symbols | `eq?` |
| characters | `char=?`, or `eqv?` |
| strings, lists, and anything else by content | `equal?` |

```scheme
(eq? 'insert 'insert)           ; → #t
(equal? "abc" "abc")            ; → #t
(equal? '(1 (2 3)) '(1 (2 3)))  ; → #t
```

When in doubt, use `equal?`.

## Lists

A list is built from pairs: `cons` puts a value in front of a list, `car` takes its first element and `cdr` the rest.

```scheme
(cons 1 '(2 3))                 ; → (1 2 3)
(car '(1 2 3))                  ; → 1
(cdr '(1 2 3))                  ; → (2 3)
(null? '())                     ; → #t
(length '(1 2 3))               ; → 3
(append '(1 2) '(3 4))          ; → (1 2 3 4)
```

Most list work goes through procedures that take a procedure:

```scheme
(map (lambda (n) (* n n)) '(1 2 3))       ; → (1 4 9)
(filter odd? '(1 2 3 4 5))                ; → (1 3 5)
(fold + 0 '(1 2 3 4))                     ; → 10
(find (lambda (s) (string-prefix? "b" s)) '("apple" "banana" "cherry"))   ; → "banana"
(apply max '(3 9 4))                      ; → 9
```

- `for-each` is `map` for side effects: it calls the procedure on each element and returns nothing useful.
- `fold` calls its procedure with each element and the result so far, starting from the value you give it: `(fold cons '() '(1 2 3))` is `(3 2 1)`.
- `apply` calls a procedure with the elements of a list as its arguments.

A pair whose `cdr` is not a list is written with a dot, `("KEY" . "VALUE")`. A list of such pairs, called an association list, is the simplest table. `assoc` finds an entry by key with `equal?`, and `assq` with `eq?`:

```scheme
(define colors '((error . "red") (warning . "yellow")))
(assq 'warning colors)          ; → (warning . "yellow")
(cdr (assq 'warning colors))    ; → "yellow"
(assq 'hint colors)             ; → #f
```

## Loops

Scheme has no `for` or `while`. A loop is a procedure that calls itself, and a *named let* writes one in place: it names the loop, gives its variables their first values, and each call to the name starts the next round with new values:

```scheme
(let loop ((i 1) (total 0))
  (if (> i 10)
      total
      (loop (+ i 1) (+ total i))))  ; → 55
```

A call that is the last thing a procedure does replaces the call that made it instead of growing the stack, so a loop like this one can run for any number of rounds.

Many loops are a list procedure in disguise: `(fold + 0 (iota 10 1))` sums the ten numbers `iota` lists from 1, and gives 55 too.

## Strings and characters

```scheme
(string-append "line " (number->string 42))     ; → "line 42"
(string->number "17")                           ; → 17
(string->number "seventeen")                    ; → #f
(substring "hello world" 6 11)                  ; → "world"
(string-length "héllo")                         ; → 5
(string-upcase "todo")                          ; → "TODO"
(string-split "a,b,c" ",")                      ; → ("a" "b" "c")
(string-join '("a" "b" "c") ", ")               ; → "a, b, c"
(string-prefix? "core:" "core:lsp")             ; → #t
(string-contains "hello world" "o w")           ; → 4
(string-index "key=value" (lambda (c) (char=? c #\=)))  ; → 3
```

Positions and lengths count characters, not bytes, and start at 0. `substring` takes a start and an end, and the end is not included.

## State that changes

`set!` gives an existing variable a new value. A plugin keeps state between hook calls in a top-level variable:

```scheme
(define saves 0)

(register-hook! 'on-buffer-save
  (lambda (pane)
    (set! saves (+ saves 1))
    (log! 'info "saves this session:" saves)))
```

A procedure can keep state of its own the same way, in a variable of a `let` around its `lambda`:

```scheme
(define next-id
  (let ((n 0))
    (lambda ()
      (set! n (+ n 1))
      n)))

(next-id)                       ; → 1
(next-id)                       ; → 2
```

A box holds one value you can change, and can be passed around like any value: `(box 0)` makes one, `unbox` reads it and `set-box!` changes it.

## Comparators

A set or a map has to decide when two keys are the same key. `equal?` answers that, but a hashmap also needs a number to file each key under (a hash), and a sorted map needs to know which key comes first. A *comparator* bundles those answers for a kind of value, and every set and map takes one when you make it.

`(make-default-comparator)` works for every value: numbers, strings, symbols, characters, lists, vectors. Two strings with the same text are the same key, and two lists with the same elements are too. It is almost always the right choice.

You need another comparator only when "the same" means something else. This one makes keys that differ only in letter case the same key:

```scheme
(define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
(hashmap-ref (hashmap ci "README" 1) "readme")  ; → 1
```

`make-comparator` takes a test for the values it accepts, an equality, an ordering and a hash.

## Hashmaps and mappings

A hashmap maps keys to values. `hashmap` takes a comparator and then keys and values in turn. HUME hands records over as hashmaps with symbol keys, and many editor functions take one. `hash` builds one with the default comparator, so `(hash 'line 12)` is `(hashmap (make-default-comparator) 'line 12)`:

```scheme
(define h (hash 'name "notes.md" 'line 12))

(hashmap-ref h 'name)                     ; → "notes.md"
(hashmap-ref/default h 'column 0)         ; → 0
(hashmap-contains? h 'line)               ; → #t
(hashmap-size h)                          ; → 2
```

`hashmap-ref` raises an error for a key the hashmap doesn't have. Use `hashmap-ref/default` when a key may be missing.

A hashmap never changes. `hashmap-set`, `hashmap-delete` and `hashmap-update/default` return a new hashmap and leave the old one as it was, so always use their result:

```scheme
(define h2 (hashmap-set h 'line 13))
(hashmap-ref h2 'line)                    ; → 13
(hashmap-ref h 'line)                     ; → 12

(define counts (hash))
(define counts2 (hashmap-update/default counts "rust" (lambda (n) (+ n 1)) 0))
(hashmap-ref counts2 "rust")              ; → 1
```

[What a script can call](../scripting.md#what-a-script-can-call) has the rule for the versions whose names end in `!`.

To keep a hashmap that grows over time, keep it in a variable and `set!` the variable to each new hashmap. This counts the buffers opened per language:

```scheme
(define opened (hash))

(register-hook! 'on-language-set
  (lambda (pane lang)
    (set! opened (hashmap-update/default opened lang (lambda (n) (+ n 1)) 0))))
```

To go through every entry, use `hashmap-for-each`, which calls a procedure with each key and value, or `hashmap-fold`, which also passes the result so far:

```scheme
(hashmap-fold (lambda (key value total) (+ value total))
              0
              (hash 'a 1 'b 2 'c 3))  ; → 6
```

`hashmap-keys`, `hashmap-values` and `hashmap->alist` return the keys, the values, or `(key . value)` pairs as lists. A hashmap's entries come in no particular order. When you want the keys in order, use a *mapping*, which works the same way with `mapping` in place of `hashmap` in each name, and keeps its keys sorted:

```scheme
(mapping->alist (mapping (make-default-comparator) "pear" 3 "apple" 5))
                                          ; → (("apple" . 5) ("pear" . 3))
```

A set holds values without duplicates, and never changes either:

```scheme
(define langs (set (make-default-comparator) "rust" "go"))
(set-contains? langs "go")                          ; → #t
(set-size (set-adjoin langs "go" "zig"))            ; → 3
```

## Records

`define-record-type` makes a type with named fields, along with the procedures that make one, test for one, and read and change its fields:

```scheme
(define-record-type location
  (make-location path line)
  location?
  (path location-path)
  (line location-line set-location-line!))

(define here (make-location "src/main.rs" 10))
(location-path here)            ; → "src/main.rs"
(location? here)                ; → #t
```

## Sorting

`list-sort` takes the ordering first and the list second:

```scheme
(list-sort < '(3 1 2))                    ; → (1 2 3)
(list-sort string<? '("pear" "apple"))    ; → ("apple" "pear")
(list-sort (lambda (a b) (> (cdr a) (cdr b)))
           '(("a" . 1) ("b" . 3) ("c" . 2)))  ; → (("b" . 3) ("c" . 2) ("a" . 1))
```

## Where next

- The [R7RS report](https://standards.scheme.org/official/r7rs.pdf) defines the language and every standard procedure. Its chapter 6 lists them by type.
- Each SRFI's text, linked from [Scripting Language](../scripting.md#what-a-script-can-call), lists the procedures that SRFI adds.
- [Scripting Language](../scripting.md) covers HUME's keyword arguments, `[ ]` brackets, errors, and how code is split into files.
