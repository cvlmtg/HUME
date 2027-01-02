# `grammars.scm`

Passive: registers the grammars installed on disk, no subprocess, no network. Installing a
grammar is `core:plum`'s job (`runtime/plugins/core/plum/grammars.scm`); `grammars.scm` only makes
installed ones take effect, so highlighting survives PLUM being absent from `init.scm`. It also
owns the install layout, which PLUM writes through the same functions. A script, PLUM included,
imports `(hume grammars)` by name before it calls them.

- **One directory per install.** `<data>/grammars/<name>/` (`grammar-dir`) holds the
  language's installs, each in a folder named by a number: a release archive unpacked as it
  is, `<name>.<ext>`, `queries/*.scm` (with the queries' `NOTICE`), `manifest.scm`, and
  `licenses/` (the grammar's license files, and where its source is), plus the empty
  `checked` marker PLUM writes once the grammar has loaded there.
  `%grammar-library-path`, `%grammar-query-path`, `%grammar-highlights-path`,
  `%grammar-manifest-path` and `%grammar-checked-path` name the parts of one install folder. `<data>/grammars/` doesn't
  exist until something is installed, so a fresh setup settles the whole question with one
  `dir?`.
- **The newest checked install is the grammar.** `grammar-installs` lists a language's
  install folders, oldest first, checked or not; PLUM names and deletes installs from it. A
  library, once loaded, stays loaded until HUME exits and cannot be replaced at its path, so
  PLUM never reuses or replaces an install folder: each install gets a new one, numbered
  after the others, and older ones are deleted when they can be. An entry that is not a number
  is not an install.
- **The marker is the existence proof.** `%grammar-installed-folder` is a language's current
  install: the newest install folder holding `checked`. PLUM moves a new install into its
  folder before loading it there (`runtime/plugins/core/plum/docs/grammars.md`'s "Grammar
  install pipeline"), so a folder whose grammar failed to load, or whose install was stopped,
  has no marker and is never the grammar, whatever its number. `mark-grammar-checked!`
  writes the marker. Nothing else about an install is checked here: its files were checked when it was
  installed, and a file lost since then is reported when the grammar loads. A data directory
  shared between platforms is not supported. `installed-grammar-folders` pairs each installed
  grammar of a language HUME knows with that folder, from one walk of `<data>/grammars/`, so
  startup and PLUM's list and cleanup agree on which grammars are in use and work out each
  install once.
- **The manifest names the symbol.** Startup reads each installed grammar's `manifest.scm`
  (`grammar-manifest`) for its C symbol. `grammars.scm` reads no language data file; the editor
  reads the data file of each grammar it registers afterwards (`languages.md`). `grammar-platform` (`<os>-<arch>`, from
  `platform-os` and `platform-arch`) is the platform string the release and its manifests use.
- **Registering opens nothing.** A grammar registered here has its library loaded and its
  queries compiled the first time a buffer of its language, or an embedded block naming it,
  needs it, so startup pays nothing for grammars a session never uses. A library or query file
  that fails to load is reported then, once, as a warning naming the grammar.
- **Two failure modes, two responses.** An installed grammar whose name is not a language
  (dropped by a HUME update) is an orphan: skipped without a message, and listed by
  `:plum-list-grammars`. An installed grammar of a language with no readable manifest is
  repairable, so it warns, naming `:plum-install-grammar`, and the other grammars still
  register.
- **`highlights.scm` is required, every other query file is optional.** The optional kinds come
  from `%grammar-optional-queries`, an association list of `(keyword . file-name)` pairs, one
  per kind the editor can compile, each keyword the one `register-grammar!` takes that file's
  path under. `register-installed-grammar!` registers `highlights.scm` plus each of those
  files present under `queries/`, so a new kind needs no change here. The archive's other query files (`tags.scm`, …) are not read.
- **`register-installed-grammar!` is the one registration.** Startup and PLUM's install both
  register through it, naming the install folder: startup the language's current install,
  PLUM the install it has just moved in and checked.
- **`check-grammar!` loads without registering.** It takes the same files from an install
  folder and raises when the grammar cannot load. PLUM checks a new install with it in the
  install's own folder, before marking it.
- **`%dir-entry-names` lists a directory.** The sorted names in a directory, none for a path
  that is not one, so a stray file in `<data>/grammars/` reads as empty.
