//! [`RecordingHost`]: an [`EditorHost`] over canned state that records each
//! call a native makes on it, in order, as data a test reads.
//!
//! It embeds a [`NullHost`] and delegates every capability it does not
//! implement to it, whose mutators refuse. It implements the capability
//! traits the natives under test reach.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use hume_core::{
    AnswerEnd, BufferId, BufferOptionWrite, ConfigOrigin, GrammarSource, HostToken,
    LanguageOptionText, OnUnsaved, OptionInput, OptionValue, OptionalQuery, PaneHandle, PaneId,
    ScopeStyleInput, TimerId, TimerIds,
};
use hume_editing::hunk::{ChangeHunk, text_hunks};
use hume_editing::text::BufferText;
use hume_platform::path::{AbsolutePath, display_form, relative_to};
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;
use hume_rope::position_encoding::PositionEncoding;
use termina::event::KeyEvent;

use super::null_host::{CommandStoreHost, NullHost};
use crate::Callback;
use crate::GrammarReg;
use crate::attribution::EntryId;
use crate::builtins::lsp::LSP_NOTIFICATION_EVENT;
use crate::host::{
    BufferHost, Captures, CharTextEdit, CommandHost, CompletionHost, CursorHost, DiffHost,
    EditHost, EditorHost, EmittedWord, EventHost, FocusedHandle, LanguageHost, PasteAudience,
    PasteQuestion, RegisterHost, SelectionInfo, SettingsHost, ShownHandle, StoredLanguage,
    SyntaxHost, TimerHost, UndoNode, ViewportLines, WireTextEdit,
};

/// The event the recording host's pastes name: a three-argument event the
/// null host knows, as the `on-paste` handlers take `(pane text replaced)`.
pub(crate) const PASTE_EVENT: &str = LSP_NOTIFICATION_EVENT;

/// A call a native made on the host.
#[derive(Debug, PartialEq)]
pub(crate) enum Call {
    SetGlobalOption {
        key: String,
        value: OptionInput,
        origin: ConfigOrigin,
    },
    SetBufferOption {
        key: String,
        value: OptionInput,
        buffer: BufferId,
        origin: ConfigOrigin,
    },
    SetScopeStyles {
        styles: Vec<ScopeStyleInput>,
        origin: ConfigOrigin,
    },
    ReadRegister(char),
    WriteRegister(char, Vec<String>),
    ScheduleTimer {
        timer: TimerId,
        ms: u64,
    },
    CancelTimer(TimerId),
    OpenBuffer(AbsolutePath),
    CloseBuffer {
        buffer: BufferId,
        on_unsaved: OnUnsaved,
    },
    SwitchToBuffer {
        pane: PaneHandle,
        target: BufferId,
    },
    ShowReadOnlyBuffer {
        pane: PaneHandle,
        name: String,
        text: String,
    },
    CompletionEmit {
        id: HostToken,
        parts: Vec<serde_json::Value>,
        incomplete: bool,
        end: AnswerEnd,
        word: EmittedWord,
    },
    ApplyTextEdits {
        pane: PaneHandle,
        edits: Vec<WireTextEdit>,
        expect_generation: Option<u64>,
    },
    ApplyWorkspaceEdit {
        pane: PaneHandle,
        edit: serde_json::Value,
        encoding: PositionEncoding,
        expect_generation: Option<u64>,
    },
    EditText {
        pane: PaneHandle,
        edits: Vec<CharTextEdit>,
        expect_generation: Option<u64>,
    },
    GotoLocationValue {
        pane: PaneHandle,
        loc: serde_json::Value,
        encoding: PositionEncoding,
    },
    GotoLocationPath {
        pane: PaneHandle,
        path: AbsolutePath,
        line: usize,
        char_col: usize,
    },
    GotoLocationBuffer {
        pane: PaneHandle,
        target: BufferId,
        char_offset: usize,
    },
    GotoRevision {
        pane: PaneHandle,
        revision: usize,
    },
    InsertKey {
        pane: PaneHandle,
        key: KeyEvent,
    },
    PasteText {
        pane: PaneHandle,
        values: Vec<String>,
    },
    ApplyPaste(Vec<Option<String>>),
    AttachGrammar {
        grammar: GrammarFiles,
        origin: ConfigOrigin,
    },
    SyntaxCaptures {
        buffer: BufferId,
        language: String,
        query: String,
        ranges: Vec<ExclusiveRange<ContentLine>>,
    },
    ParsedTextCaptures {
        parsed: HostToken,
        language: String,
        query: String,
    },
    FoldStart {
        pane: PaneHandle,
        line: ContentLine,
    },
    CompletionAccept(usize),
    CompletionDismiss,
}

/// The files a grammar loads from, as a host is given them.
#[derive(Debug, PartialEq)]
pub(crate) struct GrammarFiles {
    pub(crate) name: String,
    pub(crate) library: PathBuf,
    pub(crate) symbol: String,
    pub(crate) highlights: PathBuf,
    /// The optional queries with a file, in the order of
    /// [`OptionalQuery::ALL`].
    pub(crate) queries: Vec<(OptionalQuery, PathBuf)>,
}

impl GrammarFiles {
    /// The files `source` names for the grammar of `name`.
    pub(crate) fn of(name: &str, source: &GrammarSource) -> Self {
        Self {
            name: name.to_owned(),
            library: source.path.clone(),
            symbol: source.symbol.clone(),
            highlights: source.queries.highlights().to_path_buf(),
            queries: OptionalQuery::ALL
                .into_iter()
                .filter_map(|kind| Some((kind, source.queries.get(kind)?.to_path_buf())))
                .collect(),
        }
    }
}

/// A paste a native command parks for its `on-paste` handlers.
#[derive(Clone)]
pub(crate) struct ParkedPaste {
    /// The pane the paste lands in.
    pub(crate) pane: PaneHandle,
    /// The text to paste and the text it replaces, per selection.
    pub(crate) requests: Vec<(String, Option<String>)>,
}

/// A timer that has been scheduled and is neither due nor cancelled.
struct Pending {
    timer: TimerId,
    due: Duration,
    callback: Callback,
}

/// A buffer the recording host has open.
pub(crate) struct CannedBuffer {
    pub(crate) id: BufferId,
    /// `None` for a buffer with no file.
    pub(crate) path: Option<AbsolutePath>,
    pub(crate) name: String,
    pub(crate) dirty: bool,
    pub(crate) read_only: bool,
    /// The language the buffer stores.
    pub(crate) language: Option<String>,
    /// The live text.
    pub(crate) text: BufferText,
    /// The texts the buffer held before each edit [`RecordingHost::edit`]
    /// made, oldest first: revision `n` of its undo history is `history[n]`.
    history: Vec<BufferText>,
    /// What the undo tree reads.
    pub(crate) undo_tree: Vec<UndoNode>,
}

pub(crate) struct RecordingHost {
    null: NullHost,
    /// What the natives called, in order.
    pub(crate) calls: Vec<Call>,
    buffer_ids: slotmap::SlotMap<BufferId, ()>,
    pane_ids: slotmap::SlotMap<PaneId, ()>,
    /// The open buffers, in open order. [`Self::new`] opens one.
    pub(crate) buffers: Vec<CannedBuffer>,
    /// The open panes, each showing its own buffer. The first is the focused
    /// pane, and a buffer's panes are listed in this order. [`Self::new`]
    /// opens one on the first buffer.
    pub(crate) panes: Vec<PaneHandle>,
    /// The selections of every pane.
    pub(crate) selections: Vec<SelectionInfo>,
    /// The line of every pane's primary cursor.
    pub(crate) cursor_line: ContentLine,
    /// The symbol under every pane's cursor.
    pub(crate) symbol: String,
    /// The lines every pane shows.
    pub(crate) viewport: ExclusiveRange<ContentLine>,
    /// What `buffer_viewport_ranges` answers for every buffer: the ranges,
    /// then the headers.
    pub(crate) viewports: (
        Vec<ExclusiveRange<ContentLine>>,
        Vec<ExclusiveRange<ContentLine>>,
    ),
    /// What `selections_linewise` answers.
    pub(crate) linewise: bool,
    /// What `selections_charwise` answers.
    pub(crate) charwise: bool,
    /// The global options a read finds, by key.
    pub(crate) options: BTreeMap<String, OptionValue>,
    /// The per-buffer options a read finds, by buffer and key.
    pub(crate) buffer_options: BTreeMap<(BufferId, String), OptionValue>,
    /// The registers a read finds.
    pub(crate) registers: BTreeMap<char, Vec<String>>,
    /// The command registry: its natives, and the calls made on them.
    pub(crate) commands: CommandStoreHost,
    /// The native commands that park a paste, and the paste each parks.
    pub(crate) pasting: BTreeMap<String, ParkedPaste>,
    /// The paste the last native command parked.
    parked: Option<ParkedPaste>,
    /// The paste whose handlers are being asked.
    finishing: Option<ParkedPaste>,
    /// How many buffers `apply_workspace_edit` reports it modified.
    pub(crate) buffers_modified: usize,
    /// Whether a `goto_location_*` finds its place gone.
    pub(crate) place_gone: bool,
    /// The grammars `check_grammar` was asked to load, which it answers `Ok`
    /// for. It takes `&self`, so the record is behind a cell.
    pub(crate) checked: RefCell<Vec<GrammarFiles>>,
    /// The languages that have a grammar.
    pub(crate) grammars: Vec<String>,
    /// What every query over a syntax tree captures.
    pub(crate) captures: Captures,
    /// The lines a fold starts on.
    pub(crate) folds: Vec<ContentLine>,
    /// The items the ranked view of the completion session holds.
    pub(crate) completion_items: Vec<serde_json::Value>,
    timer_ids: TimerIds,
    /// Where the timer wheel's clock is: what [`Self::advance`] has moved it
    /// to.
    now: Duration,
    pending: Vec<Pending>,
}

impl RecordingHost {
    /// A host with one open buffer, an unsaved `*scratch*`, and the pane
    /// that shows it.
    pub(crate) fn new() -> Self {
        let mut host = Self {
            null: NullHost,
            calls: Vec::new(),
            buffer_ids: slotmap::SlotMap::with_key(),
            pane_ids: slotmap::SlotMap::with_key(),
            buffers: Vec::new(),
            panes: Vec::new(),
            selections: Vec::new(),
            cursor_line: ContentLine::default(),
            symbol: String::new(),
            viewport: ExclusiveRange::new(ContentLine::default(), ContentLine::default()),
            viewports: (Vec::new(), Vec::new()),
            linewise: false,
            charwise: true,
            options: BTreeMap::new(),
            buffer_options: BTreeMap::new(),
            registers: BTreeMap::new(),
            commands: CommandStoreHost::default(),
            pasting: BTreeMap::new(),
            parked: None,
            finishing: None,
            buffers_modified: 0,
            place_gone: false,
            checked: RefCell::default(),
            grammars: Vec::new(),
            captures: Captures {
                names: Vec::new(),
                matches: Vec::new(),
            },
            folds: Vec::new(),
            completion_items: Vec::new(),
            timer_ids: TimerIds::default(),
            now: Duration::ZERO,
            pending: Vec::new(),
        };
        let scratch = host.open_buffer_named("*scratch*");
        host.open_pane(scratch);
        host
    }

    /// Opens an unsaved buffer called `name`, which stores no language.
    pub(crate) fn open_buffer_named(&mut self, name: &str) -> BufferId {
        let id = self.buffer_ids.insert(());
        self.buffers.push(CannedBuffer {
            id,
            path: None,
            name: name.to_owned(),
            dirty: false,
            read_only: false,
            language: None,
            text: BufferText::from(""),
            history: Vec::new(),
            undo_tree: Vec::new(),
        });
        id
    }

    /// Replaces the text of `buffer` with `content` as an edit does: the
    /// text it held becomes the next revision of its history and the new
    /// text the next generation.
    pub(crate) fn edit(&mut self, buffer: BufferId, content: &str) {
        let canned = self
            .buffers
            .iter_mut()
            .find(|canned| canned.id == buffer)
            .expect("the buffer is open");
        let next = canned.text.replaced_with(content);
        canned
            .history
            .push(std::mem::replace(&mut canned.text, next));
    }

    /// Opens a pane that shows `buffer`, after the panes open now.
    pub(crate) fn open_pane(&mut self, buffer: BufferId) -> PaneHandle {
        let pane = PaneHandle::with_pane(buffer, self.pane_ids.insert(()));
        self.panes.push(pane);
        pane
    }

    /// The buffer [`Self::new`] opened.
    pub(crate) fn first_buffer(&self) -> BufferId {
        self.buffers[0].id
    }

    /// The focused pane.
    pub(crate) fn pane(&self) -> PaneHandle {
        self.panes[0]
    }

    fn canned(&self, id: BufferId) -> Option<&CannedBuffer> {
        self.buffers.iter().find(|buffer| buffer.id == id)
    }

    /// `pane`'s handle when it is one of the open panes, as the editor checks
    /// a pane a method acts through.
    fn shown(&self, pane: ShownHandle) -> Result<PaneHandle, String> {
        #[allow(clippy::disallowed_methods)]
        let pane = pane.handle();
        self.showing(pane)
    }

    fn showing(&self, pane: PaneHandle) -> Result<PaneHandle, String> {
        if pane.pane().is_some() && self.panes.contains(&pane) {
            Ok(pane)
        } else {
            Err("the pane does not show the buffer".to_owned())
        }
    }

    /// `pane`'s handle when it is the focused pane, as the editor checks a
    /// pane a method acts through while the focused pane owns the state.
    fn focused(&self, pane: FocusedHandle) -> Result<PaneHandle, String> {
        #[allow(clippy::disallowed_methods)]
        let pane = pane.handle();
        self.showing(pane)?;
        if pane == self.pane() {
            Ok(pane)
        } else {
            Err("the pane is not focused".to_owned())
        }
    }

    /// The timers scheduled and neither fired nor cancelled, soonest first.
    pub(crate) fn live_timers(&self) -> Vec<TimerId> {
        let mut live: Vec<&Pending> = self.pending.iter().collect();
        live.sort_by_key(|pending| pending.due);
        live.into_iter().map(|pending| pending.timer).collect()
    }

    /// Moves the timer wheel's clock forward by `by` and hands back the
    /// callbacks that came due, in the order they were due, each with the
    /// timer it was scheduled as.
    pub(crate) fn advance(&mut self, by: Duration) -> Vec<(TimerId, Callback)> {
        self.now += by;
        let (mut due, pending): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|pending| pending.due <= self.now);
        self.pending = pending;
        due.sort_by_key(|pending| pending.due);
        due.into_iter()
            .map(|pending| (pending.timer, pending.callback))
            .collect()
    }
}

impl EditorHost for RecordingHost {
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
    fn events(&mut self) -> &mut dyn EventHost {
        &mut self.null
    }
    fn registers(&mut self) -> Option<&mut dyn RegisterHost> {
        Some(self)
    }
    fn diff(&mut self) -> Option<&mut dyn DiffHost> {
        Some(self)
    }
    fn timers(&mut self) -> Option<&mut dyn TimerHost> {
        Some(self)
    }
    fn completions(&mut self) -> Option<&mut dyn CompletionHost> {
        Some(self)
    }
    fn syntax(&mut self) -> Option<&mut dyn SyntaxHost> {
        Some(self)
    }
    fn edits(&mut self) -> Option<&mut dyn EditHost> {
        Some(self)
    }
    fn permit_plugin_activation(&mut self, plugin: &EntryId) -> Result<(), String> {
        self.null.permit_plugin_activation(plugin)
    }
}

impl SettingsHost for RecordingHost {
    fn set_global_option(
        &mut self,
        key: &str,
        value: OptionInput,
        origin: ConfigOrigin,
    ) -> Result<(), String> {
        self.calls.push(Call::SetGlobalOption {
            key: key.to_owned(),
            value,
            origin,
        });
        Ok(())
    }

    fn set_buffer_option(
        &mut self,
        key: &str,
        value: OptionInput,
        bid: BufferId,
        origin: ConfigOrigin,
    ) -> Result<BufferOptionWrite, String> {
        let write = match (key, &value) {
            ("language", OptionInput::Value(OptionValue::Str(name))) => {
                BufferOptionWrite::Language(LanguageOptionText::decode(name).map(str::to_owned))
            }
            _ => BufferOptionWrite::Applied,
        };
        self.calls.push(Call::SetBufferOption {
            key: key.to_owned(),
            value,
            buffer: bid,
            origin,
        });
        Ok(write)
    }

    fn set_scope_styles(
        &mut self,
        styles: Vec<ScopeStyleInput>,
        origin: ConfigOrigin,
    ) -> Result<(), String> {
        self.calls.push(Call::SetScopeStyles { styles, origin });
        Ok(())
    }

    fn get_global_option(&self, key: &str) -> Result<OptionValue, String> {
        self.options
            .get(key)
            .cloned()
            .ok_or_else(|| format!("unknown option '{key}'"))
    }

    fn get_buffer_option(&self, key: &str, bid: BufferId) -> Result<OptionValue, String> {
        self.buffer_options
            .get(&(bid, key.to_owned()))
            .or_else(|| self.options.get(key))
            .cloned()
            .ok_or_else(|| format!("unknown option '{key}'"))
    }

    fn script_command_budget_ms(&self) -> u64 {
        self.null.script_command_budget_ms()
    }
}

impl RegisterHost for RecordingHost {
    fn read_register(&mut self, name: char) -> Option<Vec<String>> {
        self.calls.push(Call::ReadRegister(name));
        self.registers.get(&name).cloned()
    }

    fn write_register(&mut self, name: char, values: Vec<String>) {
        self.calls.push(Call::WriteRegister(name, values.clone()));
        self.registers.insert(name, values);
    }
}

impl TimerHost for RecordingHost {
    fn schedule_timer(&mut self, ms: u64, thunk: Callback) -> Option<TimerId> {
        let timer = self.timer_ids.mint();
        self.calls.push(Call::ScheduleTimer { timer, ms });
        self.pending.push(Pending {
            timer,
            due: self.now + Duration::from_millis(ms),
            callback: thunk,
        });
        Some(timer)
    }

    fn cancel_timer(&mut self, timer: TimerId) {
        self.calls.push(Call::CancelTimer(timer));
        self.pending.retain(|pending| pending.timer != timer);
    }
}

impl CompletionHost for RecordingHost {
    fn completion_emit(
        &mut self,
        id: HostToken,
        parts: Vec<crate::json::JsonHandle>,
        incomplete: bool,
        end: AnswerEnd,
        word: EmittedWord,
    ) -> Result<bool, String> {
        self.calls.push(Call::CompletionEmit {
            id,
            parts: parts.iter().map(|part| part.value().clone()).collect(),
            incomplete,
            end,
            word,
        });
        Ok(true)
    }

    fn completion_top(&self, n: usize) -> Vec<serde_json::Value> {
        self.completion_items.iter().take(n).cloned().collect()
    }

    fn completion_accept(&mut self, idx: usize) -> Result<(), String> {
        self.calls.push(Call::CompletionAccept(idx));
        Ok(())
    }

    fn completion_dismiss(&mut self) -> Result<(), String> {
        self.calls.push(Call::CompletionDismiss);
        Ok(())
    }
}

impl LanguageHost for RecordingHost {
    fn attach_grammar(&mut self, reg: &GrammarReg) -> Result<bool, String> {
        self.calls.push(Call::AttachGrammar {
            grammar: GrammarFiles::of(&reg.name, &reg.source),
            origin: reg.origin,
        });
        Ok(true)
    }

    fn check_grammar(&self, name: &str, source: &GrammarSource) -> Result<(), String> {
        self.checked
            .borrow_mut()
            .push(GrammarFiles::of(name, source));
        Ok(())
    }

    fn has_grammar(&self, language: &str) -> bool {
        self.grammars.iter().any(|grammar| grammar == language)
    }

    fn parsed_text_captures(
        &mut self,
        parsed: HostToken,
        language: &str,
        query: &str,
    ) -> Result<Captures, String> {
        self.calls.push(Call::ParsedTextCaptures {
            parsed,
            language: language.to_owned(),
            query: query.to_owned(),
        });
        Ok(self.captures.clone())
    }
}

impl SyntaxHost for RecordingHost {
    fn syntax_captures(
        &mut self,
        bid: BufferId,
        language: &str,
        query: &str,
        ranges: &[ExclusiveRange<ContentLine>],
    ) -> Result<Captures, String> {
        self.calls.push(Call::SyntaxCaptures {
            buffer: bid,
            language: language.to_owned(),
            query: query.to_owned(),
            ranges: ranges.to_vec(),
        });
        Ok(self.captures.clone())
    }

    fn fold_start(&mut self, pane: ShownHandle, line: ContentLine) -> Result<bool, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::FoldStart { pane, line });
        Ok(self.folds.contains(&line))
    }
}

impl CursorHost for RecordingHost {
    fn buffer_cursor_line(&self, pane: ShownHandle) -> Result<ContentLine, String> {
        self.shown(pane)?;
        Ok(self.cursor_line)
    }
    fn buffer_selections(&self, pane: ShownHandle) -> Result<Vec<SelectionInfo>, String> {
        self.shown(pane)?;
        Ok(self.selections.clone())
    }
    fn symbol_under_cursor(&self, pane: ShownHandle) -> Result<String, String> {
        self.shown(pane)?;
        Ok(self.symbol.clone())
    }
    fn selections_linewise(&self, pane: ShownHandle) -> Result<bool, String> {
        self.shown(pane)?;
        Ok(self.linewise)
    }
    fn selections_charwise(&self, pane: ShownHandle) -> Result<bool, String> {
        self.shown(pane)?;
        Ok(self.charwise)
    }
}

impl BufferHost for RecordingHost {
    fn buffer_ids(&self) -> Vec<BufferId> {
        self.buffers.iter().map(|buffer| buffer.id).collect()
    }
    fn panes(&self) -> Vec<PaneHandle> {
        self.panes.clone()
    }
    fn focused_pane(&self) -> PaneHandle {
        self.pane()
    }
    fn buffer_panes(&self, id: BufferId) -> Vec<PaneHandle> {
        self.panes
            .iter()
            .copied()
            .filter(|pane| pane.buffer() == id)
            .collect()
    }
    fn pane_live(&self, pane: PaneHandle) -> bool {
        pane.pane().is_some() && self.panes.contains(&pane)
    }
    fn buffer_exists(&self, id: BufferId) -> bool {
        self.canned(id).is_some()
    }
    fn buffer_path(&self, id: BufferId) -> Option<AbsolutePath> {
        self.canned(id)?.path.clone()
    }
    fn buffer_display_path(
        &self,
        id: BufferId,
        relative_to_base: Option<&AbsolutePath>,
    ) -> Option<String> {
        let path = self.canned(id)?.path.as_ref()?;
        Some(
            relative_to_base
                .and_then(|base| relative_to(path, base))
                .map_or_else(|| display_form(path), |inside| inside.display().to_string()),
        )
    }
    fn buffer_display_name(&self, id: BufferId) -> Option<String> {
        Some(self.canned(id)?.name.clone())
    }
    fn buffer_is_dirty(&self, id: BufferId) -> Option<bool> {
        Some(self.canned(id)?.dirty)
    }
    fn buffer_is_read_only(&self, id: BufferId) -> Option<bool> {
        Some(self.canned(id)?.read_only)
    }
    fn buffer_stored_language(&self, id: BufferId) -> StoredLanguage {
        StoredLanguage {
            name: self.canned(id).and_then(|buffer| buffer.language.clone()),
            ..StoredLanguage::default()
        }
    }
    fn buffer_visible_to(&self, id: BufferId, visibility: &crate::BufferVisibility) -> bool {
        self.canned(id)
            .is_some_and(|buffer| visibility.sees(buffer.language.as_deref()))
    }
    fn cwd(&self) -> AbsolutePath {
        self.null.cwd()
    }
    fn search_path(&self) -> Option<OsString> {
        self.null.search_path()
    }
    fn set_cwd(&mut self, path: &AbsolutePath) -> Result<AbsolutePath, String> {
        self.null.set_cwd(path)
    }
    fn open_buffer(&mut self, path: &AbsolutePath) -> Result<BufferId, String> {
        self.calls.push(Call::OpenBuffer(path.clone()));
        if let Some(open) = self
            .buffers
            .iter()
            .find(|buffer| buffer.path.as_ref() == Some(path))
        {
            return Ok(open.id);
        }
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let id = self.open_buffer_named(&name);
        let opened = self.buffers.last_mut().expect("the buffer was just opened");
        opened.path = Some(path.clone());
        Ok(id)
    }
    fn close_buffer(&mut self, id: BufferId, on_unsaved: OnUnsaved) -> Result<(), String> {
        self.calls.push(Call::CloseBuffer {
            buffer: id,
            on_unsaved,
        });
        Ok(())
    }
    fn switch_to_buffer(
        &mut self,
        pane: ShownHandle,
        target: BufferId,
    ) -> Result<PaneHandle, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::SwitchToBuffer { pane, target });
        Ok(pane)
    }
    fn show_read_only_buffer(
        &mut self,
        pane: ShownHandle,
        name: &str,
        text: &str,
    ) -> Result<PaneHandle, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::ShowReadOnlyBuffer {
            pane,
            name: name.to_owned(),
            text: text.to_owned(),
        });
        Ok(pane)
    }
    fn live_text(&self, id: BufferId) -> Option<BufferText> {
        Some(self.canned(id)?.text.clone())
    }
    fn word_search_pattern(&self, id: BufferId, word: &str) -> Option<String> {
        self.canned(id)?;
        Some(format!("\\b{word}\\b"))
    }
    fn buffer_undo_tree(&self, id: BufferId) -> Option<Vec<UndoNode>> {
        Some(self.canned(id)?.undo_tree.clone())
    }
    fn viewport_range(&mut self, pane: ShownHandle) -> Result<ExclusiveRange<ContentLine>, String> {
        self.shown(pane)?;
        Ok(self.viewport)
    }
    fn buffer_viewport_ranges(&mut self, _id: BufferId) -> ViewportLines {
        ViewportLines {
            ranges: self.viewports.0.clone(),
            headers: self.viewports.1.clone(),
        }
    }
}

impl DiffHost for RecordingHost {
    fn revision_diff(&self, bid: BufferId, revision: usize) -> Result<Vec<ChangeHunk>, String> {
        let canned = self.canned(bid).ok_or("the buffer is not open")?;
        let old = canned
            .history
            .get(revision)
            .ok_or_else(|| format!("revision {revision} is not in the history"))?;
        Ok(text_hunks(&old.content(), &canned.text.content()))
    }

    fn changes_since(
        &self,
        bid: BufferId,
        generation: u64,
    ) -> Result<Option<Vec<ChangeHunk>>, String> {
        let canned = self.canned(bid).ok_or("the buffer is not open")?;
        if canned.text.generation() == generation {
            return Ok(Some(Vec::new()));
        }
        Ok(canned
            .history
            .iter()
            .find(|old| old.generation() == generation)
            .map(|old| text_hunks(&old.content(), &canned.text.content())))
    }
}

impl CommandHost for RecordingHost {
    fn command_is_native(&self, name: &str) -> Result<bool, String> {
        self.commands.command_is_native(name)
    }
    fn run_command_sync(
        &mut self,
        name: &str,
        pane: PaneHandle,
        call: crate::host::NativeCall,
    ) -> Result<bool, String> {
        let ran = self.commands.run_command_sync(name, pane, call)?;
        if let Some(paste) = self.pasting.get(name) {
            self.parked = Some(paste.clone());
        }
        Ok(ran)
    }
    fn open_dispatch_group(&mut self) {
        self.commands.open_dispatch_group();
    }
    fn close_dispatch_group(&mut self) {
        self.commands.close_dispatch_group();
    }
    fn command_holder(&self, name: &str) -> Option<crate::host::CommandHolder> {
        self.commands.command_holder(name)
    }
    fn register_command(&mut self, def: crate::types::ScriptCmdDef) -> Result<(), String> {
        self.commands.register_command(def)
    }
    fn register_typed_command(
        &mut self,
        def: crate::types::ScriptTypedCmdDef,
    ) -> Result<(), String> {
        self.commands.register_typed_command(def)
    }
    fn defined_command(&self, name: &str) -> Option<crate::command_procs::CommandProc> {
        self.commands.defined_command(name)
    }
    fn unregister_commands_registered_in(&mut self, activation: &EntryId) {
        self.commands.unregister_commands_registered_in(activation);
    }
    fn register_lazy_commands(
        &mut self,
        plugin: &EntryId,
        commands: &[String],
        typed_commands: &[String],
    ) -> Result<(), String> {
        self.commands
            .register_lazy_commands(plugin, commands, typed_commands)
    }
    fn lazy_command_owner(&self, name: &str) -> Option<EntryId> {
        self.commands.lazy_command_owner(name)
    }
    fn lazy_mappable_command_owner(&self, name: &str) -> Option<EntryId> {
        self.commands.lazy_mappable_command_owner(name)
    }
    fn unregister_lazy_stubs_of(&mut self, plugin: &EntryId) {
        self.commands.unregister_lazy_stubs_of(plugin);
    }
}

impl EditHost for RecordingHost {
    fn apply_text_edits(
        &mut self,
        pane: PaneHandle,
        edits: Vec<WireTextEdit>,
        expect_gen: Option<u64>,
    ) -> Result<(), String> {
        self.calls.push(Call::ApplyTextEdits {
            pane,
            edits,
            expect_generation: expect_gen,
        });
        Ok(())
    }

    fn apply_workspace_edit(
        &mut self,
        pane: PaneHandle,
        edit: &serde_json::Value,
        encoding: PositionEncoding,
        expect_gen: Option<u64>,
    ) -> Result<usize, String> {
        self.calls.push(Call::ApplyWorkspaceEdit {
            pane,
            edit: edit.clone(),
            encoding,
            expect_generation: expect_gen,
        });
        Ok(self.buffers_modified)
    }

    fn goto_location_value(
        &mut self,
        pane: ShownHandle,
        loc: &serde_json::Value,
        encoding: PositionEncoding,
    ) -> Result<Option<PaneHandle>, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::GotoLocationValue {
            pane,
            loc: loc.clone(),
            encoding,
        });
        Ok((!self.place_gone).then_some(pane))
    }

    fn goto_location_path(
        &mut self,
        pane: ShownHandle,
        path: AbsolutePath,
        line: usize,
        char_col: usize,
    ) -> Result<Option<PaneHandle>, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::GotoLocationPath {
            pane,
            path,
            line,
            char_col,
        });
        Ok((!self.place_gone).then_some(pane))
    }

    fn goto_location_buffer(
        &mut self,
        pane: ShownHandle,
        target: BufferId,
        char_offset: usize,
    ) -> Result<PaneHandle, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::GotoLocationBuffer {
            pane,
            target,
            char_offset,
        });
        Ok(pane)
    }

    fn goto_revision(&mut self, pane: ShownHandle, revision: usize) -> Result<(), String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::GotoRevision { pane, revision });
        Ok(())
    }

    fn insert_key(&mut self, pane: FocusedHandle, key: KeyEvent) -> Result<(), String> {
        let pane = self.focused(pane)?;
        self.calls.push(Call::InsertKey { pane, key });
        Ok(())
    }

    fn paste_text(&mut self, pane: FocusedHandle, values: Vec<String>) -> Result<(), String> {
        let pane = self.focused(pane)?;
        self.parked = Some(ParkedPaste {
            pane,
            requests: values.iter().map(|text| (text.clone(), None)).collect(),
        });
        self.calls.push(Call::PasteText { pane, values });
        Ok(())
    }

    fn start_paste_finish(&mut self) -> bool {
        if self.finishing.is_some() {
            return false;
        }
        self.finishing = self.parked.take();
        self.finishing.is_some()
    }

    fn paste_audience(&mut self) -> Option<PasteAudience> {
        self.finishing.as_ref().map(|_| PasteAudience {
            event: PASTE_EVENT,
            language: None,
        })
    }

    fn paste_question(&mut self) -> Option<PasteQuestion> {
        self.finishing.as_ref().map(|paste| PasteQuestion {
            pane: paste.pane,
            requests: paste.requests.clone(),
        })
    }

    fn apply_paste(&mut self, answers: Vec<Option<String>>) -> Option<Result<(), String>> {
        self.finishing.take()?;
        self.calls.push(Call::ApplyPaste(answers));
        Some(Ok(()))
    }

    fn edit_text(
        &mut self,
        pane: PaneHandle,
        edits: Vec<CharTextEdit>,
        expect_gen: Option<u64>,
    ) -> Result<(), String> {
        self.calls.push(Call::EditText {
            pane,
            edits,
            expect_generation: expect_gen,
        });
        Ok(())
    }
}
