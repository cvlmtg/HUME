# Folder Trust: What May Run for a File You Only Opened

## The problem

Opening a file to read it should be safe. An editor does much more than
read, though, and several of the things it does on a file's behalf end up
running code the file's folder supplies:

- a language server runs its project's build scripts;
- `git` runs the programs listed in a repository's configuration;
- a plugin takes a piece of the text, a link for example, and hands it to
  another program.

None of these is a bug in the server, in git or in the plugin. Each does
what it was built to do, with input chosen by whoever wrote the folder's
content. This is the *confused deputy* problem: code with the user's full
powers, steered by data the user never vouched for.

HUME's plugins are full-trust code. A plugin can read and write any file
and start any program, and nothing sandboxes it. So the question folder
trust answers is not "can this plugin be trusted?". It is "may this
folder's content steer the code I already trust?".

## Two separate questions

The design splits into two questions that are answered in different places:

1. **Is this folder trusted?** A fact about a path, which the user decides.
2. **What is this code running for?** A fact about one run of a script,
   which the editor works out each time a run starts.

A language server needs only the first. A script needs both.

## Trust is an answer about a path

The user trusts a folder, and that covers the folders below it, down to a
git repository. Looking a folder up means walking from it toward the
filesystem root and stopping at the first trusted folder, or at the root
of the repository the folder is in:

```rust
fn covering(folder) -> Option<Folder> {
    let mut at = Some(resolve_symlinks(folder));
    while let Some(folder) = at {
        if has_answer(folder) {
            return Some(folder);
        }
        if is_repository_root(folder) {
            return None;
        }
        at = folder.parent();
    }
    None
}
```

Several decisions hide in those few lines and around them.

**Symlinks are resolved first.** Trust belongs to the place the content
really is, so a link inside a trusted folder does not lend its trust to
what it points at.

**The answer is never stored in the folder.** If it were, the folder's
content could answer for itself. Answers live in HUME's own state
directory, one small file per trusted folder, at a path that mirrors the
folder's own. A lookup is then a handful of file checks on the way up, and
untrusting a folder with everything below it is one directory removal.

**An answer that cannot be read is an error, not a "no".** A "no" would
let the walk carry on and find the trust of a folder higher up. The lookup
stops instead, reports the damaged answer, and the folder counts as
untrusted. When in doubt, the result is the restrictive one.

**Trust is about the path, not about today's content.** Code that arrives
later, with a `git pull` for instance, is trusted too. Tracking content
would mean asking again on every change, and a question asked that often
gets answered without thought.

**A shared folder is trusted only until HUME quits.** Where other users
can write, as in a system temp directory, someone else could later put a
different folder at the same path, because whoever can write to a folder
can move what is in it aside. A saved answer would then cover content the
user never saw, so the answer is kept in memory only. A folder is shared
when any folder on the way to it can be written by its group or by every
user, or belongs to another user.

**Trust stops at a repository.** A repository is one author's code, and a
folder of repositories is many authors'. Trusting `~/dev` to cover every
project in it also covers the one cloned there next month, from an author
the user never thought about. So an answer above a repository does not
reach into it, and each repository is trusted on its own root. That holds
for a repository inside another one too. Inside one repository the
earlier rule still applies: what a `git pull` brings is trusted.

**The widest folders take no answer.** The home directory and every
folder above it hold all the user has, downloads included. Trusting one
is refused, and the user trusts the folders inside it instead.

**A plain folder is trusted whole.** Apart from the repositories below
it, there is no way to trust a folder and exclude a folder inside it.
Untrusting an inner folder is an error that points to the outer folder.

**Only a typed command grants trust.** The editor never asks with a
yes-or-no key at a prompt. A key meant for the buffer, typed a moment too
early or replayed by a macro, could then trust a folder. A warning shows
the folder and the command, and the user types it.

### The project around a file

Two refinements decide which folder a question is really about.

The folder proposed to the user is the git repository the file is in, so
that servers and git share one answer. The exception is a repository that
holds the user's home directory (dotfiles kept in git). It is not
proposed, since trusting it would trust everything the user has.

Code may run from a folder only when both that folder and the repository
around it are trusted, because the repository's configuration applies to
every folder inside it.

HUME's own folders always count as trusted: its configuration, data and
runtime directories hold the code it runs anyway. Here a link does lend
its trust: a plugin linked into the data directory runs like any other, so
its folder counts as HUME's own when it is reached through that link.

## The editor enforces it, not the plugin

The obvious design gives plugins a question to ask, "is this folder
trusted?", and expects each one to ask before it starts a program. That
design fails open. A plugin that forgets the check works perfectly in
every test its author runs, and is unsafe for every user.

So the check lives in the operations themselves. Every operation that
reaches outside the editor asks the current run whether it may:

```rust
fn start_program(run, program, cwd) -> Result<Job, Refusal> {
    let site = run.may_start_program_in(cwd)?;
    site.spawn(program)
}
```

A plugin cannot forget a check it never had to write. The question plugins
can still ask is there for manners only: a plugin that asks first can show
nothing at all instead of triggering a refusal.

The editor's own operations could forget the check just as a plugin could,
so the same idea is applied one level down. The check answers with a
value, and starting a program or changing a file is something only that
value can do. An operation that skips the check has nothing to call: it
does not compile.

A script can also ask the editor to run one of the editor's commands, and
two of them save a file or run a shell command. Such a command runs for
whoever asked: the user, who pressed a key, or a script, with whatever
restricts it. So every command is dispatched with *who asked*, and that
stays with everything the command leaves for later, such as a prompt to
answer or a change to repeat. The command gets its value from who asked,
not from where it happens to run, which is why a restricted script cannot
save a buffer by asking the editor to press the key for it.

The same gate covers the Scheme language's standard file procedures, not
only HUME's. The interpreter asks its host before it opens a file for
writing or deletes one, so no standard procedure goes around it.

## What restricts a run

A run is *restricted* when it starts while either of these is in an
untrusted folder:

- the file in view, in the focused pane;
- the file the run is about, when that is another one: a hook that fires
  for a file opened in the background, for example.

The restriction is fixed when the run starts. A script that moves focus
to a trusted file halfway through is as restricted as it was before. A
buffer with no file restricts nothing.

A restricted run cannot:

- start a program;
- create, write, rename or delete a file;
- run a command that saves a buffer or pipes text through a shell;
- load code from outside HUME's own folders;
- change what decides a later program or where it starts: a global
  option such as the shell, the working directory, a language server's
  command, a grammar to load.

Everything else inside the editor still works: reading and editing text,
moving selections, drawing decorations, setting an option of one buffer.

### Why "the file in view"?

The precise rule would be "data from an untrusted file may not reach a
program". Enforcing that means following every string through every
procedure, which the editor cannot do. "The file in view" is the
approximation: the text a command is most likely reading is the text in
front of the user, or the text of the file its event is about.

The approximation has known gaps:

- Text copied out of an untrusted file and kept in a variable can be used
  by a later run while a trusted file is in view, and nothing notices.
- With several panes open only the focused pane counts, so a command that
  goes through every pane reads an untrusted file in another pane
  unrestricted.

A plugin that passes file text to a program still has to check that text.

### Setup code is exempt

`init.scm` and the top level of a plugin's files set the editor up. They
run the same whatever file is in view, and the restriction above does not
apply to them. Without that exemption, starting HUME on a file in an
untrusted folder would abort the user's whole configuration at its first
write. The restriction applies to what setup code leaves behind: the
commands, hooks and callbacks that run later.

## The working directory rule

One rule ignores what is in view: no program starts with its working
directory in an untrusted folder. It applies to setup code too.

Many programs take orders from the directory they start in. A build tool
reads a file there that names the toolchain to run, a language runtime
imports a module from there in place of its own, a package manager reads
a configuration file there. The program's arguments can be entirely
harmless and the folder still decides what runs.

A plugin whose program has nothing to do with the project, a download
for instance, starts it in the plugin's own folder instead.

## Scheduled work carries its restriction

A restriction that ended with the run would be trivial to escape: set a
timer for a few milliseconds and do the work then. So work a restricted
run hands over to finish later is marked with the folder that restricted
it, and is restricted by that folder when it runs, whatever is in view by
then.

```rust
struct Callback {
    procedure: Procedure,
    restricted_by: Option<UntrustedFolder>,
}
```

Two kinds of callback are told apart:

- **Work to finish later** (a timer, the result of a program, the answer
  to a prompt) belongs to the run that scheduled it and inherits that
  run's restriction.
- **A standing registration** (a hook, a completion source) belongs to no
  single run. Only setup code registers one, and setup code is never
  restricted, so the registration carries no mark. It is judged afresh
  each time it is called, by what is in view then.

The mark only ever adds a restriction. Work scheduled while a trusted
file was in view is still restricted if an untrusted one is in view when
it runs.

A script can also ask for a command to run as if a key had been pressed.
That request carries the mark as well, so a restricted script cannot
borrow the keyboard's freedom.

## Refusals are logged by the editor

A refused operation raises an error in the script, and a script can catch
an error. If that were all, a plugin could swallow the refusal and the
user would see a feature do nothing, with no reason given.

So the editor writes the log line as it refuses: which plugin, which
operation, which folder, and the command that grants trust. Each distinct
line is logged once, so a hook that is refused on every keystroke does not
flood the log, and the set is cleared when the user changes what they
trust.

There is no marker in the statusline and no prompt per folder. The first
warning says what to type, and the log keeps it.

## Language servers

Servers are started by the editor, not by a script, and the rule for them
is enforced by a type. Starting a server requires a *trusted root*, and
the only way to get one is from the trust check:

```rust
struct TrustedRoot(Path);   // only the trust check builds one

fn check_trust(root, file_folder) -> Option<TrustedRoot> { … }
fn start_server(server, root: TrustedRoot) { … }
```

Code that wants to start a server at an unchecked path does not compile.
Both the workspace root and the file's folder must be trusted, since the
two can differ.

When the check fails, the buffer is recorded as waiting for an answer
about that folder. When the user trusts or untrusts something, the editor
recomputes which servers every buffer should have, starting and stopping
them, and a hook tells plugins the answer changed so they can refresh what
they show.

## What this is not

Folder trust is not a sandbox. It keeps a file's content from steering a
well-meaning plugin, and it does not contain a plugin written to do harm:
such a plugin can do its damage in setup code, where nothing is
restricted. Installing a plugin is still a decision to run its author's
code with the user's powers.
