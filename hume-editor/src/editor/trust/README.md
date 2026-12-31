# Folder trust

A project can name programs to run: a build script, a git filter. HUME starts none of them, and
changes no file for a script, until the user trusts the project's folder. [`docs/learning/folder-trust.md`](../../../../docs/learning/folder-trust.md) explains
the idea. This page maps it to the code.

Two questions are asked, and each has one place that answers it:

1. **May code run from this folder?** `EditorState::untrusted_around` (`judge.rs`) answers with
   the folder to trust, or none.
2. **May the code running reach outside the editor?** `Standing::outside` and
   `Standing::program_in` (`hume-scripting/src/run_state/permits.rs`) answer from what restricted
   the run when it started.

## Files here

| File | Holds |
|---|---|
| `../trust.rs` | `FolderTrust`, one value of each part below, and `:trust`, `:untrust`, `:trusted-folders` |
| `answers.rs` | what the user trusts: saved in the state directory, or for this session |
| `judge.rs` | which folder's answer counts for a place, HUME's own folders, and the verdicts kept |
| `notices.rs` | which buffers wait for an answer, and what the user was told |

`Dirs::code_at` (`hume-platform/src/dirs.rs`) decides whether a place holds HUME's own code, for
the judge and for a script's `load`. `Reach` (`hume-platform/src/path/reach.rs`) lists the folders
that are one author's code with a place.

## Who is asking

| Type | Says | Made by |
|---|---|---|
| `UntrustedFolder` | the folder that restricts something | the judge |
| `Standing` | whether some script code is restricted, and by which folder | a script run, from the file in view as it starts, or from the code that scheduled it |
| `Asker` (`../asker.rs`) | the user, or a script with its `Standing` | the places a request enters the editor. It goes with the command through prompts, `.` and parked writes |
| `Outside` (`hume-scripting/src/outside.rs`) | the standing of the code running now, for the interpreter's own file procedures and `load`, which get no run context. It also words and logs every refusal | `SessionHost`, each time a frame of code opens or closes |

## The proofs

Each is made only by its check, so what takes one cannot run without it.

| Proof | Lets | Made by | Taken by |
|---|---|---|---|
| `TrustedRoot` | a language server start at a root | `EditorState::trusted_root` | the start of a server instance |
| `OutsidePermit` | a script's own call change a file, or change what decides a later program or file: the working directory, a global option, a grammar, a server registration | `RunState::permit_outside` | its own methods, host methods, queued effects |
| `ProgramSite` | a script's own call start a program in one directory | `RunState::permit_program` | its own methods, host methods |
| `FileChange` | a standard file procedure change a file | `permit_file_change` (`hume-scheme/src/host.rs`) | its own methods |
| `FilePermit` | a command save a buffer | `Asker::file_permit` | `park_write` and the writes below it |
| `ProgramDir` | a command start a program in the working directory | `EditorState::program_dir` | `start_pipe_run` |

The last two are apart from the script proofs because the user's own key gets them too, and
`hume-scripting` must not be able to speak for the user.

## Adding something that reaches outside

- **A native**: take the proof from `permit_outside` or `permit_program` and call its method. Add
  the native to `hume-scripting/src/scheme_host/tests/gates/list.rs`: the tests beside it fail until it
  is listed.
- **A native that decides a program or a file of a later run**: take an `OutsidePermit` in its host
  method, or carry one in the effect it queues.
- **A command**: register it with `ecmd_pane_outside` (it saves) or `ecmd_program_text` (it starts a
  program). Its body is handed the proof.

`arch-lints/tests/outside_reach.rs` rejects a raw file change or program start outside the files its
`HOMES` lists, and the user's `Asker` outside the places input becomes a command.
