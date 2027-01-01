# Trusted Folders

Opening a file is safe. Running a project's code is not, and several things HUME does for you can end up running it: a language server runs build scripts, git runs the programs named in a repository's settings, and a plugin can hand a link from the file to another program. So HUME does none of that for a folder until you say you trust it.

## What trust allows

While the file you are viewing, the one in the focused pane, is in a folder you haven't trusted:

- no language server starts for it;
- no plugin starts a program, so the git diff, the fuzzy file finder and opening a web link or a picture from the file don't work, and neither does installing a language server, a grammar, a theme or a plugin;
- no plugin creates, changes, renames or deletes a file, or saves a buffer for you;
- no plugin registers or restarts a language server, chooses a language's servers, changes a global option, such as the shell `|` runs, or moves the working directory.

You can still change a global option with `:set global`, move the working directory with `:cd` and, once a file in a trusted folder is in view, restart a language server with `:lsp-restart`.

These limits also apply to the commands and hooks your `init.scm` defines.

Everything else works: moving, selecting, editing, saving with `:w`, syntax highlighting, and following a link to another file.

One rule applies whatever you are viewing: a plugin never starts a program in an untrusted working directory (`:pwd`). Trust that directory, or move to a trusted one with `:cd`. Your home directory can't be trusted, so from there `:cd` is the only way.

Everything also works in a buffer with no file, such as a scratch buffer or `[messages]`, in the files of HUME's own config and data folders, and in the `:tutor` lesson.

A file you open through a link counts as being in the folder the link leads to. If your `init.scm` or a plugin is a link into a repository, such as your dotfiles, HUME still loads it, but run `:trust` in that repository to have everything work while you edit it.

With `--config`, the folder that holds the config file counts as HUME's too, except the git repositories below it. A config file directly in your home directory doesn't make your home directory HUME's. HUME warns at startup, and the code beside the file follows the rules above.

## Trusting and untrusting

- `:trust` trusts the folder the warning showed for the current file. That is the file's git repository. Outside a repository, it is the folder the file's language server works in, which can be the working directory, or the file's own folder when it has no language server. In a buffer with no file, `:trust` trusts the working directory's project.
- `:trust ~/notes` trusts `~/notes` and the folders below it.
- `:untrust` stops trusting the current file's project, or the folder you name, and every folder below it. To untrust a folder that no longer exists, give the path `:trusted-folders` shows for it.
- `:trusted-folders` lists the folders you have trusted and marks those trusted only until you quit.

Every git repository is trusted separately. Trusting a folder doesn't trust a repository below it, so a repository you clone into `~/dev` later needs its own `:trust`, even when `~/dev` is trusted. The same goes for a repository inside another, such as a submodule.

Inside a repository, trust the whole repository. `:trust` refuses a folder inside it and tells you which repository to trust.

`:trust` refuses your home directory and the folders above it. Trusting one of them would trust every folder below it that is not a repository, your downloads folder included. Trust the folders inside it that you need. For the same reason, no language server or git runs for a file directly in your home directory, so move such a file to a folder of its own.

To stop trusting a plain folder inside a trusted one, untrust the folder you trusted. `:untrust` on the inner folder is an error that tells you which folder that is.

Each `:trust` and `:untrust` is logged as a warning with the folder's path, so `:messages` keeps a record.

Trust covers a folder, not what it holds today. Code that arrives later, with a `git pull` for example, is trusted too, and so is a folder without a repository that you unpack below a trusted one. Trust only the folders whose contents you would run yourself.

## How you find out

The first time you open a file that has a language server, or a file in a git repository with [`core:git-diff`](core-plugins/git-diff.md) loaded, a warning tells you which folder to trust:

```
run :trust to let language servers and git run code from ~/dev/hume
```

When a plugin is refused something, a warning is logged that shows the plugin, what it tried and the folder:

```
core:stdlib: spawn-async!: refused while a file in ~/dev/hume is in view: that folder is not trusted (:trust)
```

When a program is refused because of the working directory, the warning shows that directory instead:

```
alice/tool: run-capture!: refused: no program runs in ~/Downloads, which is not in a trusted folder (:trust)
```

The warning about a folder shows once, until you restart. Each refusal is logged once, and HUME says nothing more about it until you restart or change what you trust. `:messages` has them all.

## Where trust is saved

The folders you trust are saved in the `trust` folder of [HUME's state directory](files-and-buffers.md#saved-undo-history), never in the project.

A folder someone else could replace is trusted only until you quit. That is a folder other users or its group can write to, a folder that belongs to another user, or any folder below one of those, as in `/tmp`. `:trust` tells you which folder caused it. To have the trust saved, take the group's write permission off that folder with `chmod g-w`.

If you trust or untrust a folder in another running HUME, this one picks up the change when its window gets the focus back.
