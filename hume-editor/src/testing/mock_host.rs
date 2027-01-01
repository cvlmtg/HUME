//! [`MockHost`]: shared [`hume_scripting::host::EditorHost`] for lib unit tests and
//! integration tests.
//!
//! Holds real `EditorSettings` and `Keymap` so tests can assert on
//! `set-option!`/`bind-key!` side effects without a full editor session.
//! Lib unit tests get it under `#[cfg(test)]`; integration tests link it as
//! `hume::testing::MockHost` via the `test-util` feature. `extern crate self
//! as hume` in `lib.rs` makes its `hume::` paths resolve in both.
//!
//! # Design rule: never approximate
//!
//! Every method either delegates to a real production structure or function,
//! records what the test told it, or applies a real rule over what it
//! recorded, such as the command-name rule every registration goes through
//! (`CommandProc::check_define`). A test needing finer behavior (native
//! aliases, real grammar parsing) uses a real `Editor` + `EditorHostImpl`
//! instead (see `editor/tests/plugins.rs`).

use hume_core::{
    BufferId, BufferOptionWrite, HostToken, OnUnsaved, OptionInput, OptionValue, PaneRef,
};
use hume_editing::text::BufferText;
use hume_rope::line::ContentLine;
use hume_scripting::command_name::fold;
use hume_scripting::host::{
    BufferHost, BufferOptionReads, BufferOptionWrites, BufferReads, BufferWrites, Captures,
    CommandDispatch, CommandHolder, CommandHost, CommandReads, CommandWrites, CursorHost,
    DispatchGroup, EditorHost, EventHost, EventReads, EventWrites, FocusedHandle, LanguageHost,
    LanguageReads, LanguageWrites, NativeCall, PaneSplit, ParsedTextReads, SelectionInfo,
    SettingsHost, SettingsReads, SettingsWrites, ShownHandle, StoredLanguage, WorkspaceHost,
    WorkspaceReads, WorkspaceWrites,
};

/// One recorded `run_command_sync` call: `(name, pane, call)`; see
/// [`MockHost::dispatched_native`]'s own doc.
pub type DispatchedNativeCall = (String, PaneRef, NativeCall);

pub struct MockHost {
    pub settings: hume::editor::settings::EditorSettings,
    /// Grammar names attached via `(register-grammar! …)`.
    pub grammars: rustc_hash::FxHashSet<String>,
    /// Commands registered via `(define-command! …)` during evals.
    pub registered_cmds: Vec<hume_scripting::ScriptCmdDef>,
    /// Typed commands registered via `(define-typed-command! …)` during evals.
    pub registered_typed_cmds: Vec<hume_scripting::ScriptTypedCmdDef>,
    /// Script functions registered via `register_function`.
    pub registered_functions: Vec<hume_scripting::ScriptFnDef>,
    /// Names `call_target` answers as native commands. Empty by default;
    /// tests populate it to exercise the `run_command_sync` path.
    pub native_names: hume_scripting::command_name::CommandNameSet,
    /// Record of every `run_command_sync` call. `count` is
    /// `Count::UNTYPED` when the script side passed `0` ("no count typed"). Unlike
    /// `EditorHostImpl`, this mock has no pane model to resolve `pane`
    /// against, so every call is recorded regardless of `pane`. See
    /// `run_command_sync`'s own doc.
    pub dispatched_native: Vec<DispatchedNativeCall>,
    /// Lazy activation stubs registered via `register_lazy_commands`, keyed
    /// by the name folded.
    pub lazy_cmds: rustc_hash::FxHashMap<
        String,
        (
            hume_scripting::attribution::EntryId,
            hume_scripting::host::CommandKind,
        ),
    >,
    /// Buffer ids `buffer_exists` answers `true` for. Empty by default, so
    /// every id (including `focused_pane()`'s own `BufferId::default()`)
    /// is "stale" from an explicit-`pane` builtin's point of view unless a
    /// test opts one in. A test whose scenario needs a buffer to read as
    /// live (e.g. `get-buffer-option` reaching the host at all) inserts it
    /// here first.
    pub live_buffer_ids: rustc_hash::FxHashSet<BufferId>,
}

impl MockHost {
    pub fn new() -> Self {
        Self {
            settings: hume::editor::settings::EditorSettings::new(
                &hume_platform::path::AbsolutePath::rooted("/"),
            ),
            grammars: rustc_hash::FxHashSet::default(),
            registered_cmds: Vec::new(),
            registered_typed_cmds: Vec::new(),
            registered_functions: Vec::new(),
            native_names: hume_scripting::command_name::CommandNameSet::default(),
            dispatched_native: Vec::new(),
            lazy_cmds: rustc_hash::FxHashMap::default(),
            live_buffer_ids: rustc_hash::FxHashSet::default(),
        }
    }
}

/// `true` when `a` and `b` name the same command, as the real registry's
/// case-folded keys do.
fn same_name(a: &str, b: &str) -> bool {
    fold(a) == fold(b)
}

impl Default for MockHost {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorHost for MockHost {
    fn cursor(&mut self) -> &mut dyn CursorHost {
        self
    }
    fn commands(&mut self) -> &mut dyn CommandHost {
        self
    }
    fn language(&mut self) -> &mut dyn LanguageHost {
        self
    }
    fn settings(&mut self) -> &mut dyn SettingsHost {
        self
    }
    fn buffers(&mut self) -> &mut dyn BufferHost {
        self
    }
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
        self
    }
    fn events(&mut self) -> &mut dyn EventHost {
        self
    }
}

impl EventReads for MockHost {
    fn known_event_names(&self) -> &'static [&'static str] {
        // MockHost is a real part of this crate now, not text spliced into a
        // foreign test crate, so it can name `crate::editor::event` directly
        // instead of keeping a hand-written mirror of its event list in sync.
        crate::editor::event::known_event_names()
    }
    fn event_shape(&self, name: &str) -> Option<hume_scripting::host::EventShape> {
        crate::editor::event::event_shape(name)
    }
}

impl EventWrites for MockHost {
    fn finish_hold(&mut self, _hold: hume_core::HostToken) {}
}

impl WorkspaceReads for MockHost {
    fn folder_trusted(&self, _folder: &hume_platform::path::AbsolutePath) -> bool {
        true
    }
    fn own_folders(&self) -> Vec<hume_platform::path::AbsolutePath> {
        Vec::new()
    }
    fn restricting_folder(
        &self,
        _about: Option<&hume_scripting::host::RunSubject>,
    ) -> Option<hume_scripting::host::UntrustedFolder> {
        None
    }
    fn cwd(&self) -> hume_platform::path::AbsolutePath {
        hume_platform::path::AbsolutePath::current_dir()
            .expect("the test process has a working directory")
    }
    fn search_path(&self) -> Option<std::ffi::OsString> {
        None
    }
}

impl WorkspaceWrites for MockHost {
    fn set_cwd(
        &mut self,
        _permit: &hume_scripting::OutsidePermit,
        _path: &hume_platform::path::AbsolutePath,
    ) -> Result<hume_platform::path::AbsolutePath, String> {
        Err("MockHost: set_cwd not available".into())
    }
}

impl BufferReads for MockHost {
    fn buffer_ids(&self) -> Vec<BufferId> {
        Vec::new()
    }
    fn panes(&self) -> Vec<PaneRef> {
        Vec::new()
    }
    fn focused_pane(&self) -> PaneRef {
        PaneRef::new(BufferId::default(), hume_core::PaneId::default())
    }
    fn buffer_panes(&self, id: BufferId, _tabs: hume_scripting::host::TabScope) -> Vec<PaneRef> {
        vec![PaneRef::new(id, hume_core::PaneId::default())]
    }
    fn pane_live(&self, _pane: PaneRef) -> bool {
        false
    }
    fn buffer_exists(&self, id: BufferId) -> bool {
        self.live_buffer_ids.contains(&id)
    }
    fn buffer_path(&self, _id: BufferId) -> Option<hume_platform::path::AbsolutePath> {
        None
    }
    fn buffer_display_path(
        &self,
        _id: BufferId,
        _relative_to: Option<&hume_platform::path::AbsolutePath>,
    ) -> Option<String> {
        None
    }
    fn find_buffer(&self, _path: &hume_platform::path::AbsolutePath) -> Option<BufferId> {
        None
    }
    fn buffer_display_name(&self, _id: BufferId) -> Option<String> {
        None
    }
    fn buffer_is_dirty(&self, _id: BufferId) -> Option<bool> {
        None
    }
    fn buffer_is_read_only(&self, _id: BufferId) -> Option<bool> {
        None
    }
    fn buffer_stored_language(&self, _id: BufferId) -> StoredLanguage {
        StoredLanguage::default()
    }
    fn buffer_visible_to(
        &self,
        _id: BufferId,
        _visibility: &hume_scripting::BufferVisibility,
    ) -> bool {
        false
    }
    fn buffer_undo_tree(&self, _id: BufferId) -> Option<Vec<hume_scripting::host::UndoNode>> {
        None
    }
    fn live_text(&self, _id: BufferId) -> Option<BufferText> {
        None
    }
    fn word_search_pattern(&self, _id: BufferId, _word: &str) -> Option<String> {
        None
    }
    fn pane_viewport_range(
        &mut self,
        _pane: ShownHandle,
    ) -> Result<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>, String> {
        Err("MockHost: pane_viewport_range not available".into())
    }
    fn buffer_viewport_ranges(&mut self, _id: BufferId) -> hume_scripting::host::ViewportLines {
        hume_scripting::host::ViewportLines::default()
    }
}

impl BufferWrites for MockHost {
    fn ask_trust(&mut self, _buffer: BufferId) {}
    fn open_buffer(
        &mut self,
        _path: &hume_platform::path::AbsolutePath,
    ) -> Result<BufferId, String> {
        Err("MockHost: open_buffer not available".into())
    }
    fn close_buffer(&mut self, _id: BufferId, _on_unsaved: OnUnsaved) -> Result<(), String> {
        Err("MockHost: close_buffer not available".into())
    }
    fn switch_to_buffer(
        &mut self,
        _pane: ShownHandle,
        _target: BufferId,
    ) -> Result<PaneRef, String> {
        Err("MockHost: switch_to_buffer not available".into())
    }
    fn read_only_buffer(&mut self, _name: &str, _text: &str) -> Result<BufferId, String> {
        Err("MockHost: read_only_buffer not available".into())
    }
    fn split_pane(
        &mut self,
        _pane: FocusedHandle,
        _target: BufferId,
        _split: PaneSplit,
    ) -> Result<Option<PaneRef>, String> {
        Err("MockHost: split_pane not available".into())
    }
    fn open_tab(&mut self, _target: BufferId) -> Result<PaneRef, String> {
        Err("MockHost: open_tab not available".into())
    }
    fn focus_pane(&mut self, _pane: ShownHandle) -> Result<(), String> {
        Err("MockHost: focus_pane not available".into())
    }
}

impl SettingsReads for MockHost {
    fn get_global_option(&self, key: &str) -> Result<OptionValue, String> {
        hume::editor::settings::ops::global_option(key, &self.settings)
    }
    fn script_command_budget_ms(&self) -> u64 {
        self.settings.script_command_budget_ms as u64
    }
}

impl SettingsWrites for MockHost {
    fn set_global_option(
        &mut self,
        _permit: &hume_scripting::OutsidePermit,
        key: &str,
        value: OptionInput,
        origin: hume_core::ConfigOrigin,
    ) -> Result<(), String> {
        // MockHost models no editor state to resync derived state against
        // (no history rings, no buffers, no view). write_global is the
        // effect-free raw writer, and it's the only one that fits here.
        hume::editor::settings::ops::write_global_for_test(key, &value, &mut self.settings, origin)
            .map(|_| ())
    }
    fn set_scope_styles(
        &mut self,
        _styles: Vec<hume_core::ScopeStyleInput>,
        _origin: hume_core::ConfigOrigin,
    ) -> Result<(), String> {
        // MockHost models no theme to layer the styles onto.
        Err("MockHost: set_scope_styles not available".into())
    }
}

impl BufferOptionReads for MockHost {
    fn get_buffer_option(&self, key: &str, _bid: BufferId) -> Result<OptionValue, String> {
        // MockHost models no buffers, so a buffer key reads as on a buffer
        // with no overrides.
        hume::editor::settings::ops::buffer_option_for_test(key, &self.settings)
    }
}

impl BufferOptionWrites for MockHost {
    fn set_buffer_option(
        &mut self,
        _key: &str,
        _value: OptionInput,
        _bid: BufferId,
        _behalf: hume_core::Behalf,
    ) -> Result<BufferOptionWrite, String> {
        // MockHost models no buffers, so no per-buffer value to write to.
        Err("MockHost: set_buffer_option not available".into())
    }
}

impl LanguageReads for MockHost {
    fn has_grammar(&self, language: &str) -> bool {
        self.grammars.contains(language)
    }
}

impl LanguageWrites for MockHost {
    // Checks the same bad-path failure mode `attach_grammar_errs_for_bad_path`
    // (host_impl.rs) pins on the real host, without doing real tree-sitter
    // grammar/query compilation: that's expensive and this lightweight mock
    // has no reason to perform it. A path that exists but doesn't actually
    // parse as a valid grammar/query still succeeds here; no test needs that
    // finer-grained failure through `MockHost` today.
    //
    // Error prefixes mirror `RegisterError`'s `Display` (`hume-treesitter`'s
    // `registry.rs`: `"grammar load failed: ..."` / `"highlights.scm read
    // failed: ..."`) rather than inventing separate wording. A caller that
    // only ever sees `MockHost`'s errors should still learn the real vocabulary.
    // The detail past the prefix is this mock's own (the path), not a
    // reproduction of the OS-specific `io::Error`/dlopen text the real host
    // would show: that text is platform- and locale-dependent and not worth
    // faking byte-for-byte for an existence check.
    fn check_grammar(
        &mut self,
        _permit: &hume_scripting::OutsidePermit,
        name: &str,
        source: &hume_core::GrammarSource,
    ) -> Result<(), String> {
        if !source.path.exists() {
            return Err(format!(
                "'{name}': grammar load failed: failed to open grammar library: {}",
                source.path.display()
            ));
        }
        if !source.queries.highlights().exists() {
            return Err(format!(
                "'{name}': {} read failed: {}",
                hume_core::QueryFile::Highlights.file_name(),
                source.queries.highlights().display()
            ));
        }
        Ok(())
    }
    fn attach_grammar(&mut self, reg: &hume_scripting::GrammarReg) -> Result<bool, String> {
        self.check_grammar(&reg.permit, &reg.name, &reg.source)?;
        self.grammars.insert(reg.name.clone());
        Ok(true)
    }
}

impl ParsedTextReads for MockHost {
    fn parsed_text_captures(
        &mut self,
        _parsed: HostToken,
        _language: &str,
        _query: &str,
    ) -> Result<Captures, String> {
        Err("MockHost: parsed_text_captures not available".into())
    }
}

impl CommandReads for MockHost {
    fn call_target(&self, name: &str) -> Result<hume_scripting::host::CallTarget, String> {
        use hume_scripting::host::{CallTarget, CommandKind};
        match self.command_holder(name) {
            Some(CommandHolder::Native) => Ok(CallTarget::Native),
            Some(CommandHolder::Defined(hume_scripting::CommandProc::Mappable(proc))) => {
                let params =
                    hume_scripting::testing::registered_params(&self.registered_cmds, name);
                Ok(CallTarget::Command { proc, params })
            }
            Some(CommandHolder::Defined(hume_scripting::CommandProc::Function(proc))) => {
                Ok(CallTarget::Function(proc))
            }
            Some(CommandHolder::Lazy {
                entry,
                kind: CommandKind::Mappable | CommandKind::Function,
            }) => Ok(CallTarget::Lazy(entry)),
            Some(_) => Err(format!("'{name}' is a typed command")),
            None => Err(format!("unknown command '{name}'")),
        }
    }
    fn command_holder(&self, name: &str) -> Option<CommandHolder> {
        if self.native_names.contains(name) {
            return Some(CommandHolder::Native);
        }
        let mappable = self
            .registered_cmds
            .iter()
            .find(|d| same_name(&d.name, name));
        let typed = self
            .registered_typed_cmds
            .iter()
            .find(|d| d.names.iter().any(|own| same_name(own, name)));
        let function = self
            .registered_functions
            .iter()
            .find(|d| same_name(&d.name, name));
        let defined = mappable
            .map(|d| hume_scripting::CommandProc::Mappable(d.body.proc.clone()))
            .or_else(|| typed.map(|d| hume_scripting::CommandProc::Typed(d.body.proc.clone())))
            .or_else(|| {
                function.map(|d| hume_scripting::CommandProc::Function(d.body.proc.clone()))
            });
        if let Some(proc) = defined {
            return Some(CommandHolder::Defined(proc));
        }
        self.lazy_cmds
            .get(fold(name).as_ref())
            .map(|(entry, kind)| CommandHolder::Lazy {
                entry: entry.clone(),
                kind: *kind,
            })
    }
}

impl CommandWrites for MockHost {
    fn register_command(&mut self, def: hume_scripting::ScriptCmdDef) -> Result<(), String> {
        hume_scripting::CommandProc::Mappable(def.body.proc.clone())
            .check_define(&def.name, self.command_holder(&def.name))?;
        self.lazy_cmds.remove(fold(&def.name).as_ref());
        self.registered_cmds.push(def);
        Ok(())
    }
    fn register_typed_command(
        &mut self,
        def: hume_scripting::ScriptTypedCmdDef,
    ) -> Result<(), String> {
        def.check_define(|name| self.command_holder(name))?;
        for name in def.names.iter() {
            self.lazy_cmds.remove(fold(name).as_ref());
        }
        self.registered_typed_cmds.push(def);
        Ok(())
    }
    fn register_function(&mut self, def: hume_scripting::ScriptFnDef) -> Result<(), String> {
        hume_scripting::CommandProc::Function(def.body.proc.clone())
            .check_define(&def.name, self.command_holder(&def.name))?;
        self.lazy_cmds.remove(fold(&def.name).as_ref());
        self.registered_functions.push(def);
        Ok(())
    }
    fn unregister_commands_registered_in(
        &mut self,
        activation: &hume_scripting::attribution::EntryId,
    ) {
        use hume_scripting::CommandProc;
        self.registered_cmds
            .retain(|d| !CommandProc::Mappable(d.body.proc.clone()).registered_in(activation));
        self.registered_typed_cmds
            .retain(|d| !CommandProc::Typed(d.body.proc.clone()).registered_in(activation));
        self.registered_functions
            .retain(|d| !CommandProc::Function(d.body.proc.clone()).registered_in(activation));
    }
    fn register_lazy_commands(
        &mut self,
        plugin: &hume_scripting::attribution::EntryId,
        names: &hume_scripting::host::DeclaredNames,
    ) -> Result<(), String> {
        use hume_scripting::host::check_lazy_claim;
        for (name, kind) in names.iter() {
            check_lazy_claim(name, self.command_holder(name), kind)?;
        }
        for (name, kind) in names.iter() {
            self.lazy_cmds
                .insert(fold(name).into_owned(), (plugin.clone(), kind));
        }
        Ok(())
    }
    fn unregister_lazy_stubs_of(&mut self, plugin: &hume_scripting::attribution::EntryId) {
        self.lazy_cmds.retain(|_, (p, _)| p != plugin);
    }
}

impl hume_scripting::host::KeyCommandReads for MockHost {
    fn key_commands(&self, _buffer: hume_core::BufferId) -> Vec<hume_scripting::host::KeyCommand> {
        Vec::new()
    }
}

impl CommandDispatch for MockHost {
    fn run_command_sync(
        &mut self,
        name: &str,
        pane: PaneRef,
        call: NativeCall,
        _standing: hume_scripting::Standing,
    ) -> Result<bool, hume_scripting::host::CommandRefused> {
        // Unlike `EditorHostImpl::run_command_sync`, this mock has no pane
        // model at all, so it can't resolve `pane` against a command's own
        // target requirement the way the real host does. It accepts and
        // records any `pane` unconditionally. Resolution (whether `pane`
        // names a live pane, the focused pane, or is out of reach) is the
        // real host's job; a test that needs to assert on a resolution
        // failure exercises `EditorHostImpl` directly, not this mock.
        self.dispatched_native.push((name.to_owned(), pane, call));
        Ok(true)
    }
    fn queue_command_as_key(
        &mut self,
        _pane: hume_scripting::host::FocusedHandle,
        _name: &str,
        _standing: hume_scripting::Standing,
    ) -> Result<(), hume_scripting::host::CommandRefused> {
        Err("the mock host runs no command as a key".to_owned().into())
    }
}

impl DispatchGroup for MockHost {
    fn open_dispatch_group(&mut self) {}
    fn close_dispatch_group(&mut self) {}
}

impl CursorHost for MockHost {
    fn pane_cursor_line(&self, _pane: ShownHandle) -> Result<ContentLine, String> {
        Err("MockHost: pane_cursor_line not available".into())
    }
    fn pane_selections(&self, _pane: ShownHandle) -> Result<Vec<SelectionInfo>, String> {
        Err("MockHost: pane_selections not available".into())
    }
    fn symbol_under_cursor(&self, _pane: ShownHandle) -> Result<Option<String>, String> {
        Err("MockHost: symbol_under_cursor not available".into())
    }
    fn pane_selections_linewise(&self, _pane: ShownHandle) -> Result<bool, String> {
        Err("MockHost: pane_selections_linewise not available".into())
    }
    fn pane_selections_charwise(&self, _pane: ShownHandle) -> Result<bool, String> {
        Err("MockHost: pane_selections_charwise not available".into())
    }
}
