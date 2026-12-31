# Trusted Folders

Opening a file is safe. Running a project's code is not, and several things HUME does for you can end up running it: a language server runs build scripts, git runs programs its repository's settings name, and a plugin can hand a link from the file to another program. So HUME does none of that for a folder until you say you trust it.

## What trust allows

While the file you are viewing, the one in the focused pane, is in a folder you haven't trusted:

- no language server starts for it;
- no plugin starts a program, so the git diff, the fuzzy file finder and opening a web link from the file don't work, and neither does installing a language server, a grammar, a theme or a plugin;
- no plugin creates, changes, renames or deletes a file, or saves a buffer for you;
- no plugin registers or restarts a language server, chooses a language's servers, changes a global option, such as the shell `|` runs, or moves the working directory. You still can, with `:set global`, `:cd` and, once a file in a trusted folder is in view, `:lsp-restart`.

The commands and hooks your own `init.scm` defines are held to the same rules.

Everything else works: moving, selecting, editing, saving with `:w`, syntax highlighting, and following a link to another file.

One rule doesn't depend on what you are viewing: a plugin never starts a program in an untrusted working directory (`:pwd`). Trust that directory, or move to a trusted one with `:cd`. Your home directory can't be trusted, so there `:cd` is the way.

In a buffer with no file, such as a scratch buffer or `[messages]`, everything works. So it does in the files of HUME's own config and data folders, and in the `:tutor` lesson. With `--config`, the folder of that file is HUME's own too, except the git repositories below it. A config file right in your home directory doesn't make your home directory HUME's own: HUME warns at startup, and the code beside the file follows the rules above.

## Trusting and untrusting

- `:trust` trusts the folder the warning named for the current file: its git repository, or outside one the folder its language server works in, which can be the working directory. A file with no language server gets its own folder. In a buffer with no file, it trusts the working directory's project.
- `:trust ~/notes` trusts `~/notes` and the folders below it.
- `:untrust` stops trusting the current file's project, or the folder you name, and every folder below it. A folder that is gone can still be named, by the path `:trusted-folders` lists.
- `:trusted-folders` lists the folders you have trusted. One trusted only until you quit is marked.

Every git repository is trusted on its own. Trusting a folder doesn't trust a repository below it, so one you clone into `~/dev` later asks for its own `:trust`, whatever you trusted above it. The same goes for a repository inside another, such as a submodule.

Inside a repository, trust the repository itself: `:trust` refuses one of its folders and names the repository.

`:trust` refuses your home directory and the folders above it, which hold everything you have: trusting one would trust every folder below it that is not a repository, your downloads folder included. Trust the folders inside it that you need. For the same reason no language server or git runs for a file right in your home directory: move it to a folder of its own.

To stop trusting a plain folder inside a trusted one, untrust the folder you trusted: `:untrust` on the inner one is an error that names it.

Each `:trust` and `:untrust` is logged as a warning naming the folder, so `:messages` keeps it.

Trust is about a folder, not about what it holds today: code that arrives later, with a `git pull` for example, is trusted too, and so is a folder without a repository that you unpack below a trusted one. Trust only the folders whose contents you would run yourself.

## How you find out

The first time you open a file that has a language server, or a file in a git repository with [`core:git-diff`](core-plugins/git-diff.md) loaded, a warning names the folder:

```
run :trust to let language servers and git run code from ~/dev/hume
```

When a plugin is refused something, the refusal is logged as a warning that names the plugin, what it tried and the folder:

```
core:markdown: spawn-async!: refused while a file in ~/dev/hume is in view: that folder is not trusted (:trust)
```

A program refused for the working directory names that directory instead:

```
alice/tool: run-capture!: refused: no program runs in ~/Downloads, which is not in a trusted folder (:trust)
```

The warning that names a folder shows once, until you restart. Each refusal is logged once, then HUME says nothing more about it until you restart or change what you trust. `:messages` has them all.

## Where trust is saved

The folders you trust are saved in the `trust` folder of [HUME's state directory](files-and-buffers.md#saved-undo-history), never in the project. A folder someone else could replace is trusted only until you quit: one that other users or its group can write to, one that belongs to another user, or one below such a folder, as in `/tmp`. `:trust` names the folder that caused it. To keep the answer, take the group's write permission off that folder with `chmod g-w`.

If you trust or untrust a folder in another HUME, this one follows when its window gets the focus back.
