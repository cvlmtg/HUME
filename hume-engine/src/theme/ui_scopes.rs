//! Names of the theme scopes HUME's UI chrome (statusline, tabline, popup,
//! menu, drawer, gutter, window chrome) resolves by fixed name. Mirrors
//! `CURSOR_MODES`/`cursor_ladder_ids` (`theme/mod.rs`) one level up: a
//! second hand-copy of any of these, anywhere in the workspace or in
//! `tools/theme-editor/src/data.js`'s catalog, is exactly the drift this
//! module exists to close off. `hume-engine/src/theme/loader/vocabulary.rs`
//! renders [`ALL`] into `tools/theme-editor/src/lib/vocabulary.generated.js`.
//!
//! `ui.cursorline` is absent: it is resolved only as a
//! dot-fallback parent for `ui.cursorline.primary`, never looked up by its
//! own name (same rule `tools/theme-editor/tests/coverage.test.js`'s
//! `FALLBACK_ONLY_CHROME` documents on the JS side), so it isn't a name any
//! Rust call site resolves.
//!
//! Virtual-text scope names ([`VIRTUAL`]) live here too: still `"ui.*"`.
//! Cursor and Diagnostic scope names are out of scope for this table: Cursor's own
//! names live next to `CURSOR_MODES`/`cursor_ladder_ids` in the parent
//! module, and Diagnostic's in `super::diagnostic_scopes`.

pub const BACKGROUND: &str = "ui.background";
pub const TEXT: &str = "ui.text";
pub const TEXT_FOCUS: &str = "ui.text.focus";
pub const SELECTION: &str = "ui.selection";
pub const SELECTION_PRIMARY: &str = "ui.selection.primary";
pub const GUTTER: &str = "ui.gutter";
pub const GUTTER_SELECTED: &str = "ui.gutter.selected";
pub const LINENR: &str = "ui.linenr";
pub const LINENR_SELECTED: &str = "ui.linenr.selected";
pub const STATUSLINE: &str = "ui.statusline";
/// The tab bar's active and other tabs in a theme that sets neither
/// [`TABLINE`] nor [`BUFFERLINE`]. The statusline itself reads neither.
pub const STATUSLINE_ACTIVE: &str = "ui.statusline.active";
pub const STATUSLINE_INACTIVE: &str = "ui.statusline.inactive";
pub const STATUSLINE_NORMAL: &str = "ui.statusline.normal";
pub const STATUSLINE_INSERT: &str = "ui.statusline.insert";
pub const STATUSLINE_SELECT: &str = "ui.statusline.select";
pub const STATUSLINE_SEARCH: &str = "ui.statusline.search";
pub const STATUSLINE_COMMAND: &str = "ui.statusline.command";
pub const STATUSLINE_SIFT: &str = "ui.statusline.sift";
pub const STATUSLINE_SEPARATOR: &str = "ui.statusline.separator";
pub const POPUP: &str = "ui.popup";
pub const POPUP_SCROLL: &str = "ui.popup.scroll";
/// Background of the scope header rows over a pane's top.
pub const CONTEXT: &str = "ui.context";
pub const MENU: &str = "ui.menu";
pub const MENU_SELECTED: &str = "ui.menu.selected";
pub const MENU_SCROLL: &str = "ui.menu.scroll";
pub const WINDOW: &str = "ui.window";
pub const WINDOW_FOCUSED: &str = "ui.window.focused";
/// HUME's own tab bar (Vim-style saved window layouts), not the same
/// feature as Helix's per-buffer `ui.bufferline` strip, hence its own scope
/// name; see [`BUFFERLINE`]'s doc for the fallback relationship between them.
pub const TABLINE: &str = "ui.tabline";
pub const TABLINE_ACTIVE: &str = "ui.tabline.active";
/// Helix's own scope name, read only as `TablineColors::from_theme`'s
/// fallback for a theme without [`TABLINE`], which is HUME's own addition,
/// so an unmodified Helix theme colours the tab bar.
pub const BUFFERLINE: &str = "ui.bufferline";
pub const BUFFERLINE_ACTIVE: &str = "ui.bufferline.active";
pub const CURSORLINE_PRIMARY: &str = "ui.cursorline.primary";

/// Every name above, in the theme editor catalog's "UI" display order. The
/// vocabulary generator's own source of truth for what to emit.
pub const ALL: &[&str] = &[
    BACKGROUND,
    TEXT,
    TEXT_FOCUS,
    SELECTION,
    SELECTION_PRIMARY,
    GUTTER,
    GUTTER_SELECTED,
    LINENR,
    LINENR_SELECTED,
    STATUSLINE,
    STATUSLINE_ACTIVE,
    STATUSLINE_INACTIVE,
    STATUSLINE_NORMAL,
    STATUSLINE_INSERT,
    STATUSLINE_SELECT,
    STATUSLINE_SEARCH,
    STATUSLINE_COMMAND,
    STATUSLINE_SIFT,
    STATUSLINE_SEPARATOR,
    POPUP,
    POPUP_SCROLL,
    CONTEXT,
    MENU,
    MENU_SELECTED,
    MENU_SCROLL,
    WINDOW,
    WINDOW_FOCUSED,
    TABLINE,
    TABLINE_ACTIVE,
    BUFFERLINE,
    BUFFERLINE_ACTIVE,
    CURSORLINE_PRIMARY,
];

/// `ui_scopes::VIRTUAL_TEXT` matches [`UiScopes`](super::UiScopes)'s own
/// `virtual_text` field name. The scope resolves as the fallback every
/// other `ui.virtual.*` scope dot-trims to.
pub const VIRTUAL_TEXT: &str = "ui.virtual";
pub const VIRTUAL_INDENT_GUIDE: &str = "ui.virtual.indent-guide";
pub const VIRTUAL_WHITESPACE: &str = "ui.virtual.whitespace";
/// Resolved in `hume-editor/src/editor/decoration_providers.rs`, not
/// `compute_ui`: inlay hints are a per-frame LSP overlay, not one of
/// `UiScopes`'s eagerly pre-resolved styles.
pub const VIRTUAL_INLAY_HINT: &str = "ui.virtual.inlay-hint";
pub const VIRTUAL_INVISIBLE: &str = "ui.virtual.invisible";
/// The labels drawn over the words `goto-word` and `add-selection-at-word`
/// can pick. Resolved in
/// `hume-editor/src/editor/decoration_providers.rs`, as
/// [`VIRTUAL_INLAY_HINT`] is.
pub const VIRTUAL_JUMP_LABEL: &str = "ui.virtual.jump-label";

/// Every virtual-text name above, in the theme editor catalog's "Virtual"
/// display order (not `compute_ui`'s own field order).
pub const VIRTUAL: &[&str] = &[
    VIRTUAL_TEXT,
    VIRTUAL_INDENT_GUIDE,
    VIRTUAL_WHITESPACE,
    VIRTUAL_INLAY_HINT,
    VIRTUAL_INVISIBLE,
    VIRTUAL_JUMP_LABEL,
];
