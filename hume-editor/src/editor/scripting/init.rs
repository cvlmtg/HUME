//! Starting the scripting host and evaluating the runtime files and
//! `init.scm`.

use std::path::{Path, PathBuf};

use hume_core::{BufferId, Severity};
use hume_scripting::Effect;

use crate::cli::ConfigSource;
use crate::editor::reload::{ExplicitLanguage, ReloadSnapshot};
use crate::editor::{Editor, host_impl::EditorHostImpl};

use super::{ConfigRead, NO_CONFIG_DIR};

impl Editor {
    /// [`Self::apply_script_result`] for an init-mode eval of `host`, which
    /// is not yet installed in `self.scripting`, so the funnel's own flush
    /// cannot reach it. Its queued messages are reported first, so an eval's
    /// log lines land ahead of its own error.
    fn apply_init_result(
        &mut self,
        host: &mut hume_scripting::SchemeHost,
        result: Result<Vec<Effect>, hume_scripting::EvalError>,
    ) {
        self.report_script_messages(host.take_pending_messages());
        self.apply_script_result(result);
    }

    /// [`Self::load_config`] on `config`, then [`Self::attach_scripting`]
    /// with its host.
    ///
    /// `typed_reload_config` calls it on every `:reload-config`, with the
    /// config it read before the reset and the `ReloadSnapshot`
    /// `reset_config_state` just produced. `Editor::start` calls the two
    /// halves itself, with `snapshot` at its `Default`, to finish the startup
    /// buffer between them.
    pub(in crate::editor) fn init_scripting(
        &mut self,
        config: ConfigRead,
        snapshot: &mut ReloadSnapshot,
    ) {
        let host = self.load_config(config);
        self.attach_scripting(host, snapshot);
    }

    /// A new scripting host with the runtime files evaluated, then `config`
    /// unless it holds no `init.scm` to run, each evaluation's effects
    /// applied. Any error from `init.scm` is reported as `Severity::Error`
    /// and shown in the statusline.
    pub(in crate::editor) fn load_config(
        &mut self,
        config: ConfigRead,
    ) -> hume_scripting::SchemeHost {
        let mut host = hume_scripting::SchemeHost::new(
            self.state.clock.clone(),
            &self.state.dirs,
            &self.state.library_wait,
        );
        // Trace the resolved directories so they're visible in `:messages`.
        // A missing runtime dir is a warning because `core:*` plugins need it.
        match self.state.dirs.runtime.as_deref() {
            Some(rt) => self.report(
                Severity::Trace,
                format!("scripting: runtime dir = {}", rt.display()),
            ),
            None => self.report(
                Severity::Warning,
                "scripting: no runtime directory found; set HUME_RUNTIME to fix",
            ),
        }
        match self.state.dirs.data.as_deref() {
            Some(d) => self.report(
                Severity::Trace,
                format!("scripting: data dir = {}", d.display()),
            ),
            None => self.report(
                Severity::Warning,
                "scripting: no data directory: HOME/APPDATA unset; user plugins unavailable",
            ),
        }
        // The runtime files load before init.scm, so the names their
        // libraries export are imported where init.scm and the plugins run,
        // the languages are defined and the installed grammars registered.
        // Each is a silent no-op when the runtime dir or the file itself is
        // missing (optional layers); a file that exists but fails to
        // parse or evaluate is an error reported separately.
        //
        // Each evaluation gets a fresh EditorHostImpl over `state` + `view`.
        for file in hume_scripting::runtime_files() {
            self.eval_runtime_file(&mut host, file);
        }
        // `Skipped` (`--no-config`) and `NoConfigDir` both mean there's no
        // `init.scm` to evaluate, so every plugin it would otherwise
        // `load-plugin!` is skipped for free. The runtime scheme above
        // always loads regardless, it's HUME's own, not the user's. `Skipped`
        // is what the user asked for (no warning); `NoConfigDir` means
        // there's no meaningful place to look (warned).
        match config {
            ConfigRead::Skipped => {}
            ConfigRead::NoConfigDir => {
                self.report(
                    Severity::Warning,
                    format!("scripting: {NO_CONFIG_DIR}; init.scm skipped"),
                );
            }
            // A startup goes on without its config. `:reload-config` refuses
            // this read before it resets, so it never gets here.
            ConfigRead::Unreadable(message) => {
                self.apply_init_result(&mut host, Err(message.into()));
            }
            ConfigRead::File { path, source } => {
                self.report(
                    Severity::Trace,
                    format!("scripting: config file = {}", path.display()),
                );
                let init_budget = self.state.settings.script_init_budget_ms as u64;
                let evaluated = {
                    let mut ih = EditorHostImpl::init(
                        &mut self.state,
                        &mut self.view,
                        self.tui.clone(),
                        self.kitty_enabled,
                    );
                    host.eval_init(&path, source.as_deref(), init_budget, &mut ih)
                };
                self.apply_init_result(&mut host, evaluated);
            }
        }
        crate::editor::settings::ops::apply_pending_theme(&mut self.state, &mut self.view);
        host
    }

    /// Install `host` as the session's scripting host, then detect and
    /// announce the languages of the buffers waiting for it, lint the
    /// config, and detect every open buffer's language again, restoring the
    /// explicit languages `snapshot` holds.
    pub(in crate::editor) fn attach_scripting(
        &mut self,
        host: hume_scripting::SchemeHost,
        snapshot: &mut ReloadSnapshot,
    ) {
        let declared_languages = host.entries_with_languages();
        self.scripting = Some(host);
        // Every language is registered by now, so the startup buffer and
        // the buffers init.scm opened announce `on-language-set` before
        // `on-buffer-open`, like any other open.
        self.detect_pending_languages();
        // Post-init lint: warn on keymap leaves that target a name a key
        // binding can't actually reach. Lazy stubs are registered live as
        // each declare-plugin! call runs during init.scm eval, so they
        // already count as valid mappable commands by this point.
        // Built-in keymaps only reference registered built-ins, so any
        // warnings here come from user bind-key! calls to typos, undeclared
        // commands, or a typed-only command's name (`:`-only, never
        // key-bindable; see `registry/mod.rs`'s module doc).
        {
            let config = &self.state.config;
            for name in config.keymap.unknown_command_names(&config.registry) {
                self.report_unbound_key_command(&name);
            }
        }
        // Post-init lint: warn on a #:languages name that is not in the final
        // LanguageRegistry.  Runs after the message flush above so both
        // languages.scm and init.scm's own define-language! calls are visible.
        // Uses defined_id() (identity or grammar registered), not has_grammar()
        // (grammar attached): a #:languages name is valid for any defined
        // language, grammar or not.  Not a hard error: language sets are
        // open/dynamic (a future define-language! + reload may make the name
        // valid), but until then the entry neither activates on nor acts in
        // a buffer of that name.
        for (plugin, langs) in &declared_languages {
            // "*" is the any-language wildcard (manifest.scm can't enumerate every
            // language it might ever support), not a language identity to look up.
            for lang in langs.iter().filter(|lang| *lang != "*") {
                if self.state.config.languages.defined_id(lang).is_none() {
                    self.report(
                        Severity::Warning,
                        format!(
                            "plugin '{plugin}' declares unknown language '{lang}' in \
                             #:languages: typo, or missing (define-language!)?"
                        ),
                    );
                }
            }
        }
        // Re-detect language for every open buffer (a `:reload-config`
        // cleared every buffer's language in `reset_config_state`; a buffer
        // the drain above detected detects the same language again, which
        // changes nothing).
        // A buffer with an explicit assertion, restored from `snapshot`
        // (this is a `:reload-config`) or made by a lazy plugin that the
        // drain above or an earlier iteration activated, keeps it:
        // detection leaves an asserted language as it is. Restoring the
        // snapshot *inside* this loop, rather than as a second
        // detect-then-correct pass afterward, avoids firing language
        // hooks for the buffer's *detected* language before its real,
        // explicit one goes back.
        let explicit_restore: rustc_hash::FxHashMap<BufferId, ExplicitLanguage> =
            snapshot.take_explicit_languages().into_iter().collect();
        let open_bids: Vec<_> = self.state.buffers.iter().map(|(id, _)| id).collect();
        for bid in open_bids {
            // A lazy language plugin activated earlier in this same loop
            // (`detect_and_set_language` → `set_buffer_language_impl` →
            // `activate_lazy_language_plugins`) runs at `EvalMode::
            // PluginActivation`, where `close-buffer!` is callable, so it can
            // close a *later* bid in this same `open_bids` list before this
            // loop ever reaches it. Same hazard `detect_pending_languages`
            // guards against with `try_get`; skip rather than hit
            // `BufferStore::get`'s "unseeded BufferId" panic below.
            if self.state.buffers.try_get(bid).is_none() {
                continue;
            }
            if let Some(ExplicitLanguage { name, by }) = explicit_restore.get(&bid) {
                // Redundant with the `try_get` skip above in production (no
                // script evaluation runs between the two), but `survives` also
                // checks `bid` predates this reload; see its own doc.
                if snapshot.survives(bid, &self.state.buffers) {
                    let _ = match name {
                        Some(name) => match self.state.config.languages.id_of(name) {
                            Some(lang_id) => {
                                self.set_buffer_language_explicit(bid, Some(lang_id), *by)
                            }
                            None => {
                                self.report(
                                    Severity::Warning,
                                    format!(
                                        "language '{name}' was explicitly set on a buffer \
                                         before reload, but is no longer registered; \
                                         falling back to detection"
                                    ),
                                );
                                self.detect_and_set_language(bid)
                            }
                        },
                        None => self.set_buffer_language_explicit(bid, None, *by),
                    };
                    continue;
                }
            }
            let _ = self.detect_and_set_language(bid);
        }
    }

    /// The config file `:edit-config` opens: the `--config` file, or the
    /// default `init.scm`, which `--no-config` skips but does not hide.
    /// `None` when that needs a config directory and there is none.
    pub(in crate::editor) fn config_file(&self) -> Option<PathBuf> {
        match &self.config_source {
            ConfigSource::File(path) => Some(path.clone()),
            ConfigSource::Default | ConfigSource::Skip => {
                self.state.dirs.config.as_deref().map(default_config_file)
            }
        }
    }

    /// Reads the `init.scm` this session evaluates, at startup and on every
    /// `:reload-config`, which must re-run the file the session booted from
    /// rather than falling back to the default one.
    pub(in crate::editor) fn read_config(&self) -> ConfigRead {
        let required = match &self.config_source {
            ConfigSource::File(_) => true,
            ConfigSource::Skip => return ConfigRead::Skipped,
            ConfigSource::Default => false,
        };
        let Some(path) = self.config_file() else {
            return ConfigRead::NoConfigDir;
        };
        let what = if required { "--config" } else { "init.scm" };
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => Some(source),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if required {
                    return ConfigRead::Unreadable(format!(
                        "{what}: not found: {}",
                        path.display()
                    ));
                }
                None
            }
            Err(e) => {
                return ConfigRead::Unreadable(format!("{what}: {}: {e}", path.display()));
            }
        };
        ConfigRead::File { path, source }
    }

    /// Evaluate the bundled runtime file `file` as an init-mode evaluation.
    /// A missing runtime dir or a missing file is a silent no-op (every
    /// bundled layer is optional); a file that exists but fails to parse or
    /// evaluate is reported as an error.
    fn eval_runtime_file(
        &mut self,
        host: &mut hume_scripting::SchemeHost,
        file: hume_scripting::RuntimeFile,
    ) {
        let init_budget = self.state.settings.script_init_budget_ms as u64;
        let result = {
            let mut ih = EditorHostImpl::init(
                &mut self.state,
                &mut self.view,
                self.tui.clone(),
                self.kitty_enabled,
            );
            host.eval_runtime(file, init_budget, &mut ih)
        };
        self.apply_init_result(host, result);
    }
}

/// The config file a session with no `--config` reads, in the config
/// directory `config_dir`.
pub(in crate::editor) fn default_config_file(config_dir: &Path) -> PathBuf {
    config_dir.join("init.scm")
}

/// Ordered list of directories to search for theme TOML files.
///
/// Config themes (hand-authored, edited in place like `init.scm`) come first,
/// then data-dir themes (installed by a tool, same provenance as PLUM's
/// `data/plugins/`), then runtime themes (bundled) last. Each tier shadows
/// the next by name. Both `theme::load_theme_by_name` and
/// `completion::complete_theme` use this list as the single source of
/// truth.
pub(in crate::editor) fn theme_search_paths(dirs: &hume_platform::dirs::Dirs) -> Vec<PathBuf> {
    [&dirs.config, &dirs.data, &dirs.runtime]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("themes"))
        .collect()
}
