# Hygiene: What a Name Means Where a Macro Was Written

## The problem

A macro rewrites code, and a rewrite can capture names by accident. Take a
`swap!` macro that uses a temporary variable:

```scheme
(define-syntax swap!
  (syntax-rules ()
    ((_ a b) (let ((tmp a)) (set! a b) (set! b tmp)))))

(let ((tmp 1) (other 2))
  (swap! tmp other))
```

A rewrite that only pastes text gives `(let ((tmp tmp)) (set! tmp other) (set!
other tmp))`. The macro's `tmp` and the user's `tmp` have become one variable,
and the swap does nothing. The opposite accident exists too. If the user has a
local variable named `if` or `list`, a macro that inserted a call to the real
`list` would call the user's.

A hygienic macro system rules both out. A name a macro inserts means what it
meant where the macro was written, and a name the user wrote means what it meant
where the user wrote it. The two cannot collide, whatever they are called.

## Syntax objects instead of bare symbols

To keep the two apart, the expander does not work on bare symbols. It works on
syntax objects: the data the reader produced, or lists an expansion built
around it, with each identifier carrying what it needs to be told apart from
another identifier of the same name.

A subform the user wrote stays as the reader made it, with its source location
and its sharing intact, so an error in expanded code can still point at the
user's text. The structure an expansion builds, and the identifiers it inserts,
are kept apart from runtime data. An inserted identifier is never a Scheme value
that a running program could see.

## One lookup decides what a name denotes

Whenever the expander meets an identifier, whether it heads a list or stands as
an expression, one lookup answers what it denotes:

1. The innermost open scope that binds it: a local variable, or a macro defined
   locally.
2. Otherwise the binding in the environment the form is expanded in: a
   variable, a macro, a core form such as `if`, a piece of auxiliary syntax such
   as `else`, or nothing.

A list headed by a core form's keyword is that core form. One headed by a macro's
keyword is a use of that macro. Every other list is a procedure call. A core
form is therefore recognized only where its name is bound to it, and a program
that rebinds `if` as a variable gets a variable.

## Inserted identifiers

An identifier that a macro's expansion inserts means what its name meant where
the macro was specified. The expander first looks among the scopes open there,
then in the environment of the form that specified the macro. This is what makes
the `tmp` of `swap!` a different variable from the user's `tmp`, and the `list`
it calls the real one. A user's local `list` cannot change what the macro does.

An identifier inserted by one of the interpreter's own derived forms, such as
`let` or `and`, means what its name means in the standard environment. A derived
form keeps its meaning even in an environment where the user has redefined the
name it rewrites to.

A top-level definition whose name a macro inserts binds a variable that only
that expansion's identifiers reach, so it does not clash with a name the user
chose. The exception is a name that already denotes a variable of the form's
environment, or that an earlier part of the same form defines. The definition
then assigns that variable.

## Matching literals

A `syntax-rules` macro lists literals, such as `else` in a `cond`-like form,
that must appear in the use for a pattern to match. Two identifiers match as a
literal when they have the same binding, or when they have the same name and
neither has a binding. A user who rebinds `else` as a variable in some scope
therefore stops the macro from taking it as the keyword there, which is the
Scheme report's rule.
