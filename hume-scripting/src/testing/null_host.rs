//! [`NullHost`]: a minimal [`EditorHost`] for scripting crate unit tests.
//!
//! Does not depend on any editor types.  Read methods return empty / default
//! values; **all mutators return `Err`**, so any test that accidentally drives
//! a mutating builtin through NullHost fails loudly instead of silently succeeding.
//!
//! Suitable only for guard tests (init-guard, activation-state, budget, register
//! validation) where the host mutators are never reached.  Tests that need working
//! mutations (set-option!, attach-grammar!, …) must use `MockHost` in the editor
//! crate.
//!
//! [`RecordingInlineOutputHost`], [`CommandStoreHost`]
//! and [`EmptyLspHost`] each embed a real `NullHost` and delegate every
//! capability accessor to it, overriding only the one or two
//! accessors/methods that make them distinct.

use hume_core::{
    BufferId, BufferOptionWrite, ConfigOrigin, HostToken, OnUnsaved, OptionInput, OptionValue,
    PaneRef,
};
use hume_editing::text::BufferText;
use hume_platform::path::AbsolutePath;
use hume_rope::line::ContentLine;

use crate::attribution::EntryId;
use crate::command_name::fold;
use crate::command_procs::CommandProc;
use crate::host::{
    BufferHost, BufferOptionReads, BufferOptionWrites, BufferReads, BufferWrites, CallTarget,
    Captures, ClaimRefused, CommandDispatch, CommandHolder, CommandHost, CommandKind, CommandReads,
    CommandWrites, CursorHost, DispatchGroup, EditorHost, EventHost, EventReads, EventShape,
    EventSubject, EventWrites, FocusedHandle, InlineOutput, LanguageHost, LanguageReads,
    LanguageWrites, LocationPlace, LspHost, LspReads, LspRegistryReads, LspWrites, OutputHost,
    PaneSplit, ParsedTextReads, PositionParams, RangeParams, RangesParams, SelectionInfo,
    SettingsHost, SettingsReads, SettingsWrites, ShownHandle, StoredLanguage, TerminalWrites,
    TrackedHold, WorkspaceHost, WorkspaceReads, WorkspaceWrites, check_lazy_claim,
};
use crate::procedures::lsp::LSP_NOTIFICATION_EVENT;
use crate::testing::test_support::default_pane;
use crate::types::{
    GrammarReg, LeadingParams, ScriptCmdBody, ScriptCmdDef, ScriptFnDef, ScriptTypedCmdDef,
};

/// Event names `NullHost` reports as known: the names scripting-crate unit
/// tests actually register (`on-buffer-open`, `on-buffer-save`,
/// `on-lsp-notification`), plus one synthetic name (`on-stub-only`) the
/// editor never defines. That divergence from the editor's real event set is
/// deliberate: it lets tests prove that `register-hook!`/`declare-plugin!`
/// validate through `EditorHost::events()` rather than a compiled-in table.
/// Each passes one arg and is about a buffer, except `on-lsp-notification`,
/// which passes three and is about the editor, as the editor's events of
/// those names do.
const NULL_HOST_EVENT_NAMES: &[&str] = &[
    "on-buffer-open",
    "on-buffer-save",
    LSP_NOTIFICATION_EVENT,
    "on-stub-only",
    HELD_EVENT,
];

/// The one event `NullHost` reports as waiting for its handlers, so
/// scripting-crate tests cover the `done` handler shape without naming an
/// editor event.
pub(crate) const HELD_EVENT: &str = "on-stub-held";

/// The reason a [`CommandStoreHost`] gives for a refused terminal claim.
pub(crate) const CLAIM_REFUSAL: &str = "cannot leave the editor's screen";

#[derive(Default)]
pub(crate) struct NullHost;

impl EditorHost for NullHost {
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

impl EventReads for NullHost {
    fn known_event_names(&self) -> &'static [&'static str] {
        NULL_HOST_EVENT_NAMES
    }
    fn event_shape(&self, name: &str) -> Option<EventShape> {
        let args = match name {
            LSP_NOTIFICATION_EVENT => 3,
            _ if NULL_HOST_EVENT_NAMES.contains(&name) => 1,
            _ => return None,
        };
        let subject = if name == LSP_NOTIFICATION_EVENT {
            EventSubject::Editor
        } else {
            EventSubject::Buffer
        };
        Some(EventShape {
            args,
            held: name == HELD_EVENT,
            subject,
        })
    }
}

impl EventWrites for NullHost {
    fn finish_hold(&mut self, _hold: HostToken) {}
}

impl WorkspaceReads for NullHost {
    fn cwd(&self) -> AbsolutePath {
        AbsolutePath::current_dir().expect("the test process has a working directory")
    }
    fn search_path(&self) -> Option<std::ffi::OsString> {
        None
    }
    fn folder_trusted(&self, _folder: &AbsolutePath) -> bool {
        true
    }
    fn own_folders(&self) -> Vec<AbsolutePath> {
        Vec::new()
    }
    fn restricting_folder(
        &self,
        _about: Option<&crate::host::RunSubject>,
    ) -> Option<crate::host::UntrustedFolder> {
        None
    }
}

impl WorkspaceWrites for NullHost {
    fn set_cwd(
        &mut self,
        _permit: &crate::OutsidePermit,
        _path: &AbsolutePath,
    ) -> Result<AbsolutePath, String> {
        Err("NullHost: set_cwd not available".into())
    }
}

impl BufferReads for NullHost {
    fn buffer_ids(&self) -> Vec<BufferId> {
        vec![]
    }
    fn panes(&self) -> Vec<PaneRef> {
        vec![]
    }
    fn focused_pane(&self) -> PaneRef {
        default_pane()
    }
    fn buffer_panes(&self, id: BufferId, _tabs: crate::host::TabScope) -> Vec<PaneRef> {
        vec![PaneRef::new(id, hume_core::PaneId::default())]
    }
    fn pane_live(&self, _pane: PaneRef) -> bool {
        false
    }
    fn buffer_exists(&self, _id: BufferId) -> bool {
        false
    }
    fn buffer_path(&self, _id: BufferId) -> Option<AbsolutePath> {
        None
    }
    fn buffer_display_path(
        &self,
        _id: BufferId,
        _relative_to: Option<&AbsolutePath>,
    ) -> Option<String> {
        None
    }
    fn find_buffer(&self, _path: &AbsolutePath) -> Option<BufferId> {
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
    fn buffer_visible_to(&self, _id: BufferId, _visibility: &crate::BufferVisibility) -> bool {
        false
    }
    fn live_text(&self, _id: BufferId) -> Option<BufferText> {
        None
    }
    fn word_search_pattern(&self, _id: BufferId, _word: &str) -> Option<String> {
        None
    }
    fn buffer_undo_tree(&self, _id: BufferId) -> Option<Vec<crate::host::UndoNode>> {
        None
    }
    fn pane_viewport_range(
        &mut self,
        _pane: ShownHandle,
    ) -> Result<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>, String> {
        Err("NullHost: pane_viewport_range not available".into())
    }
    fn buffer_viewport_ranges(&mut self, _id: BufferId) -> crate::host::ViewportLines {
        crate::host::ViewportLines::default()
    }
}

impl BufferWrites for NullHost {
    fn ask_trust(&mut self, _buffer: BufferId) {}
    fn open_buffer(&mut self, _path: &AbsolutePath) -> Result<BufferId, String> {
        Err("NullHost: open_buffer not available".into())
    }
    fn close_buffer(&mut self, _id: BufferId, _on_unsaved: OnUnsaved) -> Result<(), String> {
        Err("NullHost: close_buffer not available".into())
    }
    fn switch_to_buffer(
        &mut self,
        _pane: ShownHandle,
        _target: BufferId,
    ) -> Result<PaneRef, String> {
        Err("NullHost: switch_to_buffer not available".into())
    }
    fn read_only_buffer(&mut self, _name: &str, _text: &str) -> Result<BufferId, String> {
        Err("NullHost: read_only_buffer not available".into())
    }
    fn split_pane(
        &mut self,
        _pane: FocusedHandle,
        _target: BufferId,
        _split: PaneSplit,
    ) -> Result<Option<PaneRef>, String> {
        Err("NullHost: split_pane not available".into())
    }
    fn open_tab(&mut self, _target: BufferId) -> Result<PaneRef, String> {
        Err("NullHost: open_tab not available".into())
    }
    fn focus_pane(&mut self, _pane: ShownHandle) -> Result<(), String> {
        Err("NullHost: focus_pane not available".into())
    }
}

impl SettingsReads for NullHost {
    fn get_global_option(&self, _key: &str) -> Result<OptionValue, String> {
        Err("NullHost: get_global_option not available".into())
    }
    fn script_command_budget_ms(&self) -> u64 {
        10_000
    }
}

impl SettingsWrites for NullHost {
    fn set_global_option(
        &mut self,
        _permit: &crate::OutsidePermit,
        _key: &str,
        _value: OptionInput,
        _origin: ConfigOrigin,
    ) -> Result<(), String> {
        Err("NullHost: set_global_option not available".into())
    }
    fn set_scope_styles(
        &mut self,
        _styles: Vec<hume_core::ScopeStyleInput>,
        _origin: ConfigOrigin,
    ) -> Result<(), String> {
        Err("NullHost: set_scope_styles not available".into())
    }
}

impl BufferOptionReads for NullHost {
    fn get_buffer_option(&self, _key: &str, _bid: BufferId) -> Result<OptionValue, String> {
        Err("NullHost: get_buffer_option not available".into())
    }
}

impl BufferOptionWrites for NullHost {
    fn set_buffer_option(
        &mut self,
        _key: &str,
        _value: OptionInput,
        _bid: BufferId,
        _behalf: hume_core::Behalf,
    ) -> Result<BufferOptionWrite, String> {
        Err("NullHost: set_buffer_option not available".into())
    }
}

impl LanguageReads for NullHost {
    fn has_grammar(&self, _language: &str) -> bool {
        false
    }
}

impl LanguageWrites for NullHost {
    fn attach_grammar(&mut self, _reg: &GrammarReg) -> Result<bool, String> {
        Err("NullHost: attach_grammar not available".into())
    }
    fn check_grammar(
        &mut self,
        _permit: &crate::OutsidePermit,
        _name: &str,
        _source: &hume_core::GrammarSource,
    ) -> Result<(), String> {
        Err("NullHost: check_grammar not available".into())
    }
}

impl ParsedTextReads for NullHost {
    fn parsed_text_captures(
        &mut self,
        _parsed: HostToken,
        _language: &str,
        _query: &str,
    ) -> Result<Captures, String> {
        Err("NullHost: parsed_text_captures not available".into())
    }
}

impl CommandReads for NullHost {
    fn call_target(&self, name: &str) -> Result<CallTarget, String> {
        Err(format!("unknown command '{name}'"))
    }
    fn command_holder(&self, _name: &str) -> Option<CommandHolder> {
        None
    }
}

impl CommandWrites for NullHost {
    fn register_command(&mut self, def: ScriptCmdDef) -> Result<(), String> {
        Err(format!(
            "NullHost: '{}' rejected, no command registry",
            def.name
        ))
    }
    fn register_typed_command(&mut self, def: ScriptTypedCmdDef) -> Result<(), String> {
        Err(format!(
            "NullHost: '{}' rejected, no command registry",
            def.names.name
        ))
    }
    fn register_function(&mut self, def: ScriptFnDef) -> Result<(), String> {
        Err(format!(
            "NullHost: '{}' rejected, no command registry",
            def.name
        ))
    }
    fn unregister_commands_registered_in(&mut self, _activation: &EntryId) {}
    fn register_lazy_commands(
        &mut self,
        _plugin: &EntryId,
        _names: &crate::host::DeclaredNames,
    ) -> Result<(), String> {
        Ok(())
    }
    fn unregister_lazy_stubs_of(&mut self, _plugin: &EntryId) {}
}

impl crate::host::KeyCommandReads for NullHost {
    fn key_commands(&self, _buffer: hume_core::BufferId) -> Vec<crate::host::KeyCommand> {
        Vec::new()
    }
}

impl CommandDispatch for NullHost {
    fn run_command_sync(
        &mut self,
        _name: &str,
        _pane: PaneRef,
        _call: crate::host::NativeCall,
        _standing: crate::Standing,
    ) -> Result<bool, crate::host::CommandRefused> {
        Err("stub host has no native command registry".to_owned().into())
    }
    fn queue_command_as_key(
        &mut self,
        _pane: crate::host::FocusedHandle,
        _name: &str,
        _standing: crate::Standing,
    ) -> Result<(), crate::host::CommandRefused> {
        Err("stub host has no command registry".to_owned().into())
    }
}

impl DispatchGroup for NullHost {
    fn open_dispatch_group(&mut self) {}
    fn close_dispatch_group(&mut self) {}
}

impl CursorHost for NullHost {
    fn pane_cursor_line(&self, _pane: ShownHandle) -> Result<ContentLine, String> {
        Err("NullHost: pane_cursor_line not available".into())
    }
    fn pane_selections(&self, _pane: ShownHandle) -> Result<Vec<SelectionInfo>, String> {
        Err("NullHost: pane_selections not available".into())
    }
    fn symbol_under_cursor(&self, _pane: ShownHandle) -> Result<Option<String>, String> {
        Err("NullHost: symbol_under_cursor not available".into())
    }
    fn pane_selections_linewise(&self, _pane: ShownHandle) -> Result<bool, String> {
        Err("NullHost: pane_selections_linewise not available".into())
    }
    fn pane_selections_charwise(&self, _pane: ShownHandle) -> Result<bool, String> {
        Err("NullHost: pane_selections_charwise not available".into())
    }
}

/// Like [`NullHost`] but reports a chosen inline-output frame state, and counts
/// the terminal claims it grants. Lets a test assert a builtin
/// opens the inline-output bracket when, and only when, it has real
/// terminal output to produce, without a real terminal and without pulling
/// in the editor crate's real `EditorHostImpl`.
pub(crate) struct RecordingInlineOutputHost {
    inner: NullHost,
    /// Whether `claim_terminal` is granted. Defaults to `true`, the state in
    /// which every write proceeds.
    frame_open: bool,
    pub(crate) claims: usize,
}

impl RecordingInlineOutputHost {
    /// A host whose inline-output frame is open when `frame_open`.
    pub(crate) fn with_frame_open(frame_open: bool) -> Self {
        Self {
            inner: NullHost,
            frame_open,
            claims: 0,
        }
    }
}

impl Default for RecordingInlineOutputHost {
    fn default() -> Self {
        Self::with_frame_open(true)
    }
}

impl EditorHost for RecordingInlineOutputHost {
    fn cursor(&mut self) -> &mut dyn CursorHost {
        &mut self.inner
    }
    fn commands(&mut self) -> &mut dyn CommandHost {
        &mut self.inner
    }
    fn language(&mut self) -> &mut dyn LanguageHost {
        &mut self.inner
    }
    fn settings(&mut self) -> &mut dyn SettingsHost {
        &mut self.inner
    }
    fn buffers(&mut self) -> &mut dyn BufferHost {
        &mut self.inner
    }
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
        &mut self.inner
    }
    fn events(&mut self) -> &mut dyn EventHost {
        &mut self.inner
    }
    fn output(&mut self) -> Option<&mut dyn OutputHost> {
        Some(self)
    }
}

impl TerminalWrites for RecordingInlineOutputHost {
    fn claim_terminal(&mut self) -> Result<(), ClaimRefused> {
        if !self.frame_open {
            return Err(ClaimRefused::NoFrame);
        }
        self.claims += 1;
        Ok(())
    }
}

impl InlineOutput for RecordingInlineOutputHost {
    // This host has no command registry to consult (unlike
    // `claim_terminal` above, which is a fixed stance for frame tests, not a
    // per-command decision). The `call!`-nesting behavior
    // these two back is exercised against the real `EditorHostImpl`
    // instead (`hume-editor`'s inline-output dispatch tests).
    fn arm_inline_output(&mut self, _name: &str) -> Option<usize> {
        None
    }
    fn truncate_inline_output(&mut self, _depth: usize) {}
}

/// Like [`NullHost`] but stores commands like a minimal `CommandRegistry`:
/// each defined command's proc, and each `Lazy` stub's owning plugin. For
/// tests that define a command and then call it, attribute it, or collide
/// with it, without a real editor.
///
/// Mappable and typed names share one namespace, as in the real registry,
/// and every registration goes through the rule the editor's does
/// ([`CommandProc::check_define`], [`check_lazy_claim`]). Names ignore case:
/// every map is keyed by [`fold`].
///
/// It also records what a script does through the host's command dispatch
/// and its inline-output bracket: the native commands run, the commands
/// armed and the depths truncated back to, and the terminal claims.
#[derive(Default)]
pub(crate) struct CommandStoreHost {
    inner: NullHost,
    natives: rustc_hash::FxHashSet<String>,
    defined: rustc_hash::FxHashMap<String, CommandProc>,
    lazy: rustc_hash::FxHashMap<String, (EntryId, CommandKind)>,
    /// Every mappable command registered, in order, as it was handed over.
    pub(crate) registered: Vec<ScriptCmdDef>,
    /// Every typed command registered, in order, as it was handed over.
    pub(crate) registered_typed: Vec<ScriptTypedCmdDef>,
    /// Every script function registered, in order, as it was handed over.
    pub(crate) registered_functions: Vec<ScriptFnDef>,
    /// Every native command run, in order: its name, its pane and the call.
    pub(crate) native_calls: Vec<(String, PaneRef, crate::host::NativeCall)>,
    /// The inline-output frames open now.
    frames: usize,
    /// The commands armed, in order.
    pub(crate) armed: Vec<String>,
    /// The depths the bracket was truncated back to, in order.
    pub(crate) truncated: Vec<usize>,
    /// The terminal claims granted.
    pub(crate) claims: usize,
    /// Whether the terminal claim fails to leave the editor's screen.
    pub(crate) refuse_claims: bool,
}

impl EditorHost for CommandStoreHost {
    fn cursor(&mut self) -> &mut dyn CursorHost {
        &mut self.inner
    }
    fn commands(&mut self) -> &mut dyn CommandHost {
        self
    }
    fn language(&mut self) -> &mut dyn LanguageHost {
        &mut self.inner
    }
    fn settings(&mut self) -> &mut dyn SettingsHost {
        &mut self.inner
    }
    fn buffers(&mut self) -> &mut dyn BufferHost {
        &mut self.inner
    }
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
        &mut self.inner
    }
    fn events(&mut self) -> &mut dyn EventHost {
        &mut self.inner
    }
    fn output(&mut self) -> Option<&mut dyn OutputHost> {
        Some(self)
    }
}

impl TerminalWrites for CommandStoreHost {
    fn claim_terminal(&mut self) -> Result<(), ClaimRefused> {
        if self.refuse_claims {
            return Err(ClaimRefused::Enter(CLAIM_REFUSAL.to_owned()));
        }
        self.claims += 1;
        Ok(())
    }
}

impl InlineOutput for CommandStoreHost {
    /// Arms a mappable command registered with `#:inline-output`: the
    /// frame it opens is the depth the truncate restores.
    fn arm_inline_output(&mut self, name: &str) -> Option<usize> {
        let name = fold(name);
        let commands = self
            .registered
            .iter()
            .map(|def| (&def.name, def.body.inline_output));
        let functions = self
            .registered_functions
            .iter()
            .map(|def| (&def.name, def.body.inline_output));
        commands
            .chain(functions)
            .any(|(defined, inline_output)| fold(defined) == name && inline_output)
            .then(|| {
                self.armed.push(name.into_owned());
                self.frames += 1;
                self.frames - 1
            })
    }
    fn truncate_inline_output(&mut self, depth: usize) {
        self.truncated.push(depth);
        self.frames = depth;
    }
}

impl CommandStoreHost {
    /// A store holding `natives` as built-in commands.
    pub(crate) fn with_natives(natives: &[&str]) -> Self {
        Self {
            natives: natives.iter().map(|n| fold(n).into_owned()).collect(),
            ..Self::default()
        }
    }

    /// Seeds a defined command directly, for a test that needs one owned by
    /// a plugin without evaluating that plugin. A mappable one is registered
    /// as a command passed none of pane, count and extend.
    pub(crate) fn define(&mut self, name: &str, proc: CommandProc) {
        let defined = match proc {
            CommandProc::Mappable(proc) => self.register_command(ScriptCmdDef {
                name: name.to_owned(),
                doc: String::new(),
                body: ScriptCmdBody {
                    params: LeadingParams::for_test(0),
                    inline_output: false,
                    repeatable: false,
                    proc,
                },
            }),
            proc => self.register_defined(name, proc),
        };
        defined.expect("CommandStoreHost::define: name already defined");
    }

    /// The proc stored for `name`, for a test that calls it through a
    /// different host. Panics if `name` was never defined here.
    pub(crate) fn proc(&self, name: &str) -> CommandProc {
        self.defined
            .get(fold(name).as_ref())
            .cloned()
            .unwrap_or_else(|| panic!("CommandStoreHost: no command named '{name}'"))
    }

    /// Shared body behind `register_command`, `register_typed_command` and
    /// `register_function`.
    fn register_defined(&mut self, name: &str, proc: CommandProc) -> Result<(), String> {
        proc.check_define(name, self.command_holder(name))?;
        let key = fold(name);
        self.lazy.remove(key.as_ref());
        self.defined.insert(key.into_owned(), proc);
        Ok(())
    }
}

impl CommandReads for CommandStoreHost {
    fn call_target(&self, name: &str) -> Result<CallTarget, String> {
        match self.command_holder(name) {
            Some(CommandHolder::Native) => Ok(CallTarget::Native),
            Some(CommandHolder::Defined(CommandProc::Mappable(proc))) => {
                let params = crate::testing::registered_params(&self.registered, name);
                Ok(CallTarget::Command { proc, params })
            }
            Some(CommandHolder::Defined(CommandProc::Function(proc))) => {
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
        let key = fold(name);
        if self.natives.contains(key.as_ref()) {
            return Some(CommandHolder::Native);
        }
        if let Some(proc) = self.defined.get(key.as_ref()) {
            return Some(CommandHolder::Defined(proc.clone()));
        }
        self.lazy
            .get(key.as_ref())
            .map(|(entry, kind)| CommandHolder::Lazy {
                entry: entry.clone(),
                kind: *kind,
            })
    }
}

impl CommandWrites for CommandStoreHost {
    fn register_command(&mut self, def: ScriptCmdDef) -> Result<(), String> {
        self.register_defined(&def.name, CommandProc::Mappable(def.body.proc.clone()))?;
        self.registered.push(def);
        Ok(())
    }
    fn register_typed_command(&mut self, def: ScriptTypedCmdDef) -> Result<(), String> {
        def.check_define(|name| self.command_holder(name))?;
        for name in def.names.iter() {
            self.register_defined(name, CommandProc::Typed(def.body.proc.clone()))?;
        }
        self.registered_typed.push(def);
        Ok(())
    }
    fn register_function(&mut self, def: ScriptFnDef) -> Result<(), String> {
        self.register_defined(&def.name, CommandProc::Function(def.body.proc.clone()))?;
        self.registered_functions.push(def);
        Ok(())
    }
    fn unregister_commands_registered_in(&mut self, activation: &EntryId) {
        self.defined
            .retain(|_, proc| !proc.registered_in(activation));
    }
    fn register_lazy_commands(
        &mut self,
        plugin: &EntryId,
        names: &crate::host::DeclaredNames,
    ) -> Result<(), String> {
        for (name, kind) in names.iter() {
            check_lazy_claim(name, self.command_holder(name), kind)?;
        }
        for (name, kind) in names.iter() {
            self.lazy
                .insert(fold(name).into_owned(), (plugin.clone(), kind));
        }
        Ok(())
    }
    fn unregister_lazy_stubs_of(&mut self, plugin: &EntryId) {
        self.lazy.retain(|_, (p, _)| p != plugin);
    }
}

impl crate::host::KeyCommandReads for CommandStoreHost {
    fn key_commands(&self, buffer: hume_core::BufferId) -> Vec<crate::host::KeyCommand> {
        self.inner.key_commands(buffer)
    }
}

impl CommandDispatch for CommandStoreHost {
    fn run_command_sync(
        &mut self,
        name: &str,
        pane: PaneRef,
        call: crate::host::NativeCall,
        _standing: crate::Standing,
    ) -> Result<bool, crate::host::CommandRefused> {
        self.native_calls.push((name.to_owned(), pane, call));
        Ok(true)
    }
    fn queue_command_as_key(
        &mut self,
        pane: crate::host::FocusedHandle,
        name: &str,
        standing: crate::Standing,
    ) -> Result<(), crate::host::CommandRefused> {
        self.inner.queue_command_as_key(pane, name, standing)
    }
}

impl DispatchGroup for CommandStoreHost {
    fn open_dispatch_group(&mut self) {
        self.inner.open_dispatch_group();
    }
    fn close_dispatch_group(&mut self) {
        self.inner.close_dispatch_group();
    }
}

/// Like [`NullHost`], plus an LSP capability that knows no server, buffer or
/// position: every read answers "nothing", and the two methods that must hand
/// something back (`track_position`, `lsp_location_places`) return `Err`. For
/// tests of a builtin's own decoding and fallbacks once the capability is
/// present.
#[derive(Default)]
pub(crate) struct EmptyLspHost {
    inner: NullHost,
    supersede_keys: crate::host::SupersedeKeys,
}

impl EditorHost for EmptyLspHost {
    fn cursor(&mut self) -> &mut dyn CursorHost {
        &mut self.inner
    }
    fn commands(&mut self) -> &mut dyn CommandHost {
        &mut self.inner
    }
    fn language(&mut self) -> &mut dyn LanguageHost {
        &mut self.inner
    }
    fn settings(&mut self) -> &mut dyn SettingsHost {
        &mut self.inner
    }
    fn buffers(&mut self) -> &mut dyn BufferHost {
        &mut self.inner
    }
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
        &mut self.inner
    }
    fn events(&mut self) -> &mut dyn EventHost {
        &mut self.inner
    }
    fn lsp(&mut self) -> Option<&mut dyn LspHost> {
        Some(self)
    }
}

impl LspRegistryReads for EmptyLspHost {
    fn lsp_method_feature(&self, _method: &str) -> Option<hume_core::LspFeature> {
        None
    }
    fn lsp_server_claim(&self, _name: &hume_core::ServerName) -> hume_core::Claim {
        hume_core::Claim::default()
    }
    fn new_supersede_key(&mut self) -> crate::host::SupersedeKey {
        self.supersede_keys.mint()
    }
    fn lsp_language_lists(&self, _language: &str) -> hume_core::LanguageLists {
        hume_core::LanguageLists::default()
    }
}

impl LspReads for EmptyLspHost {
    fn lsp_capabilities(
        &self,
        _server: hume_lsp::backend::ServerId,
    ) -> Option<std::sync::Arc<serde_json::Value>> {
        None
    }
    fn lsp_capability(
        &self,
        _server: hume_lsp::backend::ServerId,
        _query: crate::types::CapabilityQuery<'_>,
    ) -> Option<std::sync::Arc<serde_json::Value>> {
        None
    }
    fn lsp_servers(&self, _bid: BufferId) -> Result<Vec<crate::ServerRef>, String> {
        Ok(Vec::new())
    }
    fn lsp_route(
        &self,
        _bid: BufferId,
        _feature: Option<hume_core::LspFeature>,
        _method: Option<&str>,
    ) -> Result<crate::LspRoute, String> {
        Ok(crate::LspRoute::Unavailable(
            "EmptyLspHost: no servers".to_string(),
        ))
    }
    fn lsp_server_status(&self) -> Vec<crate::types::LspServerStatusEntry> {
        Vec::new()
    }
    fn lsp_position_params(&self, _pane: ShownHandle) -> Result<PositionParams, String> {
        Err("EmptyLspHost: lsp_position_params not available".into())
    }
    fn tracked_position_params(&self, _token: HostToken) -> Option<PositionParams> {
        None
    }
    fn lsp_primary_range_params(&self, _pane: ShownHandle) -> Result<RangeParams, String> {
        Err("EmptyLspHost: lsp_primary_range_params not available".into())
    }
    fn lsp_linewise_ranges_params(&self, _pane: ShownHandle) -> Result<RangesParams, String> {
        Err("EmptyLspHost: lsp_linewise_ranges_params not available".into())
    }
    fn lsp_location_places(
        &self,
        _locs: &[(
            crate::json::JsonHandle,
            hume_rope::position_encoding::PositionEncoding,
        )],
    ) -> Result<Vec<LocationPlace>, String> {
        Err("EmptyLspHost: lsp_location_places not available".into())
    }
}

impl LspWrites for EmptyLspHost {
    fn track_position(&mut self, _pane: ShownHandle) -> Result<HostToken, String> {
        Err("EmptyLspHost: track_position not available".into())
    }
    fn untrack_position(&mut self, _token: HostToken) {}
    fn keep_tracked_position(&mut self, _token: HostToken) {}
    fn hold_tracked_position(&mut self, _token: HostToken) -> Option<TrackedHold> {
        None
    }
}
