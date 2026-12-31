# Files & Processes

Plugins are trusted code: they can read and write any file and run any program, with no sandboxed subset of the filesystem.

## Files

For files, use the standard procedures (`open-input-file`, `file-exists?`, `delete-file`, and so on) and HUME's own (`read-file`, `write-file!`, `make-dir!`, `dir-entries`, `remove-dir!`, …):

- `(read-file path)` returns a file's whole text, and `(write-file! path text)` creates the file or replaces its content.
- `(make-dir! dir)` creates a directory and its missing parents.
- `(data-dir)` is HUME's data directory and `(runtime-dir)` its runtime directory (see [File locations](../configuration.md#file-locations)).
- `(path-join seg ...)` joins path segments with the operating system's separator.

Install or overwrite files only under `(data-dir)`, unless you have a specific reason to go elsewhere: HUME expects a plugin's own data (installed grammars, downloaded servers, plugin state) there. This keeps a plugin's notes in a folder of its own:

```scheme
(define (notes-dir) (path-join (data-dir) "my-plugin"))
(define (notes-file) (path-join (notes-dir) "notes.txt"))

(define (read-notes)
  (if (file-exists? (notes-file))
      (read-file (notes-file))
      ""))

(define (write-notes! text)
  (make-dir! (notes-dir))
  (write-file! (notes-file) text))
```

A file that can't be read or written raises an error (see [Errors](../scripting.md#errors)). [Filesystem & directories](../reference/plugin-api/files-and-processes.md#filesystem-directories) lists every call.

Before writing a helper of your own, check [Standard Library](../reference/standard-library.md): its directory and git commands cover what plugins need most often (sorted subdirectory listing, git work-tree detection and repo-root resolution).

## Running programs

To run a program, pick the call by what you need from it:

| Need | Call |
|------|------|
| Its output right away, from something quick (`git rev-parse`) | `(run-capture! cmd args)` |
| Output the user watches, inside an `#:inline-output` command (an installer, a `git clone`) | `(run-inline-output! cmd args)` |
| Its result later, without making the user wait | `(spawn-async! cmd args callback)` |
| Lines that fill a picker as the program prints them | `picker-source-spawn!`, or `picker-command-source` for a picker that reruns it on every query (see [Streaming items](input.md#streaming-items) and [Live requery](input.md#live-requery-live-grep)) |

All four start the program in HUME's working directory unless given `#:cwd`, and look it up on the `PATH` HUME started with; `find-program` does the same lookup. They deny git a credential prompt, so a private repository fails instead of hanging HUME.

Apart from a language server registered with [`register-lsp-server!`](../reference/lsp-api.md), these four are the only way to run a program, and none of them writes to a program's input. A program `run-inline-output!` runs reads what the user types in the terminal; the others get an empty input.

`run-inline-output!` also takes `#:env`, a list of `("KEY" . "VALUE")` pairs added to the child's environment. It raises an error if the command exits non-zero, so wrap it in a handler if a failure is expected.

`run-capture!` returns a hashmap of the program's result:

- `'exit`: its exit code, or `#f` when it couldn't start or a signal killed it. Compare it with `equal?`.
- `'stdout`: its output, as a string.
- `'stderr`: its error output.

```scheme
(define (current-branch dir)
  (let ((result (run-capture! "git" '("rev-parse" "--abbrev-ref" "HEAD")
                              #:cwd dir)))
    (and (equal? (hashmap-ref result 'exit) 0)
         (string-trim-both (hashmap-ref result 'stdout)))))
```

`run-capture!` blocks the whole editor until the command finishes: fine for something instant, not for anything that might take a moment while the user keeps typing. For that, run it in the background with `spawn-async!`. It returns at once and calls `callback` once the command has finished, with the same result hashmap `run-capture!` returns. Here `use-the-output` and `report-the-failure` stand for procedures of your own:

```scheme
(spawn-async! "git" (list "show" (string-append ref ":" path))
  (lambda (result)
    (if (equal? (hashmap-ref result 'exit) 0)
        (use-the-output (hashmap-ref result 'stdout))
        (report-the-failure (hashmap-ref result 'stderr))))
  #:cwd repo-root)
```

A command that fails to start or exits non-zero still calls `callback` instead of raising, so there's one place to handle the outcome.

`spawn-async!` returns a job: `(cancel-async! job)` kills the command and discards its callback. That helps when a newer run supersedes an older one still running, such as a debounced action from a hook that fires on every keystroke. [Async & subprocesses](../reference/plugin-api/files-and-processes.md#async-subprocesses) has the result's keys and the output limits.

## Untrusted folders

A user decides which folders HUME may run code from: see [Trusted Folders](../trusted-folders.md). HUME enforces it for you, in two rules.

**While the file in view is in an untrusted folder**, the code of a command, a hook or a callback can't reach outside the editor:

- no program starts;
- no file is created, written, renamed or deleted, by a HUME call or a standard one such as `open-output-file`;
- `call!` and `run-command-as-key!` refuse the commands that save a buffer, and `run-command-as-key!` refuses `pipe`. `repeat-last-action` still repeats an edit, and is refused a pipe it would repeat;
- `register-lsp-server!`, `set-language-servers!`, `set-default-language-servers!`, `lsp-restart!`, `set-option!`, `configure-statusline!` and `set-cwd!` raise: a server's command, a language's servers, a global option such as `shell` and the working directory decide what a later program is and where it starts. `set-buffer-option!`, `lsp-stop!` and `unregister-lsp-server!` still work;
- `register-grammar!`, `register-installed-grammar!` and `check-grammar!` raise: loading a grammar runs its library's code;
- `load` takes only files under HUME's own config, data and runtime folders.

The file in view is the one in the focused pane. A file shown in another pane restricts only the code that runs for it: the same holds when the code runs for another buffer whose file is in an untrusted folder, as a hook does for a file opened without being shown. Work you schedule while restricted, with `after!` for example, stays restricted when it runs, whatever file is in view by then, until the user trusts that folder.

**A program never starts in an untrusted working directory**, whatever is in view. A program runs in HUME's working directory unless you pass `#:cwd`, and that directory is often untrusted: the user's home, or a project just cloned. Run a program that has nothing to do with the project in your plugin's own folder:

```scheme
(spawn-async! "curl" (list "-fsSL" "-o" dest "--" url) on-done #:cwd (plugin-dir))
```

Pass every path as an absolute one when you do, since a relative one is taken from the program's directory.

The rule covers `pipe` too when your code runs it with `run-command-as-key!`, and a pipe that `repeat-last-action` repeats for your code: they start in HUME's working directory, so they are refused when it is untrusted. The user's own `|` and `.` are not.

`init.scm` and the top level of a plugin's files are setup code, and so is every command and function they call while they load: the first rule doesn't apply to them, the second does.

HUME logs each refusal itself, as a warning naming your plugin, so catching the error doesn't hide it. To show nothing instead, ask before you try:

```scheme
(let ([dir (path-parent (buffer-path buffer))])
  (when (trust-program? dir)
    (spawn-async! "git" args on-done #:cwd dir)))
```

`(trust-program? dir)` answers for both rules, as a program started in `dir` would be let or refused. Each rule has its own question too. `(trust-code?)` is the first: it is `#f` while your code can't reach outside the editor, even for a buffer in a trusted folder, as when a hook runs for it while another file is in view. `(trust-folder? path)` is the second.

`trust-ask!` tells the user a buffer's repository is waiting for `:trust`, and the `on-trust-changed` hook runs when they trust or untrust a folder.

A text taken from a file in an untrusted folder is still untrusted when you pass it on. HUME can't follow it, so check it yourself before it becomes an argument of a program, a path you write to, or code.
