# Files & Processes

Plugins are trusted code: they can read and write any file and run any program, with no sandboxed subset of the filesystem. For files, use the standard procedures (`open-input-file`, `file-exists?`, `delete-file`, and so on) and HUME's own (`read-file`, `write-file!`, `make-dir!`, `dir-entries`, `remove-dir!`, …), with `data-dir`, `runtime-dir` and `path-join` to find where things go (see [Filesystem & directories](../plugin-api.md#filesystem-directories)).

Before writing one of these yourself, check [Standard Library](../standard-library.md): its directory and git commands cover what plugins need most often (sorted subdirectory listing, git work-tree detection and repo-root resolution).

Install or overwrite files only under `(data-dir)`, unless you have a specific reason to go elsewhere: HUME expects a plugin's own data (installed grammars, downloaded servers, plugin state) there.

To run a program, pick the call by what you need from it:

| Need | Call |
|------|------|
| Its output right away, from something quick (`git rev-parse`) | `(run-capture! cmd args)` |
| Output the user watches, inside an `#:inline-output` command (an installer, a `git clone`) | `(run-inline-output! cmd args)` |
| Its result later, without making the user wait | `(spawn-async! cmd args callback)` |
| Lines that fill a picker as the program prints them | `picker-source-spawn!`, or `picker-command-source` for a picker that reruns it on every query (see [Streaming items](input.md#streaming-items) and [Live requery](input.md#live-requery-live-grep)) |

All four start the program in HUME's working directory unless given `#:cwd`, and look it up on the `PATH` HUME started with; `find-program` does the same lookup. They deny git a credential prompt, so a private repository fails instead of hanging HUME.

These four are the only way to run a program, and none of them writes to a program's input. A program `run-inline-output!` runs reads what the user types in the terminal; the others find their input already at its end.

`run-inline-output!` also takes `#:env`, a list of `("KEY" . "VALUE")` pairs added to the child's environment. It raises an error if the command exits non-zero, so wrap it in a handler if a failure is expected.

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

`spawn-async!` returns a job: `(cancel-async! job)` kills the command and discards its callback. That helps when a newer run supersedes an older one still running, such as a debounced action from a hook that fires on every keystroke. [Async & subprocesses](../plugin-api.md#async-subprocesses) has the result's keys and the output limits.
