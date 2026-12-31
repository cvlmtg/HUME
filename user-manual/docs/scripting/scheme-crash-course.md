# Scheme Crash Course

This page teaches enough Scheme to read and write an `init.scm` or a plugin. Each example shows its result after `; →`. Everything here is standard R7RS, one of the SRFIs HUME provides, or one of HUME's own procedures, so it is already imported. [Scripting Language](../scripting.md) covers what HUME adds and where it differs from the standard.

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
(define (shout text)
  (define loud (string-upcase text))
  (string-append loud "!"))

(shout "hello")                 ; → "HELLO!"
loud                            ; error: loud is not defined here
```

`let` also names values, but only for the expressions inside its parentheses. The names are gone after its closing parenthesis, and the whole `let` gives back the value of its last expression:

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

`let*` works like `let`, but sets its names one after another, so a later name can use an earlier one:

```scheme
(let* ((width 4)
       (doubled (* 2 width)))
  (+ width doubled))            ; → 12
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
; no indent guides in long files
(register-hook! 'on-buffer-open
  (lambda (buffer)
    (when (> (buffer-line-count buffer) 10000)
      (set-buffer-option! buffer "indent-guides" #f))))
```

`and` returns its first false value, or its last value when none is false. `or` returns its first true value, or `#f`. So they do more than combine tests:

```scheme
(and 1 2 3)                     ; → 3
(and 1 #f 3)                    ; → #f
(or #f "fallback")              ; → "fallback"
```

An [`on-paste`](../writing-plugins/hooks.md#rewriting-a-paste) handler, which returns either new text or `#f`, can read `(and previous (string-append previous ": " pasted))`: `#f` when there is no `previous`, the new text when there is.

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

A list is a chain of *pairs*. A pair holds two values: `cons` makes one, `car` reads the first value and `cdr` the second. In a list, each pair's `car` is an element and its `cdr` is the rest of the list. The last pair's `cdr` is the empty list `'()`:

```scheme
(cons 1 (cons 2 (cons 3 '())))  ; → (1 2 3), the same list as '(1 2 3)
(cons 1 '(2 3))                 ; → (1 2 3)
(car '(1 2 3))                  ; → 1
(cdr '(1 2 3))                  ; → (2 3)
(null? '())                     ; → #t
```

`cons` adds an element at the front. `first`, `second`, `third` and so on up to `tenth` name a list's elements. Other Scheme code often spells them `car`, `cadr` and `caddr`: `cadr` is the `car` of the `cdr`, and `caddr` the `car` of the `cdr` of the `cdr`. Both spellings give the same elements.

Keep `car` and `cdr` for working with the pairs themselves: taking apart a dotted pair (see the next section), and going through a list one pair at a time, as below. `cdr` is the only way to get the rest of a list.

Other procedures reach further in or join lists. `list-ref` counts positions from 0:

```scheme
(first '(1 2 3))                ; → 1
(second '(1 2 3))               ; → 2
(third '(1 2 3))                ; → 3
(list-ref '(a b c) 2)           ; → c
(last '(1 2 3))                 ; → 3
(length '(1 2 3))               ; → 3
(append '(1 2) '(3 4))          ; → (1 2 3 4)
(reverse '(1 2 3))              ; → (3 2 1)
```

A procedure that goes through a list looks at the `car`, then calls itself on the `cdr`, and stops at the empty list. This one counts the words longer than three characters:

```scheme
(define (count-long words)
  (cond ((null? words) 0)
        ((> (string-length (car words)) 3) (+ 1 (count-long (cdr words))))
        (else (count-long (cdr words)))))

(count-long '("a" "tree" "of" "words"))   ; → 2
```

Since `cons` adds at the front, a list built one element at a time comes out backwards. [Loops](#loops) shows how to put it in order.

`iota` makes a list of numbers. It takes how many, then the first number (0 when left out), then the step between them (1 when left out):

```scheme
(iota 5)                        ; → (0 1 2 3 4)
(iota 5 1)                      ; → (1 2 3 4 5)
(iota 3 0 10)                   ; → (0 10 20)
```

## Pairs and association lists

A pair whose `cdr` is not a list is written with a dot: `(cons "a" 1)` is `("a" . 1)`. So `(a . b)` is one pair holding two values, while `(a b)` is a list of two pairs: `a`, then the list `(b)`. That changes how you reach the second value:

```scheme
(cdr '(a . b))                  ; → b
(cdr '(a b))                    ; → (b)
(second '(a b))                 ; → b
```

Use a dotted pair for two values that always go together, such as a key and its value: `car` gives one and `cdr` the other. Use a list when the number of values can vary.

A list of such pairs is an *association list*, or *alist*: the simplest table, handy for a few entries written by hand. A hashmap (see [Hashmaps and mappings](#hashmaps-and-mappings)) suits a table with many entries, and is what HUME's editor functions take.

`assq`, `assv` and `assoc` find an entry by its key. Each returns the whole pair, or `#f` when no key matches. They differ only in the equality test they compare keys with (see [Equality](#equality)):

| Keys are | Use | Compares with |
|----------|-----|---------------|
| symbols | `assq` | `eq?` |
| numbers or characters | `assv` | `eqv?` |
| strings, lists, or anything else | `assoc` | `equal?` |

`eq?` only tells whether two values are the very same one. Every `'warning` is the same symbol, so `assq` finds symbol keys. Two strings with the same text can be two separate strings, though, so `assq` may miss a string key that `assoc` finds. `assoc` works for every key, so use it when unsure.

```scheme
(define colors '((error . "red") (warning . "yellow")))
(assq 'warning colors)          ; → (warning . "yellow")
(cdr (assq 'warning colors))    ; → "yellow"
(assq 'hint colors)             ; → #f

(assv 2 '((1 . "one") (2 . "two")))   ; → (2 . "two")

(define sizes '(("small" . 10) ("large" . 100)))
(assoc "large" sizes)           ; → ("large" . 100)
```

`(cdr (assq 'hint colors))` is an error, since `cdr` can't take `#f`. When a key may be missing, check the entry first:

```scheme
(define (color-of level)
  (let ((entry (assq level colors)))
    (and entry (cdr entry))))

(color-of 'error)               ; → "red"
(color-of 'hint)                ; → #f
```

## Working through a list

Most list work goes through procedures that take a procedure and call it on each element:

```scheme
(map (lambda (n) (* n n)) '(1 2 3))       ; → (1 4 9)
(map + '(1 2 3) '(10 20 30))              ; → (11 22 33)
(filter odd? '(1 2 3 4 5))                ; → (1 3 5)
(remove odd? '(1 2 3 4 5))                ; → (2 4)
(find (lambda (s) (string-prefix? "b" s)) '("apple" "banana" "cherry"))   ; → "banana"
(any odd? '(2 4 5))                       ; → #t
(every odd? '(1 3 4))                     ; → #f
(delete-duplicates '(a b a c b))          ; → (a b c)
(fold + 0 '(1 2 3 4))                     ; → 10
```

- `map` returns the list of results. Given several lists, it takes one element from each per call.
- `filter` keeps the elements the test accepts, and `remove` drops them.
- `find` returns the first element the test accepts, or `#f`. `any` tells whether the test accepts some element, and `every` whether it accepts all of them.
- `fold` calls its procedure with each element and the result so far, starting from the value you give it. `(fold + 0 '(1 2 3 4))` computes `(+ 4 (+ 3 (+ 2 (+ 1 0))))`, and `(fold cons '() '(1 2 3))` is `(3 2 1)`.

`for-each` is `map` for side effects: it calls the procedure on each element and returns nothing useful.

```scheme
(for-each (lambda (name) (log! 'info "opened" name))
          '("main.rs" "lib.rs"))
```

`max` takes its numbers as separate arguments: `(max 3 9 4)` is 9. Given one list instead, `(max '(3 9 4))` is an error, because a list is not a number. `apply` calls a procedure with the elements of a list as its arguments, so `(apply max '(3 9 4))` is the call `(max 3 9 4)`. Use it when the values are already in a list, such as the result of `map`:

```scheme
(max 3 9 4)                                         ; → 9
(apply max '(3 9 4))                                ; → 9
(apply max (map string-length '("a" "tree" "of"))) ; → 4
(apply string-append '("a" "b" "c"))                ; → "abc"
```

## Optional and rest arguments

A parameter after a dot takes every argument that is left, as a list. A procedure written this way accepts any number of them:

```scheme
(define (total first . others)
  (apply + first others))

(total 5)                       ; → 5
(total 5 10 20)                 ; → 35
```

`case-lambda` makes a procedure with one body for each number of arguments:

```scheme
(define area
  (case-lambda
    ((side) (* side side))
    ((width height) (* width height))))

(area 3)                        ; → 9
(area 3 4)                      ; → 12
```

In HUME, a parameter written `(name default)` is optional, and takes its default when the call leaves it out:

```scheme
(define (indent text (width 2))
  (string-append (make-string width #\space) text))

(indent "x")                    ; → "  x"
(indent "x" 4)                  ; → "    x"
```

[Keyword arguments](../scripting.md#keyword-arguments) covers these and the arguments passed by name, such as `#:prompt "files: "`.

## Loops

Scheme has no `for` or `while`. A loop is a procedure that calls itself, and a *named let* writes one in place: it names the loop, gives its variables their first values, and each call to the name starts the next round with new values:

```scheme
(let loop ((i 1) (total 0))
  (if (> i 10)
      total
      (loop (+ i 1) (+ total i))))  ; → 55
```

A call that is the last thing a procedure does replaces the call that made it instead of growing the stack, so a loop like this one can run for any number of rounds.

A loop that builds a list adds each element at the front with `cons`, so it reverses the list once at the end:

```scheme
(let loop ((i 1) (squares '()))
  (if (> i 4)
      (reverse squares)
      (loop (+ i 1) (cons (* i i) squares))))   ; → (1 4 9 16)
```

Many loops are a list procedure in disguise. `(map (lambda (i) (* i i)) (iota 4 1))` gives the same squares, and `(fold + 0 (iota 10 1))` sums the numbers from 1 to 10, 55 like the first loop.

## Strings and characters

```scheme
(string-append "line " (number->string 42))     ; → "line 42"
(string->number "17")                           ; → 17
(string->number "seventeen")                    ; → #f
(substring "hello world" 6 11)                  ; → "world"
(string-length "héllo")                         ; → 5
(string-ref "hello" 1)                          ; → #\e
(make-string 3 #\#)                             ; → "###"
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
  (lambda (buffer)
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

## Hashmaps and mappings

A hashmap maps keys to values. `hash` makes one from keys and values in turn. HUME hands its data over as hashmaps with symbol keys, and many editor functions take one.

```scheme
(define h (hash 'name "notes.md" 'line 12))

(hashmap-ref h 'name)                     ; → "notes.md"
(hashmap-ref/default h 'column 0)         ; → 0
(hashmap-contains? h 'line)               ; → #t
(hashmap-size h)                          ; → 2
```

There are two ways to read a key:

- `hashmap-ref` raises an error when the hashmap doesn't have the key. Use it for a key that must be there, so that a missing key stops the script with an error instead of going on with a wrong value.
- `hashmap-ref/default` returns the value you give it when the key is missing. Use it for a key that may be absent.

A hashmap never changes. `hashmap-set`, `hashmap-delete` and `hashmap-update/default` return a new hashmap and leave the old one as it was, so always use their result:

```scheme
(define h2 (hashmap-set h 'line 13))
(hashmap-ref h2 'line)                    ; → 13
(hashmap-ref h 'line)                     ; → 12
```

There are two ways to change a key's value too:

- `hashmap-set` stores a value you already have, replacing the key's old value if it had one.
- `hashmap-update/default` works out the new value from the old one. It calls your procedure with the key's value, or with the default you give when the key is missing, and stores what the procedure returns. Counting and collecting work this way.

```scheme
(define counts (hash "rust" 1))
(hashmap-ref (hashmap-set counts "rust" 5) "rust")                                  ; → 5
(hashmap-ref (hashmap-update/default counts "rust" (lambda (n) (+ n 1)) 0) "rust")  ; → 2
(hashmap-ref (hashmap-update/default counts "go" (lambda (n) (+ n 1)) 0) "go")      ; → 1
```

| To | Use |
|----|-----|
| read a key that must be there | `hashmap-ref` |
| read a key that may be missing | `hashmap-ref/default` |
| store a value | `hashmap-set` |
| change a value based on the one before | `hashmap-update/default` |
| remove a key | `hashmap-delete` |

[What a script can call](../scripting.md#what-a-script-can-call) has the rule for the versions whose names end in `!`.

To keep a hashmap that grows over time, keep it in a variable and `set!` the variable to each new hashmap. This counts the buffers opened per language:

```scheme
(define opened (hash))

(register-hook! 'on-language-set
  (lambda (buffer lang)
    (set! opened (hashmap-update/default opened lang (lambda (n) (+ n 1)) 0))))
```

To go through every entry, use `hashmap-for-each`, which calls a procedure with each key and value, or `hashmap-fold`, which also passes the result so far:

```scheme
(hashmap-fold (lambda (key value total) (+ value total))
              0
              (hash 'a 1 'b 2 'c 3))  ; → 6
```

`hashmap-keys`, `hashmap-values` and `hashmap->alist` return the keys, the values, or `(key . value)` pairs as lists.

A hashmap's entries come in no particular order. When you want the keys in order, use a *mapping*, which works the same way with `mapping` in place of `hashmap` in each name, and keeps its keys sorted. `mapping` takes a comparator before the keys and values, and `(make-default-comparator)` is the usual one (see [Comparators](#comparators)):

```scheme
(mapping->alist (mapping (make-default-comparator) "pear" 3 "apple" 5))
                                          ; → (("apple" . 5) ("pear" . 3))
```

A set holds values without duplicates, takes a comparator the same way, and never changes either:

```scheme
(define langs (set (make-default-comparator) "rust" "go"))
(set-contains? langs "go")                          ; → #t
(set-size (set-adjoin langs "go" "zig"))            ; → 3
```

## Comparators

A set or a map has to decide when two keys are the same key. `equal?` answers that, but a hashmap also needs a number to file each key under (a hash), and a mapping needs to know which key comes first. A *comparator* bundles those answers for a kind of value. `hashmap`, `mapping` and `set` take one first, before their keys or values.

`(make-default-comparator)`, which `hash` uses, works for every value: numbers, strings, symbols, characters, lists, vectors. Two strings with the same text are the same key, and two lists with the same elements are too. It is almost always the right choice.

You need another comparator only when "the same" means something else. This one makes keys that differ only in letter case the same key:

```scheme
(define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
(hashmap-ref (hashmap ci "README" 1) "readme")  ; → 1
```

`make-comparator` takes a test for the values it accepts, an equality, an ordering and a hash.

## Records

A record is a value with a fixed set of named fields. `define-record-type` declares a kind of record, and names the procedures that work with it:

```scheme
(define-record-type location                 ; the record's type
  (make-location path line)                  ; makes one, filling these fields
  location?                                  ; tests for one
  (path location-path)                       ; a field, and the procedure that reads it
  (line location-line set-location-line!))   ; a field, its reader, and its writer
```

Each field lists a reader, and a writer if it should be changeable:

```scheme
(define here (make-location "src/main.rs" 10))
(location-path here)            ; → "src/main.rs"
(location-line here)            ; → 10
(location? here)                ; → #t
(location? "src/main.rs")       ; → #f
```

Unlike a hashmap, a record changes in place. `set-location-line!` changes `here` itself, so every variable and list holding it sees the new line. A field without a writer, such as `path` here, can't be changed.

```scheme
(set-location-line! here 11)
(location-line here)            ; → 11
```

Records go in lists like any value, and their readers are procedures, so they pass straight to `map` and the rest:

```scheme
(define hits (list (make-location "a.rs" 3) (make-location "b.rs" 8)))
(map location-path hits)                                              ; → ("a.rs" "b.rs")
(location-path (find (lambda (hit) (> (location-line hit) 5)) hits))  ; → "b.rs"
```

Use a record for values your own code makes and reads, when you know their fields in advance. Use a hashmap where HUME expects one, or when the keys vary from one value to the next.

## Sorting

`list-sort` takes the ordering first and the list second:

```scheme
(list-sort < '(3 1 2))                    ; → (1 2 3)
(list-sort string<? '("pear" "apple"))    ; → ("apple" "pear")
(list-sort (lambda (a b) (> (cdr a) (cdr b)))
           '(("a" . 1) ("b" . 3) ("c" . 2)))  ; → (("b" . 3) ("c" . 2) ("a" . 1))
```

## Errors

`error` raises an error from a message and the values it is about. An error that nothing catches stops the script and is reported in `:messages`.

```scheme
(define (parse-width text)
  (or (string->number text)
      (error "not a number:" text)))

(parse-width "12")              ; → 12
(parse-width "wide")            ; error: not a number: "wide"
```

`guard` catches an error. It names the raised value, then lists clauses as `cond` does, then the expressions to try. This one logs a warning and gives 4 in place of the width:

```scheme
(guard (e (#t (log! 'warning "bad width:" (error-text e))
              4))
  (parse-width "wide"))         ; → 4
```

- `e` is the name the clauses use for what was raised.
- Each clause is a test and the expressions to run when it is true. The first true test wins, and its last expression is the value of the whole `guard`. A `#t` test catches everything.
- When no test is true, the error goes on as if the `guard` were not there.
- When nothing is raised, the `guard` gives the value of the last expression after the clauses.

`error-text` gives the text HUME reports for a raised value. A test can also pick out one kind of error, such as `file-error?` for a file that can't be read:

```scheme
(guard (e ((file-error? e) ""))
  (read-file "notes.txt"))      ; → "", when the file can't be read
```

## Where next

- [A Scheme Primer](https://files.spritely.institute/papers/scheme-primer.html) is a friendly introduction to Scheme that assumes no programming experience. It uses Guile, another Scheme, so a few of its procedures have other names in HUME or are missing.
- [docs.scheme.org](https://docs.scheme.org/) lists more tutorials and books.
- The [R7RS report](https://standards.scheme.org/official/r7rs.pdf) defines the language and every standard procedure. Its chapter 6 lists them by type.
- Each SRFI's text, linked from [Scripting Language](../scripting.md#what-a-script-can-call), lists the procedures that SRFI adds.
- [Scripting Language](../scripting.md) covers HUME's keyword arguments, `[ ]` brackets, errors, and how code is split into files.
