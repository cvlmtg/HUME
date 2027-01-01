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
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::keys::CanonicalKey;
use hume_core::{
    AnswerEnd, BufferId, BufferOptionWrite, BufferTarget, Claim, ConfigOrigin, DiagSeverity,
    GrammarSource, HostToken, LanguageLists, LanguageOptionText, LspFeature, NonEmpty, OnUnsaved,
    OptionInput, OptionValue, OptionalQuery, PaneId, PaneRef, PopupLayout, ScopeStyleInput,
    ServerName, Side, TimerId, TimerIds, TruncateEnd,
};
use hume_editing::hunk::{ChangeHunk, text_hunks};
use hume_editing::text::BufferText;
use hume_lsp::backend::ServerId;
use hume_platform::path::{AbsolutePath, display_form, relative_to};
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use hume_rope::position_encoding::PositionEncoding;

use super::null_host::{CommandStoreHost, EmptyLspHost, NullHost};
use crate::GrammarReg;
use crate::attribution::EntryId;
use crate::host::{
    BufferHost, BufferOptionReads, BufferOptionWrites, BufferReads, BufferWrites, CallTarget,
    Captures, CharTextEdit, CommandDispatch, CommandHost, CommandReads, CommandWrites,
    CompletionHost, CompletionReads, CompletionWrites, CursorHost, DecorationHost, DecorationReads,
    DecorationWrites, DiagnosticCounts, DiagnosticEntry, DiagnosticRange, DiffHost, DispatchGroup,
    DrawerItems, EditHost, EditWrites, EditorHost, EmittedWord, EventHost, FocusedHandle,
    LanguageHost, LanguageReads, LanguageWrites, LivePickerOpts, LocationPlace, LspHost, LspReads,
    LspRegistryReads, LspWrites, MarkedLines, PaneSplit, ParsedTextReads, PasteAudience,
    PasteQuestion, PasteReads, PickerBinding, PickerCommonOpts, PickerFeedMode, PickerOpts,
    PickerSourceOpts, PickerStep, PopupKind, PositionParams, RangeParams, RangesParams,
    RegisterHost, RegisterReads, RegisterWrites, RowDisplay, SelectionInfo, SetError, SettingsHost,
    SettingsReads, SettingsWrites, ShownHandle, StoredLanguage, SupersedeKey, SyntaxHost,
    TargetCol, TimerHost, TrackedFate, TrackedHold, UiHost, UiReads, UiWrites, UndoNode,
    ViewportLines, WireTextEdit, WorkspaceHost, WorkspaceReads, WorkspaceWrites,
};
use crate::host::{RunSubject, UntrustedFolder};
use crate::json::JsonHandle;
use crate::procedures::lsp::LSP_NOTIFICATION_EVENT;
use crate::types::{
    CapabilityQuery, ConcealOverlaps, ConcealSpec, LspRoute, LspServerStatusEntry, ScopedSpans,
    VirtualLineSpec,
};
use crate::{Callback, Rooted};
use crate::{DocPos, DocRange, DocUri, ServerRef};

/// The event the recording host's pastes name: a three-argument event the
/// null host knows, as the `on-paste` handlers take `(pane text replaced)`.
pub(crate) const PASTE_EVENT: &str = LSP_NOTIFICATION_EVENT;

/// A call a native made on the host.
#[derive(Debug, PartialEq)]
pub(crate) enum Call {
    AskTrust {
        buffer: BufferId,
    },
    SetGlobalOption {
        key: String,
        value: OptionInput,
        origin: ConfigOrigin,
    },
    SetBufferOption {
        key: String,
        value: OptionInput,
        buffer: BufferId,
        behalf: hume_core::Behalf,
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
        pane: PaneRef,
        target: BufferId,
    },
    ReadOnlyBuffer {
        name: String,
        text: String,
    },
    SplitPane {
        pane: PaneRef,
        target: BufferId,
        split: PaneSplit,
    },
    OpenTab {
        target: BufferId,
    },
    FocusPane {
        pane: PaneRef,
    },
    CompletionEmit {
        id: HostToken,
        parts: Vec<serde_json::Value>,
        incomplete: bool,
        end: AnswerEnd,
        word: EmittedWord,
    },
    ApplyTextEdits {
        target: BufferTarget,
        edits: Vec<WireTextEdit>,
        expect_generation: Option<u64>,
    },
    ApplyWorkspaceEdit {
        target: BufferTarget,
        edit: serde_json::Value,
        encoding: PositionEncoding,
        expect_generation: Option<u64>,
    },
    EditText {
        target: BufferTarget,
        edits: Vec<CharTextEdit>,
        expect_generation: Option<u64>,
    },
    GotoLocationValue {
        pane: PaneRef,
        loc: serde_json::Value,
        encoding: PositionEncoding,
    },
    GotoLocationPath {
        pane: PaneRef,
        path: AbsolutePath,
        line: usize,
        col: TargetCol,
    },
    GotoLocationBuffer {
        pane: PaneRef,
        target: BufferId,
        char_offset: usize,
    },
    GotoRevision {
        pane: PaneRef,
        revision: usize,
    },
    RunCommandAsKey {
        pane: PaneRef,
        name: String,
    },
    InsertKey {
        pane: PaneRef,
        key: CanonicalKey,
    },
    PasteText {
        pane: PaneRef,
        values: Vec<String>,
    },
    ApplyPaste(Vec<Option<String>>),
    AttachGrammar {
        grammar: GrammarFiles,
        origin: ConfigOrigin,
    },
    /// A grammar `check_grammar` was asked to load, which it answers `Ok`
    /// for.
    CheckGrammar(GrammarFiles),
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
        pane: PaneRef,
        line: ContentLine,
    },
    CompletionAccept(usize),
    CompletionDismiss,
    SetInlayHints {
        source: String,
        buffer: BufferId,
        hints: Vec<(usize, String, Side)>,
    },
    RegisterSignSource {
        source: String,
        buffer: BufferId,
        priority: i64,
    },
    UnregisterSignSource {
        source: String,
        buffer: BufferId,
    },
    SetSigns {
        source: String,
        buffer: BufferId,
        signs: Vec<(MarkedLines, String, String)>,
    },
    SetVirtualLines {
        source: String,
        buffer: BufferId,
        lines: Vec<(ContentLine, VirtualLineSpec)>,
    },
    SetExtraHighlights {
        source: String,
        buffer: BufferId,
        spans: ScopedSpans,
    },
    SetConceals {
        source: String,
        buffer: BufferId,
        entries: Vec<ConcealSpec>,
        overlaps: ConcealOverlaps,
    },
    SetEolText {
        source: String,
        buffer: BufferId,
        lines: Vec<(ContentLine, String, String)>,
        hide_on_insert_line: bool,
    },
    SetLineBackgrounds {
        source: String,
        buffer: BufferId,
        entries: Vec<(MarkedLines, String)>,
    },
    SetStatuslineText {
        source: String,
        buffer: BufferId,
        text: String,
    },
    BufferDiagnostics {
        buffer: BufferId,
        floor: Option<DiagSeverity>,
        range: Option<DiagnosticRange>,
    },
    LspMethodFeature(String),
    LspServers(BufferId),
    LspRoute {
        buffer: BufferId,
        feature: Option<LspFeature>,
        method: Option<String>,
    },
    LspCapabilities(ServerId),
    LspCapability {
        server: ServerId,
        feature: Option<LspFeature>,
        method: Option<String>,
    },
    LspPositionParams(PaneRef),
    LspPrimaryRangeParams(PaneRef),
    LspLinewiseRangesParams(PaneRef),
    TrackPosition(PaneRef),
    TrackedPositionParams(HostToken),
    KeepTrackedPosition(HostToken),
    UntrackPosition(HostToken),
    HoldTrackedPosition(HostToken),
    LspLocationPlaces(Vec<(JsonHandle, PositionEncoding)>),
    PickerFeed {
        token: HostToken,
        items: Vec<String>,
        replace: bool,
    },
    PickerSourceSpawn {
        token: HostToken,
        cmd: String,
        args: Vec<String>,
        cwd: PathBuf,
        nul: bool,
        ok_exit_codes: Vec<i32>,
    },
    PickerSourceStop(HostToken),
    Cwd,
    PromptShow {
        pane: PaneRef,
        label: String,
        prefill: String,
    },
    OnNextChar,
    PopupShow {
        pane: PaneRef,
        text: String,
        kind: PopupKind,
        layout: PopupLayout,
        lang: Option<String>,
    },
    PopupClose(HostToken),
    MenuShow {
        pane: PaneRef,
        items: Vec<RowDisplay>,
    },
    MenuClose(HostToken),
    DrawerShowList {
        pane: PaneRef,
        items: DrawerShown,
        selected: usize,
        truncate: TruncateEnd,
    },
    DrawerClose(HostToken),
    DrawerUpdateList {
        token: HostToken,
        items: DrawerShown,
        selected: Option<usize>,
    },
    DrawerSelection(HostToken),
    PickerShow {
        pane: PaneRef,
        items: Vec<String>,
        /// Each key spec, with whether its binding takes the item.
        keymap: Vec<(String, bool)>,
        shown: PickerShown,
        pending: bool,
    },
    PickerShowLive {
        pane: PaneRef,
        /// As [`Call::PickerShow`]'s.
        keymap: Vec<(String, bool)>,
        shown: PickerShown,
    },
    PickerClose(HostToken),
    PickerMove {
        token: HostToken,
        count: isize,
        step: PickerStep,
    },
}

/// The rows of a drawer as the host received them.
#[derive(Debug, PartialEq)]
pub(crate) enum DrawerShown {
    /// The display of each row.
    Rows(Vec<RowDisplay>),
    /// The number of keys the `#:render` procedure turns into displays.
    Keys(usize),
}

impl DrawerShown {
    /// What `items` shows, the payload of each row and the `#:render`
    /// procedure when it has one.
    fn split(items: DrawerItems) -> (Self, Vec<Rooted>, Option<Callback>) {
        match items {
            DrawerItems::Rows(rows) => {
                let (displays, payloads) = rows.into_vec().into_iter().unzip();
                (Self::Rows(displays), payloads, None)
            }
            DrawerItems::Keys { keys, render } => {
                let keys = keys.into_vec();
                (Self::Keys(keys.len()), keys, Some(render))
            }
        }
    }
}

/// The options `picker-show!` and `picker-show-live!` share, as the host received
/// them: whether a procedure came for `#:render` and `#:on-close`.
#[derive(Debug, PartialEq)]
pub(crate) struct PickerShown {
    pub(crate) prompt: String,
    pub(crate) query: String,
    pub(crate) truncate: TruncateEnd,
    pub(crate) render: bool,
    pub(crate) on_close: bool,
}

/// Each key spec of `keymap` with whether its binding takes the item, and
/// the procedures it holds.
fn split_keymap(keymap: Vec<PickerBinding>) -> (Vec<(String, bool)>, Vec<Callback>) {
    keymap
        .into_iter()
        .map(|entry| match entry.binding {
            crate::host::PickerProc::OnItem(proc) => ((entry.spec, true), proc),
            crate::host::PickerProc::OnPicker(proc) => ((entry.spec, false), proc),
        })
        .unzip()
}

impl PickerShown {
    /// What `common` shows, and the procedures it holds.
    fn split(common: PickerCommonOpts) -> (Self, Vec<Callback>) {
        let shown = Self {
            prompt: common.prompt,
            query: common.query,
            truncate: common.truncate,
            render: common.render.is_some(),
            on_close: common.on_close.is_some(),
        };
        (
            shown,
            common.render.into_iter().chain(common.on_close).collect(),
        )
    }
}

/// The procedures and row payloads the widget calls handed the host, in the
/// order received. A row's payload is read with the heap of the host that
/// holds it.
#[derive(Default)]
pub(crate) struct Handed {
    pub(crate) callbacks: Vec<Callback>,
    pub(crate) payloads: Vec<Rooted>,
}

/// The drawer the host holds open: its token, the payload of each row and
/// the selected row.
struct OpenDrawer {
    token: HostToken,
    payloads: Vec<Rooted>,
    selected: usize,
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
    pub(crate) pane: PaneRef,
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
    /// The writes the natives made, in order.
    pub(crate) calls: Vec<Call>,
    /// The editor's working directory, the test process's when `None`.
    pub(crate) cwd: Option<AbsolutePath>,
    /// The one folder the user trusts, every folder for `None`.
    pub(crate) trusted: Option<AbsolutePath>,
    /// The folders outside HUME's directories that hold its own code.
    pub(crate) own: Vec<AbsolutePath>,
    /// The untrusted folder that restricts every run, when one does.
    pub(crate) restricted_by: Option<UntrustedFolder>,
    buffer_ids: slotmap::SlotMap<BufferId, ()>,
    pane_ids: slotmap::SlotMap<PaneId, ()>,
    /// The open buffers, in open order. [`Self::new`] opens one.
    pub(crate) buffers: Vec<CannedBuffer>,
    /// The open panes, each showing its own buffer. The first is the focused
    /// pane, and a buffer's panes are listed in this order. [`Self::new`]
    /// opens one on the first buffer.
    pub(crate) panes: Vec<PaneRef>,
    /// The selections of every pane.
    pub(crate) selections: Vec<SelectionInfo>,
    /// The line of every pane's primary cursor.
    pub(crate) cursor_line: ContentLine,
    /// The symbol under every pane's cursor, `None` for a cursor on none.
    pub(crate) symbol: Option<String>,
    /// The lines every pane shows.
    pub(crate) viewport: ExclusiveRange<ContentLine>,
    /// What `buffer_viewport_ranges` answers for every buffer: the ranges,
    /// then the headers.
    pub(crate) viewports: (
        Vec<ExclusiveRange<ContentLine>>,
        Vec<ExclusiveRange<ContentLine>>,
    ),
    /// What `pane_selections_linewise` answers.
    pub(crate) linewise: bool,
    /// What `pane_selections_charwise` answers.
    pub(crate) charwise: bool,
    /// The global options a read finds, by key.
    pub(crate) options: BTreeMap<String, OptionValue>,
    /// The per-buffer options a read finds, by buffer and key.
    pub(crate) buffer_options: BTreeMap<(BufferId, String), OptionValue>,
    /// The registers a read finds.
    pub(crate) registers: BTreeMap<char, Vec<String>>,
    /// The command registry: its natives, and the calls made on them.
    pub(crate) commands: CommandStoreHost,
    /// What `key_commands` answers for every buffer.
    pub(crate) key_commands: Vec<crate::host::KeyCommand>,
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
    /// The languages that have a grammar.
    pub(crate) grammars: Vec<String>,
    /// What every query over a syntax tree captures.
    pub(crate) captures: Captures,
    /// The lines a fold starts on.
    pub(crate) folds: Vec<ContentLine>,
    /// The items the ranked view of the completion session holds.
    pub(crate) completion_items: Vec<crate::host::RankedCompletion>,
    /// What an open buffer's diagnostics are, for the reads that name one.
    pub(crate) diagnostics: Vec<DiagnosticEntry>,
    /// What an open buffer's diagnostics count as, for a read that names one.
    pub(crate) counts: DiagnosticCounts,
    /// The `(buffer, floor)` of each `buffer-diagnostic-counts` read, in order.
    pub(crate) counted: RefCell<Vec<(BufferId, Option<DiagSeverity>)>>,
    /// The reads the natives made of the methods that record theirs, in
    /// order. A read may take `&self`, so the record is behind a cell.
    pub(crate) reads: RefCell<Vec<Call>>,
    /// The servers every open buffer has attached, which a route reaches.
    pub(crate) servers: Vec<ServerRef>,
    /// What every server advertises, for any capability asked.
    pub(crate) capabilities: Option<Arc<serde_json::Value>>,
    /// The running server instances the status reports.
    pub(crate) statuses: Vec<LspServerStatusEntry>,
    /// The row each location of a `lsp-locations->places` batch decodes to,
    /// in order.
    pub(crate) places: Vec<LocationPlace>,
    /// The positions `track_position` returned a token for and nothing has
    /// released, with the buffer each was taken in and what its holds
    /// share.
    tracked: Vec<(HostToken, BufferId, Rc<TrackedFate>)>,
    /// The LSP capability's answers: those of a host that knows no server,
    /// for every call but the ones the fields above and the recorded ones
    /// answer.
    lsp: EmptyLspHost,
    /// The procedures and payloads the widget calls handed the host.
    pub(crate) handed: Handed,
    /// The drawer the last opener opened, until it is closed.
    drawer: Option<OpenDrawer>,
    /// The picker the last opener opened, until it is closed.
    picker: Option<HostToken>,
    timer_ids: TimerIds,
    /// Where the timer wheel's clock is: what [`Self::advance`] has moved it
    /// to.
    now: Duration,
    pending: Vec<Pending>,
}

impl RecordingHost {
    /// Whether a hold released the position `token` names.
    pub(crate) fn released(&self, token: HostToken) -> bool {
        self.tracked
            .iter()
            .find(|(held, ..)| *held == token)
            .is_some_and(|(.., fate)| fate.is_released())
    }

    /// A host with one open buffer, an unsaved `*scratch*`, and the pane
    /// that shows it.
    pub(crate) fn new() -> Self {
        let mut host = Self {
            null: NullHost,
            calls: Vec::new(),
            cwd: None,
            trusted: None,
            restricted_by: None,
            own: Vec::new(),
            buffer_ids: slotmap::SlotMap::with_key(),
            pane_ids: slotmap::SlotMap::with_key(),
            buffers: Vec::new(),
            panes: Vec::new(),
            selections: Vec::new(),
            cursor_line: ContentLine::default(),
            symbol: None,
            viewport: ExclusiveRange::new(ContentLine::default(), ContentLine::default()),
            viewports: (Vec::new(), Vec::new()),
            linewise: false,
            charwise: true,
            options: BTreeMap::new(),
            buffer_options: BTreeMap::new(),
            registers: BTreeMap::new(),
            commands: CommandStoreHost::default(),
            key_commands: Vec::new(),
            pasting: BTreeMap::new(),
            parked: None,
            finishing: None,
            buffers_modified: 0,
            place_gone: false,
            grammars: Vec::new(),
            captures: Captures {
                names: Vec::new(),
                matches: Vec::new(),
            },
            folds: Vec::new(),
            completion_items: Vec::new(),
            diagnostics: Vec::new(),
            counts: DiagnosticCounts::default(),
            counted: RefCell::default(),
            reads: RefCell::default(),
            servers: Vec::new(),
            capabilities: None,
            statuses: Vec::new(),
            places: Vec::new(),
            tracked: Vec::new(),
            lsp: EmptyLspHost::default(),
            handed: Handed::default(),
            drawer: None,
            picker: None,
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
    pub(crate) fn open_pane(&mut self, buffer: BufferId) -> PaneRef {
        let pane = PaneRef::new(buffer, self.pane_ids.insert(()));
        self.panes.push(pane);
        pane
    }

    /// Drops `buffer` from the open buffers and leaves the panes that show
    /// it, as a pane value outliving its buffer finds the editor.
    pub(crate) fn forget_buffer(&mut self, buffer: BufferId) {
        self.buffers.retain(|canned| canned.id != buffer);
    }

    /// The buffer [`Self::new`] opened.
    pub(crate) fn first_buffer(&self) -> BufferId {
        self.buffers[0].id
    }

    /// The focused pane.
    pub(crate) fn pane(&self) -> PaneRef {
        self.panes[0]
    }

    fn canned(&self, id: BufferId) -> Option<&CannedBuffer> {
        self.buffers.iter().find(|buffer| buffer.id == id)
    }

    /// `pane`'s handle when it is one of the open panes, as the editor checks
    /// a pane a method acts through.
    fn shown(&self, pane: ShownHandle) -> Result<PaneRef, String> {
        #[allow(clippy::disallowed_methods)]
        let pane = pane.handle();
        self.showing(pane)
    }

    fn showing(&self, pane: PaneRef) -> Result<PaneRef, String> {
        if self.panes.contains(&pane) {
            Ok(pane)
        } else {
            Err("the pane does not show the buffer".to_owned())
        }
    }

    /// `pane`'s handle when it is the focused pane, as the editor checks a
    /// pane a method acts through while the focused pane owns the state.
    fn focused(&self, pane: FocusedHandle) -> Result<PaneRef, String> {
        #[allow(clippy::disallowed_methods)]
        let pane = pane.handle();
        self.showing(pane)?;
        if pane == self.pane() {
            Ok(pane)
        } else {
            Err("the pane is not focused".to_owned())
        }
    }

    /// The start of `buffer`'s text, as a request position.
    fn start_of(&self, buffer: BufferId) -> Result<PositionParams, String> {
        let buffer = self.canned(buffer).ok_or("the pane's buffer is not open")?;
        Ok(PositionParams {
            doc: DocUri::new(buffer.id),
            pos: DocPos::new(buffer.id, &buffer.text, CharOffset::default()),
        })
    }

    /// The first cluster of `buffer`'s text, as a request range.
    fn first_range_of(&self, buffer: BufferId) -> Result<RangeParams, String> {
        let buffer = self.canned(buffer).ok_or("the pane's buffer is not open")?;
        let range = buffer
            .text
            .covering(ExclusiveRange::new(CharOffset::new(0), CharOffset::new(1)))
            .ok_or("the buffer holds no cluster")?;
        Ok(RangeParams {
            doc: DocUri::new(buffer.id),
            range: DocRange::new(buffer.id, &buffer.text, range),
        })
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
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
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
    fn decorations(&mut self) -> Option<&mut dyn DecorationHost> {
        Some(self)
    }
    fn lsp(&mut self) -> Option<&mut dyn LspHost> {
        Some(self)
    }
    fn ui(&mut self) -> Option<&mut dyn UiHost> {
        Some(self)
    }
}

impl SettingsReads for RecordingHost {
    fn get_global_option(&self, key: &str) -> Result<OptionValue, String> {
        self.options
            .get(key)
            .cloned()
            .ok_or_else(|| format!("unknown option '{key}'"))
    }

    fn script_command_budget_ms(&self) -> u64 {
        self.null.script_command_budget_ms()
    }
}

impl SettingsWrites for RecordingHost {
    fn set_global_option(
        &mut self,
        _permit: &crate::OutsidePermit,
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

    fn set_scope_styles(
        &mut self,
        styles: Vec<ScopeStyleInput>,
        origin: ConfigOrigin,
    ) -> Result<(), String> {
        self.calls.push(Call::SetScopeStyles { styles, origin });
        Ok(())
    }
}

impl BufferOptionReads for RecordingHost {
    fn get_buffer_option(&self, key: &str, bid: BufferId) -> Result<OptionValue, String> {
        self.buffer_options
            .get(&(bid, key.to_owned()))
            .or_else(|| self.options.get(key))
            .cloned()
            .ok_or_else(|| format!("unknown option '{key}'"))
    }
}

impl BufferOptionWrites for RecordingHost {
    fn set_buffer_option(
        &mut self,
        key: &str,
        value: OptionInput,
        bid: BufferId,
        behalf: hume_core::Behalf,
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
            behalf,
        });
        Ok(write)
    }
}

impl RegisterReads for RecordingHost {
    fn read_register(&mut self, name: char) -> Option<Vec<String>> {
        self.reads.borrow_mut().push(Call::ReadRegister(name));
        self.registers.get(&name).cloned()
    }
}

impl RegisterWrites for RecordingHost {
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

impl CompletionReads for RecordingHost {
    fn completion_top(&self, n: usize) -> Vec<crate::host::RankedCompletion> {
        self.completion_items.iter().take(n).cloned().collect()
    }
}

impl CompletionWrites for RecordingHost {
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

    fn completion_accept(&mut self, idx: usize) -> Result<(), String> {
        self.calls.push(Call::CompletionAccept(idx));
        Ok(())
    }

    fn completion_dismiss(&mut self) -> Result<(), String> {
        self.calls.push(Call::CompletionDismiss);
        Ok(())
    }
}

impl LanguageReads for RecordingHost {
    fn has_grammar(&self, language: &str) -> bool {
        self.grammars.iter().any(|grammar| grammar == language)
    }
}

impl LanguageWrites for RecordingHost {
    fn attach_grammar(&mut self, reg: &GrammarReg) -> Result<bool, String> {
        self.calls.push(Call::AttachGrammar {
            grammar: GrammarFiles::of(&reg.name, &reg.source),
            origin: reg.origin,
        });
        Ok(true)
    }

    fn check_grammar(
        &mut self,
        _permit: &crate::OutsidePermit,
        name: &str,
        source: &GrammarSource,
    ) -> Result<(), String> {
        self.calls
            .push(Call::CheckGrammar(GrammarFiles::of(name, source)));
        Ok(())
    }
}

impl ParsedTextReads for RecordingHost {
    fn parsed_text_captures(
        &mut self,
        parsed: HostToken,
        language: &str,
        query: &str,
    ) -> Result<Captures, String> {
        self.reads.borrow_mut().push(Call::ParsedTextCaptures {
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
        self.reads.borrow_mut().push(Call::SyntaxCaptures {
            buffer: bid,
            language: language.to_owned(),
            query: query.to_owned(),
            ranges: ranges.to_vec(),
        });
        Ok(self.captures.clone())
    }

    fn fold_start(&mut self, pane: ShownHandle, line: ContentLine) -> Result<bool, String> {
        let pane = self.shown(pane)?;
        self.reads.borrow_mut().push(Call::FoldStart { pane, line });
        Ok(self.folds.contains(&line))
    }
}

impl CursorHost for RecordingHost {
    fn pane_cursor_line(&self, pane: ShownHandle) -> Result<ContentLine, String> {
        self.shown(pane)?;
        Ok(self.cursor_line)
    }
    fn pane_selections(&self, pane: ShownHandle) -> Result<Vec<SelectionInfo>, String> {
        self.shown(pane)?;
        Ok(self.selections.clone())
    }
    fn symbol_under_cursor(&self, pane: ShownHandle) -> Result<Option<String>, String> {
        self.shown(pane)?;
        Ok(self.symbol.clone())
    }
    fn pane_selections_linewise(&self, pane: ShownHandle) -> Result<bool, String> {
        self.shown(pane)?;
        Ok(self.linewise)
    }
    fn pane_selections_charwise(&self, pane: ShownHandle) -> Result<bool, String> {
        self.shown(pane)?;
        Ok(self.charwise)
    }
}

impl WorkspaceReads for RecordingHost {
    fn cwd(&self) -> AbsolutePath {
        self.reads.borrow_mut().push(Call::Cwd);
        self.cwd.clone().unwrap_or_else(|| self.null.cwd())
    }
    fn search_path(&self) -> Option<OsString> {
        self.null.search_path()
    }
    fn folder_trusted(&self, folder: &AbsolutePath) -> bool {
        self.trusted
            .as_ref()
            .is_none_or(|trusted| trusted == folder)
    }
    fn own_folders(&self) -> Vec<AbsolutePath> {
        self.own.clone()
    }
    fn restricting_folder(&self, _about: Option<&RunSubject>) -> Option<UntrustedFolder> {
        self.restricted_by.clone()
    }
}

impl WorkspaceWrites for RecordingHost {
    fn set_cwd(
        &mut self,
        permit: &crate::OutsidePermit,
        path: &AbsolutePath,
    ) -> Result<AbsolutePath, String> {
        self.null.set_cwd(permit, path)
    }
}

impl BufferReads for RecordingHost {
    fn buffer_ids(&self) -> Vec<BufferId> {
        self.buffers.iter().map(|buffer| buffer.id).collect()
    }
    fn panes(&self) -> Vec<PaneRef> {
        self.panes.clone()
    }
    fn focused_pane(&self) -> PaneRef {
        self.pane()
    }
    fn buffer_panes(&self, id: BufferId, _tabs: crate::host::TabScope) -> Vec<PaneRef> {
        self.panes
            .iter()
            .copied()
            .filter(|pane| pane.buffer() == id)
            .collect()
    }
    fn pane_live(&self, pane: PaneRef) -> bool {
        self.panes.contains(&pane)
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
    fn find_buffer(&self, path: &AbsolutePath) -> Option<BufferId> {
        self.buffers
            .iter()
            .find(|buffer| buffer.path.as_ref() == Some(path))
            .map(|buffer| buffer.id)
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
    fn pane_viewport_range(
        &mut self,
        pane: ShownHandle,
    ) -> Result<ExclusiveRange<ContentLine>, String> {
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

impl BufferWrites for RecordingHost {
    fn ask_trust(&mut self, buffer: BufferId) {
        self.calls.push(Call::AskTrust { buffer });
    }
    fn open_buffer(&mut self, path: &AbsolutePath) -> Result<BufferId, String> {
        self.calls.push(Call::OpenBuffer(path.clone()));
        if let Some(open) = self.find_buffer(path) {
            return Ok(open);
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
    fn switch_to_buffer(&mut self, pane: ShownHandle, target: BufferId) -> Result<PaneRef, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::SwitchToBuffer { pane, target });
        Ok(pane)
    }
    fn read_only_buffer(&mut self, name: &str, text: &str) -> Result<BufferId, String> {
        self.calls.push(Call::ReadOnlyBuffer {
            name: name.to_owned(),
            text: text.to_owned(),
        });
        Ok(self.open_buffer_named(name))
    }
    fn split_pane(
        &mut self,
        pane: FocusedHandle,
        target: BufferId,
        split: PaneSplit,
    ) -> Result<Option<PaneRef>, String> {
        let pane = self.focused(pane)?;
        self.calls.push(Call::SplitPane {
            pane,
            target,
            split,
        });
        Ok(None)
    }
    fn open_tab(&mut self, target: BufferId) -> Result<PaneRef, String> {
        self.calls.push(Call::OpenTab { target });
        Ok(self.open_pane(target))
    }
    fn focus_pane(&mut self, pane: ShownHandle) -> Result<(), String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::FocusPane { pane });
        Ok(())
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

impl CommandReads for RecordingHost {
    fn call_target(&self, name: &str) -> Result<CallTarget, String> {
        self.commands.call_target(name)
    }
    fn command_holder(&self, name: &str) -> Option<crate::host::CommandHolder> {
        self.commands.command_holder(name)
    }
}

impl CommandWrites for RecordingHost {
    fn register_command(&mut self, def: crate::types::ScriptCmdDef) -> Result<(), String> {
        self.commands.register_command(def)
    }
    fn register_typed_command(
        &mut self,
        def: crate::types::ScriptTypedCmdDef,
    ) -> Result<(), String> {
        self.commands.register_typed_command(def)
    }
    fn register_function(&mut self, def: crate::types::ScriptFnDef) -> Result<(), String> {
        self.commands.register_function(def)
    }
    fn unregister_commands_registered_in(&mut self, activation: &EntryId) {
        self.commands.unregister_commands_registered_in(activation);
    }
    fn register_lazy_commands(
        &mut self,
        plugin: &EntryId,
        names: &crate::host::DeclaredNames,
    ) -> Result<(), String> {
        self.commands.register_lazy_commands(plugin, names)
    }
    fn unregister_lazy_stubs_of(&mut self, plugin: &EntryId) {
        self.commands.unregister_lazy_stubs_of(plugin);
    }
}

impl crate::host::KeyCommandReads for RecordingHost {
    fn key_commands(&self, _buffer: BufferId) -> Vec<crate::host::KeyCommand> {
        self.key_commands.clone()
    }
}

impl CommandDispatch for RecordingHost {
    fn run_command_sync(
        &mut self,
        name: &str,
        pane: PaneRef,
        call: crate::host::NativeCall,
        standing: crate::Standing,
    ) -> Result<bool, crate::host::CommandRefused> {
        let ran = self.commands.run_command_sync(name, pane, call, standing)?;
        if let Some(paste) = self.pasting.get(name) {
            self.parked = Some(paste.clone());
        }
        Ok(ran)
    }
    fn queue_command_as_key(
        &mut self,
        pane: FocusedHandle,
        name: &str,
        _standing: crate::Standing,
    ) -> Result<(), crate::host::CommandRefused> {
        let pane = self.focused(pane)?;
        self.calls.push(Call::RunCommandAsKey {
            pane,
            name: name.to_owned(),
        });
        Ok(())
    }
}

impl DispatchGroup for RecordingHost {
    fn open_dispatch_group(&mut self) {
        self.commands.open_dispatch_group();
    }
    fn close_dispatch_group(&mut self) {
        self.commands.close_dispatch_group();
    }
}

impl PasteReads for RecordingHost {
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
}

impl EditWrites for RecordingHost {
    fn apply_text_edits(
        &mut self,
        target: BufferTarget,
        edits: Vec<WireTextEdit>,
        expect_gen: Option<u64>,
    ) -> Result<(), String> {
        self.calls.push(Call::ApplyTextEdits {
            target,
            edits,
            expect_generation: expect_gen,
        });
        Ok(())
    }

    fn apply_workspace_edit(
        &mut self,
        target: BufferTarget,
        edit: &serde_json::Value,
        encoding: PositionEncoding,
        expect_gen: Option<u64>,
    ) -> Result<usize, String> {
        self.calls.push(Call::ApplyWorkspaceEdit {
            target,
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
    ) -> Result<Option<PaneRef>, String> {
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
        col: TargetCol,
    ) -> Result<Option<PaneRef>, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::GotoLocationPath {
            pane,
            path,
            line,
            col,
        });
        Ok((!self.place_gone).then_some(pane))
    }

    fn goto_location_buffer(
        &mut self,
        pane: ShownHandle,
        target: BufferId,
        char_offset: usize,
    ) -> Result<PaneRef, String> {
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

    fn insert_key(&mut self, pane: FocusedHandle, key: CanonicalKey) -> Result<(), String> {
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

    fn apply_paste(&mut self, answers: Vec<Option<String>>) -> Option<Result<(), String>> {
        self.finishing.take()?;
        self.calls.push(Call::ApplyPaste(answers));
        Some(Ok(()))
    }

    fn edit_text(
        &mut self,
        target: BufferTarget,
        edits: Vec<CharTextEdit>,
        expect_gen: Option<u64>,
    ) -> Result<(), String> {
        self.calls.push(Call::EditText {
            target,
            edits,
            expect_generation: expect_gen,
        });
        Ok(())
    }
}

impl DecorationReads for RecordingHost {
    fn buffer_diagnostics(
        &mut self,
        bid: BufferId,
        severity_floor: Option<DiagSeverity>,
        range: Option<DiagnosticRange>,
    ) -> Result<Vec<DiagnosticEntry>, String> {
        self.reads.borrow_mut().push(Call::BufferDiagnostics {
            buffer: bid,
            floor: severity_floor,
            range,
        });
        Ok(if self.buffers.iter().any(|buffer| buffer.id == bid) {
            self.diagnostics.clone()
        } else {
            Vec::new()
        })
    }

    fn buffer_diagnostic_counts(
        &self,
        bid: BufferId,
        floor: Option<DiagSeverity>,
    ) -> DiagnosticCounts {
        self.counted.borrow_mut().push((bid, floor));
        if self.buffers.iter().any(|buffer| buffer.id == bid) {
            self.counts
        } else {
            DiagnosticCounts::default()
        }
    }
}

impl DecorationWrites for RecordingHost {
    fn set_inlay_hints(
        &mut self,
        source: String,
        bid: BufferId,
        hints: Vec<(usize, String, Side)>,
    ) -> Result<(), SetError> {
        self.calls.push(Call::SetInlayHints {
            source,
            buffer: bid,
            hints,
        });
        Ok(())
    }

    fn register_sign_source(
        &mut self,
        source: String,
        bid: BufferId,
        priority: i64,
    ) -> Result<(), String> {
        self.calls.push(Call::RegisterSignSource {
            source,
            buffer: bid,
            priority,
        });
        Ok(())
    }

    fn unregister_sign_source(&mut self, source: &str, bid: BufferId) {
        self.calls.push(Call::UnregisterSignSource {
            source: source.to_owned(),
            buffer: bid,
        });
    }

    fn set_signs(
        &mut self,
        source: String,
        bid: BufferId,
        signs: Vec<(MarkedLines, String, String)>,
    ) -> Result<(), SetError> {
        self.calls.push(Call::SetSigns {
            source,
            buffer: bid,
            signs,
        });
        Ok(())
    }

    fn set_virtual_lines(
        &mut self,
        source: String,
        bid: BufferId,
        lines: Vec<(ContentLine, VirtualLineSpec)>,
    ) -> Result<(), SetError> {
        self.calls.push(Call::SetVirtualLines {
            source,
            buffer: bid,
            lines,
        });
        Ok(())
    }

    fn set_extra_highlights(
        &mut self,
        source: String,
        bid: BufferId,
        spans: ScopedSpans,
    ) -> Result<(), SetError> {
        self.calls.push(Call::SetExtraHighlights {
            source,
            buffer: bid,
            spans,
        });
        Ok(())
    }

    fn set_conceals(
        &mut self,
        source: String,
        bid: BufferId,
        entries: Vec<ConcealSpec>,
        overlaps: ConcealOverlaps,
    ) -> Result<(), SetError> {
        self.calls.push(Call::SetConceals {
            source,
            buffer: bid,
            entries,
            overlaps,
        });
        Ok(())
    }

    fn set_eol_text(
        &mut self,
        source: String,
        bid: BufferId,
        lines: Vec<(ContentLine, String, String)>,
        hide_on_insert_line: bool,
    ) -> Result<(), SetError> {
        self.calls.push(Call::SetEolText {
            source,
            buffer: bid,
            lines,
            hide_on_insert_line,
        });
        Ok(())
    }

    fn set_line_backgrounds(
        &mut self,
        source: String,
        bid: BufferId,
        entries: Vec<(MarkedLines, String)>,
    ) -> Result<(), SetError> {
        self.calls.push(Call::SetLineBackgrounds {
            source,
            buffer: bid,
            entries,
        });
        Ok(())
    }

    fn set_statusline_text(
        &mut self,
        source: String,
        bid: BufferId,
        text: String,
    ) -> Result<(), String> {
        self.calls.push(Call::SetStatuslineText {
            source,
            buffer: bid,
            text,
        });
        Ok(())
    }
}

impl LspRegistryReads for RecordingHost {
    fn lsp_method_feature(&self, method: &str) -> Option<LspFeature> {
        self.reads
            .borrow_mut()
            .push(Call::LspMethodFeature(method.to_owned()));
        self.lsp.lsp_method_feature(method)
    }

    fn lsp_server_claim(&self, name: &ServerName) -> Claim {
        self.lsp.lsp_server_claim(name)
    }

    fn new_supersede_key(&mut self) -> SupersedeKey {
        self.lsp.new_supersede_key()
    }

    fn lsp_language_lists(&self, language: &str) -> LanguageLists {
        self.lsp.lsp_language_lists(language)
    }
}

impl LspReads for RecordingHost {
    fn lsp_capabilities(&self, server: ServerId) -> Option<Arc<serde_json::Value>> {
        self.reads.borrow_mut().push(Call::LspCapabilities(server));
        self.capabilities.clone()
    }

    fn lsp_capability(
        &self,
        server: ServerId,
        query: CapabilityQuery<'_>,
    ) -> Option<Arc<serde_json::Value>> {
        let (feature, method) = match query {
            CapabilityQuery::Feature(feature) => (Some(feature), None),
            CapabilityQuery::Method(method) => (None, Some(method.to_owned())),
        };
        self.reads.borrow_mut().push(Call::LspCapability {
            server,
            feature,
            method,
        });
        self.capabilities.clone()
    }

    fn lsp_servers(&self, bid: BufferId) -> Result<Vec<ServerRef>, String> {
        self.reads.borrow_mut().push(Call::LspServers(bid));
        Ok(self.servers.clone())
    }

    fn lsp_route(
        &self,
        bid: BufferId,
        feature: Option<LspFeature>,
        method: Option<&str>,
    ) -> Result<LspRoute, String> {
        self.reads.borrow_mut().push(Call::LspRoute {
            buffer: bid,
            feature,
            method: method.map(str::to_owned),
        });
        if self.servers.is_empty() {
            return self.lsp.lsp_route(bid, feature, method);
        }
        Ok(LspRoute::Servers(self.servers.clone()))
    }

    fn lsp_server_status(&self) -> Vec<LspServerStatusEntry> {
        self.statuses.clone()
    }

    /// The start of `pane`'s buffer.
    fn lsp_position_params(&self, pane: ShownHandle) -> Result<PositionParams, String> {
        let pane = self.shown(pane)?;
        self.reads.borrow_mut().push(Call::LspPositionParams(pane));
        self.start_of(pane.buffer())
    }

    /// The start of the buffer the token was taken in, while it is held.
    fn tracked_position_params(&self, token: HostToken) -> Option<PositionParams> {
        self.reads
            .borrow_mut()
            .push(Call::TrackedPositionParams(token));
        let (_, buffer, _) = self.tracked.iter().find(|(held, ..)| *held == token)?;
        self.start_of(*buffer).ok()
    }

    /// The first cluster of `pane`'s buffer.
    fn lsp_primary_range_params(&self, pane: ShownHandle) -> Result<RangeParams, String> {
        let pane = self.shown(pane)?;
        self.reads
            .borrow_mut()
            .push(Call::LspPrimaryRangeParams(pane));
        self.first_range_of(pane.buffer())
    }

    /// The first cluster of `pane`'s buffer when the selections are
    /// linewise, and no range otherwise.
    fn lsp_linewise_ranges_params(&self, pane: ShownHandle) -> Result<RangesParams, String> {
        let pane = self.shown(pane)?;
        self.reads
            .borrow_mut()
            .push(Call::LspLinewiseRangesParams(pane));
        let ranges = if self.linewise {
            vec![self.first_range_of(pane.buffer())?.range]
        } else {
            Vec::new()
        };
        Ok(RangesParams {
            doc: DocUri::new(pane.buffer()),
            ranges,
        })
    }

    /// The canned row of each location, in order.
    fn lsp_location_places(
        &self,
        locs: &[(JsonHandle, PositionEncoding)],
    ) -> Result<Vec<LocationPlace>, String> {
        self.reads
            .borrow_mut()
            .push(Call::LspLocationPlaces(locs.to_vec()));
        (0..locs.len())
            .map(|index| {
                self.places
                    .get(index)
                    .cloned()
                    .ok_or_else(|| format!("no canned place for location {index}"))
            })
            .collect()
    }
}

impl LspWrites for RecordingHost {
    fn track_position(&mut self, pane: ShownHandle) -> Result<HostToken, String> {
        let pane = self.shown(pane)?;
        self.calls.push(Call::TrackPosition(pane));
        let token = HostToken::mint();
        self.tracked
            .push((token, pane.buffer(), Rc::new(TrackedFate::default())));
        Ok(token)
    }

    fn untrack_position(&mut self, token: HostToken) {
        self.calls.push(Call::UntrackPosition(token));
        self.tracked.retain(|(held, ..)| *held != token);
    }

    fn keep_tracked_position(&mut self, token: HostToken) {
        self.calls.push(Call::KeepTrackedPosition(token));
    }

    fn hold_tracked_position(&mut self, token: HostToken) -> Option<TrackedHold> {
        self.calls.push(Call::HoldTrackedPosition(token));
        self.tracked
            .iter()
            .find(|(held, ..)| *held == token)
            .map(|(.., fate)| TrackedHold::new(Rc::clone(fate)))
    }
}

/// A host that opens every widget a call asks for and tracks the last drawer
/// and picker it opened, which the calls naming its token reach. An opener
/// refuses a pane that is not the focused one. A feed, a source spawn and a
/// source stop keep their arguments in the [`Call`] they record.
impl UiReads for RecordingHost {
    fn drawer_selection(&self, token: HostToken) -> Option<(Rooted, usize)> {
        self.reads.borrow_mut().push(Call::DrawerSelection(token));
        let open = self.drawer.as_ref().filter(|open| open.token == token)?;
        let selected = open.selected.min(open.payloads.len().saturating_sub(1));
        Some((open.payloads.get(selected)?.clone(), selected))
    }
}

impl UiWrites for RecordingHost {
    fn prompt_show(
        &mut self,
        pane: FocusedHandle,
        label: String,
        prefill: String,
        callback: Callback,
    ) -> Result<(), String> {
        let pane = self.focused(pane)?;
        self.calls.push(Call::PromptShow {
            pane,
            label,
            prefill,
        });
        self.handed.callbacks.push(callback);
        Ok(())
    }
    fn on_next_char(&mut self, callback: Callback) -> Result<(), String> {
        self.calls.push(Call::OnNextChar);
        self.handed.callbacks.push(callback);
        Ok(())
    }
    fn popup_show(
        &mut self,
        pane: FocusedHandle,
        text: String,
        kind: PopupKind,
        layout: PopupLayout,
        lang: Option<String>,
    ) -> Result<Option<HostToken>, String> {
        let pane = self.focused(pane)?;
        self.calls.push(Call::PopupShow {
            pane,
            text,
            kind,
            layout,
            lang,
        });
        Ok(Some(HostToken::mint()))
    }
    fn popup_close(&mut self, token: HostToken) -> Result<(), String> {
        self.calls.push(Call::PopupClose(token));
        Ok(())
    }
    fn menu_show(
        &mut self,
        pane: FocusedHandle,
        items: NonEmpty<(RowDisplay, Rooted)>,
        callback: Callback,
    ) -> Result<Option<HostToken>, SetError> {
        let pane = self.focused(pane).map_err(SetError::Call)?;
        let (items, payloads) = items.unzip();
        self.calls.push(Call::MenuShow {
            pane,
            items: items.into_vec(),
        });
        self.handed.payloads.extend(payloads.into_vec());
        self.handed.callbacks.push(callback);
        Ok(Some(HostToken::mint()))
    }
    fn menu_close(&mut self, token: HostToken) -> Result<(), String> {
        self.calls.push(Call::MenuClose(token));
        Ok(())
    }
    fn drawer_show_list(
        &mut self,
        pane: FocusedHandle,
        items: DrawerItems,
        callback: Callback,
        selected: usize,
        truncate: TruncateEnd,
    ) -> Result<Option<HostToken>, SetError> {
        let pane = self.focused(pane).map_err(SetError::Call)?;
        let (items, payloads, render) = DrawerShown::split(items);
        let token = HostToken::mint();
        self.calls.push(Call::DrawerShowList {
            pane,
            items,
            selected,
            truncate,
        });
        self.handed.payloads.extend(payloads.iter().cloned());
        self.handed.callbacks.push(callback);
        self.handed.callbacks.extend(render);
        self.drawer = Some(OpenDrawer {
            token,
            payloads,
            selected,
        });
        Ok(Some(token))
    }
    fn drawer_close(&mut self, token: HostToken) -> Result<(), String> {
        self.calls.push(Call::DrawerClose(token));
        if self.drawer.as_ref().is_some_and(|open| open.token == token) {
            self.drawer = None;
        }
        Ok(())
    }
    fn drawer_update_list(
        &mut self,
        token: HostToken,
        items: DrawerItems,
        callback: Callback,
        selected: Option<usize>,
    ) -> Result<bool, SetError> {
        let (items, payloads, render) = DrawerShown::split(items);
        self.calls.push(Call::DrawerUpdateList {
            token,
            items,
            selected,
        });
        self.handed.payloads.extend(payloads.iter().cloned());
        self.handed.callbacks.push(callback);
        self.handed.callbacks.extend(render);
        let Some(open) = self.drawer.as_mut().filter(|open| open.token == token) else {
            return Ok(false);
        };
        open.payloads = payloads;
        open.selected = selected.unwrap_or(open.selected);
        Ok(true)
    }
    fn picker_show(
        &mut self,
        pane: FocusedHandle,
        items: Vec<(String, Rooted)>,
        keymap: Vec<PickerBinding>,
        opts: PickerOpts,
    ) -> Result<Option<HostToken>, String> {
        let pane = self.focused(pane)?;
        let (items, payloads): (Vec<_>, Vec<_>) = items.into_iter().unzip();
        let (shown, callbacks) = PickerShown::split(opts.common);
        let (keymap, bindings) = split_keymap(keymap);
        self.calls.push(Call::PickerShow {
            pane,
            items,
            keymap,
            shown,
            pending: opts.pending,
        });
        self.handed.payloads.extend(payloads);
        self.handed.callbacks.extend(bindings);
        self.handed.callbacks.extend(callbacks);
        let token = HostToken::mint();
        self.picker = Some(token);
        Ok(Some(token))
    }
    fn picker_show_live(
        &mut self,
        pane: FocusedHandle,
        keymap: Vec<PickerBinding>,
        opts: LivePickerOpts,
    ) -> Result<Option<HostToken>, String> {
        let pane = self.focused(pane)?;
        let (shown, callbacks) = PickerShown::split(opts.common);
        let (keymap, bindings) = split_keymap(keymap);
        self.calls.push(Call::PickerShowLive {
            pane,
            keymap,
            shown,
        });
        self.handed.callbacks.extend(bindings);
        self.handed.callbacks.extend(callbacks);
        self.handed.callbacks.push(opts.on_query_change);
        let token = HostToken::mint();
        self.picker = Some(token);
        Ok(Some(token))
    }
    fn picker_feed(
        &mut self,
        token: HostToken,
        items: Vec<(String, Rooted)>,
        mode: PickerFeedMode,
    ) -> bool {
        let (items, payloads): (Vec<_>, Vec<_>) = items.into_iter().unzip();
        self.calls.push(Call::PickerFeed {
            token,
            items,
            replace: matches!(mode, PickerFeedMode::Replace),
        });
        self.handed.payloads.extend(payloads);
        self.picker == Some(token)
    }
    fn picker_source_spawn(
        &mut self,
        token: HostToken,
        cmd: &str,
        args: Vec<String>,
        opts: PickerSourceOpts,
    ) -> Result<bool, String> {
        self.calls.push(Call::PickerSourceSpawn {
            token,
            cmd: cmd.to_owned(),
            args,
            cwd: opts.site.cwd().to_path_buf(),
            nul: opts.nul,
            ok_exit_codes: opts.ok_exit_codes,
        });
        Ok(self.picker == Some(token))
    }
    fn picker_source_stop(&mut self, token: HostToken) -> bool {
        self.calls.push(Call::PickerSourceStop(token));
        self.picker == Some(token)
    }
    fn picker_close(&mut self, token: HostToken) {
        self.calls.push(Call::PickerClose(token));
        if self.picker == Some(token) {
            self.picker = None;
        }
    }
    fn picker_move(&mut self, token: HostToken, count: isize, step: PickerStep) {
        self.calls.push(Call::PickerMove { token, count, step });
    }
}
