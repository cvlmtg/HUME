//! Buffer/pane enumeration, reads, lifecycle, and viewport geometry.

use hume_core::{BufferId, OnUnsaved, PaneRef};
use hume_editing::text::BufferText;
use hume_platform::path::AbsolutePath;

use super::{FocusedHandle, ShownHandle};
use crate::BufferVisibility;

/// The lines every pane showing a buffer shows, as
/// `(buffer-viewport-ranges buffer)` reports them.
#[derive(Debug, Default)]
pub struct ViewportLines {
    /// Each pane's [`pane_viewport_range`](BufferReads::pane_viewport_range), joined by
    /// [`hume_rope::line::join_line_ranges`] and each given up to the line
    /// after its last.
    pub ranges: Vec<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>>,
    /// The lines the panes' scope header rows show, joined as `ranges` are,
    /// holding no line a range holds.
    pub headers: Vec<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>>,
}

/// One revision of a buffer's undo history, as `(buffer-undo-tree buffer)`
/// reports it. `id` and `parent` are the raw integers Scheme sees; the only
/// way back to a revision is [`EditWrites::goto_revision`], which validates the
/// number against the buffer's history.
///
/// [`EditWrites::goto_revision`]: super::EditWrites::goto_revision
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoNode {
    pub id: usize,
    /// `None` only for the root.
    pub parent: Option<usize>,
    /// Wall-clock age in whole seconds when the tree was read.
    pub age_secs: u64,
    /// This revision matches the buffer's current text.
    pub current: bool,
    /// This revision is the one last saved (or first opened).
    pub saved: bool,
}

/// Which tabs a pane listing reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabScope {
    /// Every tab, the active one first.
    All,
    /// Only the active tab.
    Active,
}

/// Where `split-pane!` puts the new pane, beside the pane it splits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSplit {
    /// Below it, as `:split` does.
    Stacked,
    /// To its right, as `:vsplit` does.
    SideBySide,
}

/// A buffer's language as the editor stores it, and the behalf of the write
/// that asserted it (empty when detection chose it or there is none).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredLanguage {
    pub name: Option<String>,
    pub by: hume_core::Claim<hume_core::Behalf>,
}

/// The reads of open buffers and panes: what is open, what each buffer is
/// and holds, and what each pane shows. Live: a config's top level has no
/// buffer or pane to read.
pub trait BufferReads {
    /// All open buffer ids in open-order.
    fn buffer_ids(&self) -> Vec<BufferId>;
    /// Every open pane in every tab, inactive tabs included, paired with the
    /// buffer each shows. Backs `(panes)`.
    fn panes(&self) -> Vec<PaneRef>;

    /// `(focused-pane)`: the pane focused right now, paired with the buffer
    /// it shows. For code with no pane of its own (a global option-change
    /// hook, a focus-following timer) and for an async callback's staleness
    /// check. Never a substitute for a command's own `pane` parameter, or
    /// for capturing the buffer a request or edit is about.
    fn focused_pane(&self) -> PaneRef;

    /// Every pane showing buffer `id` in the tabs `tabs` names: the focused
    /// pane first if it shows it, then the rest of the active tab, then the
    /// other tabs in tab order, each tab's focused pane first. Backs
    /// `(buffer-panes buffer)`, so the caller, not a builtin, picks a pane on
    /// the buffer.
    fn buffer_panes(&self, id: BufferId, tabs: TabScope) -> Vec<PaneRef>;

    /// Whether `pane` names a pane that still exists and still shows
    /// `pane`'s buffer. Never raises.
    /// Backs `(pane-live? pane)`.
    fn pane_live(&self, pane: PaneRef) -> bool;

    // ── Buffer reads (None ⇒ unknown/stale id) ──────────────────────────────
    fn buffer_exists(&self, id: BufferId) -> bool;
    fn buffer_path(&self, id: BufferId) -> Option<AbsolutePath>;
    /// Fully display-ready path string: print verbatim. Relative to
    /// `relative_to` when the file is inside it, the path as the user typed
    /// it tried first, then its symlink-resolved form. Otherwise absolute,
    /// UNC-stripped, `..`-free and `~`-collapsed. `None` for
    /// scratch/synthetic buffers, same as `buffer_path`.
    fn buffer_display_path(
        &self,
        id: BufferId,
        relative_to: Option<&AbsolutePath>,
    ) -> Option<String>;
    /// The open buffer of the file `path` names, with every symlink resolved:
    /// the one [`BufferWrites::open_buffer`] returns without opening another.
    /// The file need not exist yet. `None` too when `path` can't be resolved.
    fn find_buffer(&self, path: &AbsolutePath) -> Option<BufferId>;
    fn buffer_display_name(&self, id: BufferId) -> Option<String>;
    fn buffer_is_dirty(&self, id: BufferId) -> Option<bool>;
    fn buffer_is_read_only(&self, id: BufferId) -> Option<bool>;
    /// Language stored on the buffer, not counting a pending
    /// `set-buffer-option!` `"language"`. The default for an unknown id.
    fn buffer_stored_language(&self, id: BufferId) -> StoredLanguage;
    /// Whether `visibility` sees buffer `id` by the language the buffer
    /// has now; `false` for an unknown id.
    fn buffer_visible_to(&self, id: BufferId, visibility: &BufferVisibility) -> bool;

    /// `id`'s live (dirty) text, `None` if `id` is unknown. The clone shares
    /// the buffer's rope, so it costs O(1) and never materializes the buffer
    /// as a Scheme string.
    fn live_text(&self, id: BufferId) -> Option<BufferText>;

    /// `(word-search-pattern buffer word)`: the search input `*` sets for
    /// `word` in `id`'s buffer, under that buffer's `word-chars`. `None` if
    /// `id` is unknown.
    fn word_search_pattern(&self, id: BufferId, word: &str) -> Option<String>;

    /// `(buffer-undo-tree buffer)`: every revision in `id`'s undo history, in
    /// id order, which is also parents-before-children. `None` if `id` is
    /// unknown.
    fn buffer_undo_tree(&self, id: BufferId) -> Option<Vec<UndoNode>>;

    /// The content lines `pane`'s pane shows below its scope header rows,
    /// for `(pane-viewport-range pane)` (0-based, end-exclusive). A pane on a
    /// background tab answers too, with the lines it shows once that tab is
    /// focused again: its size follows the terminal, and its view follows
    /// its cursor.
    /// `&mut self` so the host can first lay its panes out against a band
    /// opened or closed since its last frame.
    fn pane_viewport_range(
        &mut self,
        pane: ShownHandle,
    ) -> Result<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>, String>;

    /// The content lines every pane showing `id` shows, for
    /// `(buffer-viewport-ranges buffer)`. Empty when no pane shows `id`.
    fn buffer_viewport_ranges(&mut self, id: BufferId) -> ViewportLines;
}

/// The changes to which buffers are open, which buffer a pane shows, and
/// which pane has focus.
pub trait BufferWrites {
    /// Tells the user, once this input is handled, that the git repository
    /// `buffer`'s file is in has no answer, and makes `:trust` in `buffer`
    /// answer for it. Nothing to tell for a buffer with no file, a
    /// file outside a repository, or one already answered for. Backs
    /// `(trust-ask! buffer)`.
    fn ask_trust(&mut self, buffer: BufferId);

    /// Open a file at `path`, deduplicating if already open.
    /// Returns the `BufferId` (new or existing).
    fn open_buffer(&mut self, path: &AbsolutePath) -> Result<BufferId, String>;
    /// Close `id`. `Err` when `id` does not name an open buffer, when it has
    /// unsaved changes and `on_unsaved` is [`OnUnsaved::Refuse`], or while a
    /// pipe runs in it.
    fn close_buffer(&mut self, id: BufferId, on_unsaved: OnUnsaved) -> Result<(), String>;
    /// Redirect `pane`'s pane to `target`, recording a jump entry, and
    /// return the handle naming that pane and `target`.
    fn switch_to_buffer(&mut self, pane: ShownHandle, target: BufferId) -> Result<PaneRef, String>;
    /// Put `text` in the read-only buffer labelled `[name]`, opening it on
    /// first use and replacing its text after, and return its id. No pane
    /// shows it for this call, and every pane that has shown it starts again
    /// at its first line. `Err` for an empty name or one the editor's own
    /// views use.
    fn read_only_buffer(&mut self, name: &str, text: &str) -> Result<BufferId, String>;
    /// Split `pane`'s pane with a new pane on `target`, placed as `split`
    /// says, focus it, and return the handle naming it. `Ok(None)`, changing
    /// nothing but the status line, when the pane is too small to split.
    fn split_pane(
        &mut self,
        pane: FocusedHandle,
        target: BufferId,
        split: PaneSplit,
    ) -> Result<Option<PaneRef>, String>;
    /// Open a tab after the current one whose one pane shows `target`,
    /// switch to it, and return the handle naming that pane.
    fn open_tab(&mut self, target: BufferId) -> Result<PaneRef, String>;
    /// Focus `pane`'s pane, switching to its tab when it is in another one.
    /// Backs `(focus-pane! pane)`.
    fn focus_pane(&mut self, pane: ShownHandle) -> Result<(), String>;
}

/// Buffer/pane enumeration, reads, lifecycle, and viewport geometry,
/// accessed through [`EditorHost::buffers`](super::EditorHost::buffers).
pub trait BufferHost: BufferReads + BufferWrites {}

impl<T: BufferReads + BufferWrites + ?Sized> BufferHost for T {}
