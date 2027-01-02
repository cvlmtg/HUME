# core:lsp-install — Installing servers

How `commands.scm` installs a server, the checks around an install, and the commands and
hint that drive it. Install folders, receipts, the registration scan and the lock are in
[`architecture.md`](architecture.md); the records an install reads are in
[`catalogs.md`](catalogs.md).

## Installing a server

`lsp-install/install-server!` (`install.scm`) runs under the install lock. Installing over
an existing install is the repair and upgrade path too.

1. Run the blocker check, which includes the required tools, and raise its reason if
   something blocks the install.
2. Unregister the server, which shuts down any running client.
3. Create the new install folder.
4. Download, verify and unpack (`github`, `generic`), or run the kind's package manager
   (`npm`, `cargo`, `go`, `pip` in a venv, `gem`, `dotnet tool`), into that folder.
5. Write the receipt, then delete every other entry of `servers/<name>/`: the older
   install, and folders that stopped installs left. Each delete that fails is a warning,
   and the next install of that server tries again.
6. Log a `$PATH` notice if the seeded command also resolves there independently of the
   managed install.

A failure in step 3 or 4, or in writing the receipt, deletes the new folder, and
`servers/<name>/` when nothing else is in it, before the error is raised. A delete that
fails is logged with the folder's path, and the original error is raised either way.

The command registers the installed servers whether or not the install succeeded, so a kept
server starts again. When the install did not succeed and the server has a current install,
it logs that the installed version was kept.

### Reinstalling over a running client

A first install runs these steps from `:lsp-install` itself. A reinstall cannot: the
client has to stop before the install touches its files. When the server has a current
install, `:lsp-install`:

1. Unregisters it at once, with no blocker check.
2. Runs the steps on the next tick through `call!` to `lsp-install/install-server`, an
   `#:inline-output` script function. A timer runs outside `:lsp-install`'s own output screen,
   where running an installer would raise.

The install's own unregister step then runs again. A reinstall that the blocker check
stops has therefore already unregistered the server, and the scan that follows every
attempt registers the kept install again.

### Choosing the source

What an install needs is decided when the catalogs are generated, not at runtime
([Generation](catalogs.md#generation)). A server's `requirements/` file records, per
platform, the download's format and the tools the install needs on `$PATH`, so the blocker
check and the discovery hint read a small file and never load the server's `sources/` file
or the installers. The installer reads the same row for the download's format, and a pypi
installer for its interpreter. The extractor for a tar or zip download is
`stdlib/extract-archive!`'s choice, through the same `stdlib/find-extractor` lookup the
check uses, and a gz download is always decoded with `gzip`.

A download row in the server's `sources/` file is read once, for this platform. A github
row is `(target asset sha bin)`, with the url derived from the repo and version. A generic
row is `(target asset url sha bin)`.

- **Platforms.** A package-manager source with no `platforms` field installs everywhere.
- **Blockers.** One function is the single source for `:lsp-install`'s error,
  `:lsp-catalog`'s annotation and the discovery hint's gate. It checks, in order: an
  unsupported platform, no install source, a stub kind, no row for this platform (not
  supported on this platform, or no prebuilt asset for it), and a missing required tool.
- **Required tools.** `npm`, `cargo`, `golang`, `pypi`, `gem` and `nuget` kinds need
  `npm`, `cargo`, `go`, `python3` (`python` on Windows), `gem` and `dotnet` on `$PATH`. A
  download needs `curl` plus the unpack tools for its format. Each is checked before
  anything is downloaded, so the failure says which tool is missing.

### Verifying and unpacking

Hashing, unpacking and chmod run the platform's own tools through `run-capture!` and
`run-inline-output!` (`core:stdlib`'s `stdlib/verify-sha256!` and
`stdlib/extract-archive!`, then `unpack.scm`):

| Operation | macOS | Linux | Windows |
|---|---|---|---|
| sha256 | `shasum -a 256` | `sha256sum` | `certutil -hashfile … SHA256` |
| `.gz` decode | `gzip -d -f` | `gzip -d -f` | `gzip -d -f` (Git for Windows) |
| `.zip` extract | `unzip -o` | `unzip -o` | `tar -xf` |
| `.tar.*` extract | `tar -xf` | `tar -xf`, plus `xz`/`bzip2` for those suffixes | `tar -xf` |
| exec bit | `chmod 755` | `chmod 755` | none |

macOS and Windows `tar` decompress xz and bzip2 themselves. Linux `tar` shells out to the
compressor, so that tool is also required.

The archive is checked against the sha256 recorded in its `sources/` file before anything
is unpacked, and a mismatch fails the install. A gz asset is saved as its bin path plus
`.gz`, since `gzip -d` names the decoded file by cutting that suffix. After extraction the
bin path must exist, or the install fails. The check is `file-exists?`, which follows a
symlink and accepts a directory.

Before anything is chmod'd, every symlink in the extracted tree must resolve inside the
install folder (`first-path-outside`, in `stdlib/extract-archive!`). A dangling link is
judged by the path it points to, so it counts too. A link that points outside fails the
install, since a link left behind could later be written through.

The check runs once `unzip` or `tar` has finished, so it judges the links extraction left
in the tree. A write through a link during extraction is outside its reach; how the tool
handles link members governs that.

Every regular file in the extracted tree is then chmod'd, not just the bin path, because a
server's layout may ship a wrapper script or sibling helpers. The walk asks `symlink?` of
each entry before `dir?` and `file?`, which follow a link, so a symlink is neither recursed
into nor chmod'd.

### Toolchain installs

Every package manager starts through `lsp-install/run-tool!`, in the install folder, never
in HUME's working directory. A package manager reads settings from the folder it starts in,
and some run code from it: `python -m venv` imports a `venv.py` there, `cargo` runs the
toolchain a `rust-toolchain.toml` names, `dotnet` takes package sources from a
`nuget.config`. The working directory is often a project the user has only just opened.

After the package manager runs, the binary must exist under the kind's bin directory
(relative to the install folder), or the install fails. Every kind shares one check,
`lsp-install/managed-bin!`, which takes the bin directory and the suffix the expected file
gets on Windows:

| Kind | Bin directory | Windows suffix |
|---|---|---|
| npm | `node_modules/.bin` | `.cmd` |
| pip | `venv/bin` (`venv/Scripts` on Windows) | `.exe` |
| gem | `bin` | `.bat` |
| cargo, go, dotnet | `bin` | `.exe` |

On Windows npm and gem themselves are invoked as `npm.cmd` and `gem.cmd`, since a `.cmd`
or `.bat` program runs through `cmd.exe`.

The cargo path passes `--locked`, the closest analog to the sha256 pin that github assets
get: it builds with upstream's published `Cargo.lock`.

## Commands

### `:lsp-install`

Takes a seeded server name or a language. A name that is a seeded server installs that
server. Anything else is a language and installs its first server, and no argument means
the buffer's language. A name that is both a server and a language must be the first
server of that language, so the two readings agree.

Completion offers every server with an install source, including one that cannot be
installed here (`:lsp-install` then reports why), and every seeded language.

If the current install's receipt version already matches the seeded one, it logs "up to
date" and only runs the scan. Otherwise it installs under the lock, as under
[Installing a server](#installing-a-server), and then runs the scan outside the lock. A
failure in the scan therefore surfaces as a scan error instead of a failed install.

### `:lsp-uninstall`

Takes a user-typed server name straight into a path join, so it first validates it with
`safe-path-segment?`. `:lsp-install` needs no such check, since the catalog lookup
(`data-file`) rejects a name that is not a safe segment. An invalid name logs `'error`, as
any typed argument the command can't act on does, so a path-traversal attempt such as
`"../plugins"` stays in `:messages` (see the index's
[Log severity](../../README.md#log-severity)).

The command unregisters the server, then removes its directory. An orphan (on disk, with
no `registrations/` file) skips the unregister step. The removal is deferred with
`after! 0` so the unregister has shut down any running client before the lock is taken.

Its completion lists every server with a directory on disk, seeded or orphan, because the
on-disk check decides what there is to remove.

### `:lsp-catalog`

Shows one `stdlib/report-section` in `[lsp-catalog]`, with one line per seeded server
sorted by name: its name, its languages, and either `installed vX`,
`installed vX — update available (vY)`, the install blocker, or `not installed`.

### Discovery hint

`on-language-set` suggests running `:lsp-install`, once per language per session. It fires
when:

- the language's first server has no blocker,
- that server has no current install, and
- the language's server list (`lsp-language-servers`, which keeps only registered servers)
  is empty, so a server the user registered by hand suppresses it only when that list
  names the server.

The dedup marker is set whatever the outcome, so a language that fails any of those tests
is not re-evaluated. The hint logs `'info` (see the index's
[Log severity](../../README.md#log-severity)). It is a suggestion, so it goes at the next
key and leaves nothing to review in `:messages`. `:lsp-catalog` lists what can be installed.
