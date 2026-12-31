use std::borrow::Cow;
use std::rc::Rc;

use crate::editor::asker::{Asker, FilePermit, ProgramDir, Restricted};
use crate::editor::commands::{CommandPane, FocusedPane, NativeBody};
use crate::editor::error::CommandError;
use crate::editor::jump_list::JumpRule;
use crate::editor::paste_plan::PlannedPaste;
use hume_core::Count;
use hume_editing::edit::Edited;
use hume_editing::state::EditState;
use hume_engine::pipeline::EngineView;
use hume_engine::types::EditorMode;
use hume_ops::motion::ParsedElements;
use hume_ops::pair::ParsedStrings;
use hume_ops::search::SearchDirection;
use hume_ops::{LineEnd, MotionMode, WhitespaceSide, WordCtx};
use hume_rope::cluster::ClusterRange;
use hume_treesitter::textobjects::{Direction, ObjectKind, ObjectSpan};

// ── Native command target shape ──────────────────────────────────────────────

/// Function pointer for an [`EditorCmdBody::Pane`] handler: acts through `t`,
/// a pane proven live and showing its buffer, not necessarily the focused
/// pane.
pub(in crate::editor) type PaneCmdFn = fn(
    &mut super::super::EditorState,
    &mut EngineView,
    CommandPane,
    Count,
    MotionMode,
) -> Result<(), CommandError>;

/// Function pointer for an [`EditorCmdBody::FocusedPane`] handler: acts
/// through the focused pane, which the [`FocusedPane`] argument proves.
pub(in crate::editor) type FocusedCmdFn = fn(
    &mut super::super::EditorState,
    &mut EngineView,
    FocusedPane,
    Count,
    MotionMode,
) -> Result<(), CommandError>;

/// Function pointer for an [`EditorCmdBody::FocusedPaste`] handler: a
/// [`FocusedCmdFn`] that hands back the paste it planned, for the code that
/// dispatched it to finish.
pub(in crate::editor) type PasteCmdFn = fn(
    &mut super::super::EditorState,
    &mut EngineView,
    FocusedPane,
    Count,
    MotionMode,
) -> Result<PlannedPaste, CommandError>;

/// Function pointer for an [`EditorCmdBody::PaneChar`] handler: a
/// [`PaneCmdFn`] that also takes the character its operand names (a key read
/// after the command was dispatched, or a `call!` argument). The character is
/// required: a key dispatched without one reads it from the next key first,
/// and a `call!` without one raises.
pub(in crate::editor) type PaneCharCmdFn = fn(
    &mut super::super::EditorState,
    &mut EngineView,
    CommandPane,
    Count,
    MotionMode,
    char,
) -> Result<(), CommandError>;

/// Function pointer for an [`EditorCmdBody::PaneText`] handler: a
/// [`PaneCmdFn`] that also takes the text its operand names (typed at the
/// command's prompt, or a `call!` argument). The text is required: a key
/// dispatched without one opens the prompt first, and a `call!` without one
/// raises.
pub(in crate::editor) type PaneTextCmdFn = fn(
    &mut super::super::EditorState,
    &mut EngineView,
    CommandPane,
    Count,
    MotionMode,
    &str,
) -> Result<(), CommandError>;

/// Function pointer for an [`OutsideBody::Pane`] handler: a [`PaneCmdFn`]
/// that changes a file, with the proof that whoever asked may.
pub(in crate::editor) type OutsidePaneCmdFn = fn(
    &mut super::super::EditorState,
    &mut EngineView,
    CommandPane,
    Count,
    MotionMode,
    FilePermit,
) -> Result<(), CommandError>;

/// Function pointer for an [`OutsideBody::PaneText`] handler: a
/// [`PaneTextCmdFn`] that starts a program, with the directory it starts
/// in.
pub(in crate::editor) type ProgramTextCmdFn = fn(
    &mut super::super::EditorState,
    &mut EngineView,
    CommandPane,
    Count,
    MotionMode,
    &str,
    ProgramDir,
) -> Result<(), CommandError>;

/// Function pointer for an [`EditorCmdBody::PaneWord`] body: the selections
/// once the user picked a word of their text. The word takes the whitespace
/// the buffer's `word-selects-whitespace` names.
pub(in crate::editor) type PickedWordFn =
    fn(EditState, ClusterRange, MotionMode, Option<WhitespaceSide>) -> EditState;

/// The prompt a [`EditorCmdBody::PaneText`] command opens to read its text
/// operand when dispatched without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum TextPrompt {
    Search(SearchDirection),
    Sift,
    /// The `|` line `pipe` reads its shell command from.
    Shell,
}

impl TextPrompt {
    /// What the operand this prompt reads is, for a message about it.
    pub(in crate::editor) fn operand_noun(self) -> &'static str {
        match self {
            Self::Search(_) | Self::Sift => "a pattern",
            Self::Shell => "a shell command",
        }
    }
}

/// Body shape for [`NativeCommand::EditorCmd`]: decides at compile time
/// whether `(call! "cmd" pane)` may act on a non-focused pane, and which
/// operand, if any, the command takes.
///
/// A command that moves focus, changes the focused pane's buffer, or touches
/// focus-bound state (a mode layer, sticky Extend, an Insert/paste session)
/// is `FocusedPane`, so an async caller must prove its handle is the focus
/// instead of acting on whatever is focused when it runs. Everything else is
/// `Pane`.
#[derive(Clone, Copy)]
pub(in crate::editor) enum EditorCmdBody {
    Pane(PaneCmdFn),
    FocusedPane(FocusedCmdFn),
    FocusedPaste(PasteCmdFn),
    PaneChar(PaneCharCmdFn),
    PaneText(PaneTextCmdFn, TextPrompt),
    PaneWord(PickedWordFn),
    Outside(OutsideBody),
}

/// The body of a command that changes a file or starts a program. Its
/// handler takes a proof only the [`Asker`]
/// of a dispatch gives, so it runs for nobody who may not reach outside the
/// editor, and the shape is what tells a script's `call!` so.
#[derive(Clone, Copy)]
pub(in crate::editor) enum OutsideBody {
    Pane(OutsidePaneCmdFn),
    PaneText(ProgramTextCmdFn, TextPrompt),
}

/// An [`OutsideBody`] with the proof its handler takes.
pub(in crate::editor) enum Permitted {
    Pane(OutsidePaneCmdFn, FilePermit),
    PaneText(ProgramTextCmdFn, TextPrompt, ProgramDir),
}

impl OutsideBody {
    /// This body with the proof `asker`, who asked for its command, gets
    /// for it from `state`: the one place that says which proof a body
    /// takes. `Err` where whoever asked may not reach outside the editor.
    pub(in crate::editor) fn permitted(
        self,
        state: &super::super::EditorState,
        asker: &Asker,
    ) -> Result<Permitted, Restricted> {
        Ok(match self {
            Self::Pane(f) => Permitted::Pane(f, asker.file_permit()?),
            Self::PaneText(f, prompt) => Permitted::PaneText(f, prompt, state.program_dir(asker)?),
        })
    }
}

// ── Command metadata for dispatch bookkeeping ────────────────────────────────

/// What a selection command does to the selections. The dot-repeat
/// selection recipe (`EditorState::update_recipe`, for a
/// [`SelectionRole::recipe_step`] command) and the selection history
/// (`selection_history::Record::of`) both read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum SelectionEffect {
    /// Moves the selections in Move mode and grows them in Extend mode.
    /// Every `Motion` carries this.
    Extends,
    /// Establishes an extent of its own (`select-line`, `ms(`, `m/`).
    Establishes,
    /// Transforms the extent already staged
    /// (`copy-selection-on-next-line`/`-prev-line`, `keep-primary-selection`).
    /// Replayed alone from a fresh cursor it would rebuild nothing, so as a
    /// recipe step it always appends.
    Composes,
}

/// What a command that builds selections does to them, and whether
/// dot-repeat replays it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) struct SelectionRole {
    pub effect: SelectionEffect,
    /// Whether dot-repeat records this command as a selection-recipe step,
    /// to replay before the edit. `true` for every `Motion` and
    /// `Selection`; an `EditorCmd` opts in, its operand recorded with it. A
    /// command whose replay would not rebuild the same extent
    /// (`select-last-insertion` reads the last insertion) or would leave
    /// changed state that a later command reads (`search-forward` writes the
    /// search pattern) is no step, and clears the recipe. A step that reads
    /// the search pattern (`select-all-matches`, `search-next`) replays with
    /// the one current at `.`, unlike `=`'s recorded find: an edit on every
    /// match usually leaves none of the first pattern to find.
    pub recipe_step: bool,
}

/// A command's bookkeeping properties, which the dispatch pipeline reads
/// instead of matching on the command variant.
///
/// Each field is one independent behaviour read by one dispatch stage. The
/// variant-to-property mapping lives only in `NativeCommand::meta()` and
/// `plain_meta`; the struct is `Copy` and carries no name so `meta()` stays
/// cheap enough that no caller re-`match`es the variant for a single bit.
#[derive(Debug, Clone, Copy)]
pub(in crate::editor) struct CmdMeta {
    /// What this command does to the selections, `None` for a command that
    /// builds none. `Extends` for every motion; `Selection` and `EditorCmd`
    /// set it per command. An `EditorCmd` can build a replayable extent from
    /// editor state, as `select-all-matches` (`m/`) does from the search
    /// pattern.
    pub selection: Option<SelectionRole>,
    /// Whether this command is a cursor motion rather than a selection
    /// builder, edit, or editor action. Selection commands are not: staging
    /// a text object is not navigation the jump list records.
    pub is_motion: bool,
    /// Whether this command defers the paste-session commit: `true` only for
    /// the ring-cycle commands (`[`/`]`), which fold into one undo step with
    /// the original paste.
    pub defers_paste_commit: bool,
    /// The jump this command declares, recorded however far the cursor
    /// moves (goto, search, page scroll, `select-all`, buffer switches).
    pub jump: Option<JumpRule>,
    /// Whether this command is a visual-line motion (`move-down`/`move-up`).
    /// Read only by [`Self::jump_rule`]. It does not gate the sticky
    /// display column, which a `Selection` keeps and clears itself.
    pub is_visual_move: bool,
    /// Whether `.` replays this command, and so whether the interactive
    /// inputs its code opens are recorded rather than ending the change in
    /// flight (`EditorState::waiting_input`).
    pub repeatable: bool,
    /// Whether this command exits sticky Extend mode after it runs: `true`
    /// for the buffer-modifying selection acts (`delete`, `paste-*`,
    /// `replace`, `surround-add`). `yank` keeps the selection, and `change`
    /// leaves through Insert.
    pub clears_extend: bool,
    /// Whether this command's landing spot should be re-aligned in the
    /// viewport per `EditorSettings::object_jump_align`, after it runs.
    /// `true` only for `Motion`'s forward object-jump family (`}`,
    /// `goto-next-<kind>`).
    pub aligns_view: bool,
    /// Whether only a key may run this command, so a script's `call!`
    /// refuses it. `true` for a command whose effect lands after its
    /// dispatch returns, so after the script's own later calls. Each such
    /// command states its reason where it is registered
    /// (`registry/defaults/`).
    pub key_only: bool,
}

impl CmdMeta {
    /// The rule the pipeline records this command's jump under: its
    /// declared [`Self::jump`], else [`JumpRule::PrimaryPastThreshold`] for a
    /// motion. `None` for a command that does not move the cursor, which
    /// the pipeline runs outside `with_jump`: no jump-list snapshot, and a
    /// still-open Insert session keeps its pinned typed run.
    ///
    /// A script command or `Lazy` stub cannot declare motion semantics, so it
    /// answers `None`: the jump list does not record a script motion, and a
    /// pinned typed run survives it.
    pub(in crate::editor) fn jump_rule(&self) -> Option<JumpRule> {
        self.jump.or_else(|| {
            (self.is_motion || self.is_visual_move).then_some(JumpRule::PrimaryPastThreshold)
        })
    }
}

/// Function pointer for an [`Edit`](NativeCommand::Edit) handler.
pub(in crate::editor) type EditFn = fn(EditState) -> Edited;

// ── MappableCommand ───────────────────────────────────────────────────────────

/// Body shape for `Motion`/`Selection`'s `fun` field.
///
/// `Word` serves the word family (`w`/`W`/`b`/`B`, `mm`/`MM`, `miw`/`maw`),
/// which also needs the buffer's `word-chars` and effective
/// `word-selects-whitespace`. The word motions stay `Motion` rather than
/// `EditorCmd` because only the `Motion` variant sets
/// [`CmdMeta::is_motion`], which the jump list and dot-repeat read.
#[derive(Clone, Copy)]
pub(in crate::editor) enum SelectionBody {
    Plain(fn(EditState, usize, MotionMode) -> EditState),
    /// A command that searches from each selection for a target (a bracket
    /// pair or a paragraph): `None` when no selection found one, and the
    /// pipeline then refuses the command.
    Seek(fn(EditState, usize, MotionMode) -> Option<EditState>),
    Word(fn(EditState, usize, WordCtx<'_>) -> EditState),
    /// `goto-line-end`, whose landing the pipeline resolves per pane through
    /// `line_end_for`.
    LineEnd(fn(EditState, usize, MotionMode, LineEnd) -> EditState),
    Structural(StructuralBody),
    /// `goto-matching-pair`, a [`Self::Seek`] that pairs tags by the elements
    /// the buffer's grammar parses, run through `commands/structural.rs`,
    /// which collects them only when a selection asks.
    Elements(fn(EditState, MotionMode, &dyn ParsedElements) -> Option<EditState>),
    /// `m i`/`m a` with a quote char, run through `commands/quote.rs`,
    /// which reads the strings the buffer's grammars parse.
    Quote {
        quote: char,
        object: fn(EditState, MotionMode, char, &ParsedStrings<'_>) -> Option<EditState>,
    },
}

/// A structural command as data (kind × span, kind × direction), run by the
/// one interpreter in `commands/structural.rs`.
#[derive(Clone, Copy)]
pub(in crate::editor) enum StructuralBody {
    /// `m i <k>` / `m a <k>`: the smallest captured `<kind>.<span>` object at
    /// each cursor, or the kind's lexical form where none encloses it.
    /// Extend mode cannot grow an object to a parent that shares its end (a
    /// nested `def` closing where its class closes), the same limit the
    /// bracket objects have.
    Select { kind: ObjectKind, span: ObjectSpan },
    /// `goto-next-<k>` / `goto-prev-<k>`. A kind with a lexical form uses it
    /// in a buffer whose grammar does not define the kind.
    Goto { kind: ObjectKind, dir: Direction },
    /// `m i a` / `m a a`: `parameter.inside`, with the lexical scan as
    /// fallback.
    Argument { around: bool },
    /// `m i v` / `m a v`: the value of the smallest entry at each cursor, or
    /// the entry with its separator comma.
    Value { around: bool },
}

/// A command that can be bound to a key. The keymap trie stores command
/// names; the registry resolves them to `MappableCommand` values at dispatch
/// time.
///
/// Every [`NativeCommand`] variant's `fun` is a [`NativeBody`], whose private
/// field only `commands::pipeline::run_body` reads, so no caller can run a
/// body past `commands::run`'s bookkeeping (jump list, dot-repeat, paste
/// session).
#[derive(Clone)]
pub(in crate::editor) enum MappableCommand {
    /// A command implemented in Rust.
    Native(NativeCommand),
    /// A command implemented as a Scheme lambda.
    ScriptBacked(ScriptCommand),
    /// A placeholder for a lazy plugin command that has not yet been loaded.
    ///
    /// Registered by `CommandHost::register_lazy_commands` as `declare-plugin!`
    /// processes its `#:commands` entries. When dispatched, the owning
    /// plugin's body is evaluated, the stub is replaced by the real
    /// `ScriptBacked` command, and dispatch re-runs.
    Lazy {
        name: Rc<str>,
        plugin: hume_scripting::attribution::EntryId,
    },
}

/// What the editor shows in place of a doc for a command whose plugin has
/// not loaded: the plugin, but not the entry file that defines the command.
fn not_loaded_doc(entry: &hume_scripting::attribution::EntryId) -> String {
    format!("({}, not loaded)", entry.plugin)
}

impl MappableCommand {
    /// The command's registered name.
    ///
    /// Returns the stored `Rc` so the dispatch pipeline can keep the name
    /// past the registry borrow without a copy.
    pub(in crate::editor) fn name(&self) -> &Rc<str> {
        match self {
            Self::Native(cmd) => cmd.name(),
            Self::ScriptBacked(cmd) => &cmd.name,
            Self::Lazy { name, .. } => name,
        }
    }

    /// The doc the editor shows for the command. A lazy stub has none until
    /// its plugin loads, so it names the plugin instead.
    pub(in crate::editor) fn shown_doc(&self) -> Cow<'_, str> {
        match self {
            Self::Native(cmd) => Cow::Borrowed(cmd.doc()),
            Self::ScriptBacked(cmd) => Cow::Borrowed(&cmd.doc),
            Self::Lazy { plugin, .. } => Cow::Owned(not_loaded_doc(plugin)),
        }
    }

    /// The first line of [`Self::shown_doc`]: what a list of commands shows
    /// beside one.
    pub(in crate::editor) fn summary(&self) -> String {
        self.shown_doc()
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned()
    }

    /// Declarative metadata for the dispatch pipeline.
    #[cfg(test)]
    pub(in crate::editor) fn meta(&self) -> CmdMeta {
        match self {
            Self::Native(cmd) => cmd.meta(),
            Self::ScriptBacked(cmd) => cmd.meta(),
            Self::Lazy { .. } => plain_meta(false),
        }
    }

    /// Whether a script can reach this command with `call!`. A
    /// [`CmdMeta::key_only`] command runs only from a key.
    pub(in crate::editor) fn runs_from_script(&self) -> bool {
        match self {
            Self::Native(cmd) => !cmd.meta().key_only,
            Self::ScriptBacked(_) | Self::Lazy { .. } => true,
        }
    }

    /// Whether the command acts only on an Insert session. Only a native
    /// command can say so.
    pub(in crate::editor) fn insert_only(&self) -> bool {
        matches!(
            self,
            Self::Native(NativeCommand::EditorCmd {
                insert_only: true,
                ..
            })
        )
    }

    /// Whether a Ctrl-key may run this command as a one-shot extend. A Scheme
    /// command always may: its lambda receives `extend` as its third
    /// argument, after pane and count.
    pub(in crate::editor) fn is_extendable(&self) -> bool {
        match self {
            Self::Native(cmd) => cmd.is_extendable(),
            Self::ScriptBacked(_) | Self::Lazy { .. } => true,
        }
    }

    /// Whether a key runs this command extending with the editor in `mode`:
    /// in Extend mode, or where the key asks for it (`key_extends`: a
    /// one-shot Ctrl extend, or a binding that always extends), for a
    /// command that can extend.
    pub(in crate::editor) fn extends(&self, mode: EditorMode, key_extends: bool) -> bool {
        (mode == EditorMode::Extend || key_extends) && self.is_extendable()
    }
}

/// A command implemented in Rust, run synchronously by `commands::run`.
#[derive(Clone)]
pub(in crate::editor) enum NativeCommand {
    /// Motion that repeats `count` times. Always extendable: its
    /// `MotionMode` selects Move or Extend at dispatch time.
    Motion {
        name: Rc<str>,
        doc: Cow<'static, str>,
        fun: NativeBody<SelectionBody>,
        /// The jump this motion declares, recorded however far the cursor
        /// moves. Used for goto commands.
        jump: Option<JumpRule>,
        /// Whether this motion's landing spot is re-aligned after it runs.
        aligns_view: bool,
    },
    /// Selection or text-object operation, taking a count and a
    /// `MotionMode`; a body that needs neither ignores it.
    Selection {
        name: Rc<str>,
        doc: Cow<'static, str>,
        fun: NativeBody<SelectionBody>,
        /// The jump this command declares, recorded however far the cursor
        /// moves. Used for `select-all` (`%`).
        jump: Option<JumpRule>,
        /// `Establishes` for most selection commands, `Composes` for the few
        /// that transform what is already staged.
        selection_effect: SelectionEffect,
    },
    /// Buffer edit with no extra arguments. Never extendable: it takes no
    /// `MotionMode`.
    Edit {
        name: Rc<str>,
        doc: Cow<'static, str>,
        fun: NativeBody<EditFn>,
        /// Whether `.` replays this command: `false` for internal primitives
        /// like `delete-char-backward`.
        repeatable: bool,
    },
    /// Editor-level command on `EditorState` + `EngineView`, plus the target
    /// its [`EditorCmdBody`] variant demands: mode changes, register access,
    /// undo groups, parameterized motions (find/till/replace).
    ///
    /// An `Err` is reported at its own severity: `CommandError::transient`
    /// for a boundary condition ("no match"), `CommandError::new` for a real
    /// failure. A no-op returns `Ok(())`.
    EditorCmd {
        name: Rc<str>,
        doc: Cow<'static, str>,
        fun: NativeBody<EditorCmdBody>,
        /// `true` only for the ring-cycle commands (`[`/`]`).
        defers_paste_commit: bool,
        repeatable: bool,
        /// The jump this command declares, recorded however far the cursor
        /// moves. Used for search jumps, page scrolls and buffer switches.
        jump: Option<JumpRule>,
        /// Whether this command is a visual-line motion (`move-down`/`-up`).
        visual_move: bool,
        /// Whether a Ctrl-key may run this command as a one-shot extend.
        /// `Motion`/`Selection` always may and `Edit` never may, so only
        /// `EditorCmd` carries the flag. It is the opt-in of a command whose
        /// role is not [`SelectionEffect::Extends`]: an `Extends` command
        /// always may, and its registration leaves the flag unset.
        extendable: bool,
        clears_extend: bool,
        /// `None` unless the registration sets one.
        selection: Option<SelectionRole>,
        key_only: bool,
        /// Whether the command acts only on an Insert session, so a list of
        /// what a key can run outside Insert mode leaves it out unless a key
        /// there runs it.
        insert_only: bool,
    },
}

impl NativeCommand {
    /// The command's registered name.
    pub(in crate::editor) fn name(&self) -> &Rc<str> {
        match self {
            Self::Motion { name, .. }
            | Self::Selection { name, .. }
            | Self::Edit { name, .. }
            | Self::EditorCmd { name, .. } => name,
        }
    }

    /// One-line description of the command.
    fn doc(&self) -> &str {
        match self {
            Self::Motion { doc, .. }
            | Self::Selection { doc, .. }
            | Self::Edit { doc, .. }
            | Self::EditorCmd { doc, .. } => doc.as_ref(),
        }
    }

    /// Declarative metadata for the dispatch pipeline.
    pub(in crate::editor) fn meta(&self) -> CmdMeta {
        match self {
            Self::Motion {
                jump, aligns_view, ..
            } => CmdMeta {
                selection: Some(SelectionRole {
                    effect: SelectionEffect::Extends,
                    recipe_step: true,
                }),
                is_motion: true,
                defers_paste_commit: false,
                jump: *jump,
                is_visual_move: false,
                repeatable: false,
                clears_extend: false,
                aligns_view: *aligns_view,
                key_only: false,
            },
            Self::Selection {
                jump,
                selection_effect,
                ..
            } => CmdMeta {
                selection: Some(SelectionRole {
                    effect: *selection_effect,
                    recipe_step: true,
                }),
                is_motion: false,
                defers_paste_commit: false,
                jump: *jump,
                is_visual_move: false,
                repeatable: false,
                clears_extend: false,
                aligns_view: false,
                key_only: false,
            },
            Self::Edit { repeatable, .. } => plain_meta(*repeatable),
            Self::EditorCmd {
                defers_paste_commit,
                repeatable,
                jump,
                visual_move,
                clears_extend,
                selection,
                key_only,
                ..
            } => CmdMeta {
                selection: *selection,
                is_motion: false,
                defers_paste_commit: *defers_paste_commit,
                jump: *jump,
                is_visual_move: *visual_move,
                repeatable: *repeatable,
                clears_extend: *clears_extend,
                aligns_view: false,
                key_only: *key_only,
            },
        }
    }

    /// Whether a Ctrl-key may run this command as a one-shot extend.
    pub(in crate::editor) fn is_extendable(&self) -> bool {
        match self {
            Self::Motion { .. } | Self::Selection { .. } => true,
            Self::Edit { .. } => false,
            Self::EditorCmd {
                extendable,
                selection,
                ..
            } => {
                *extendable || selection.is_some_and(|role| role.effect == SelectionEffect::Extends)
            }
        }
    }
}

/// A command implemented as a Scheme lambda.
///
/// Dispatched by [`hume_scripting::SchemeHost::call_script_cmd`], which
/// applies `body.proc` directly; `call!` applies it inside the run that
/// called it.
///
/// Every script command is extendable (a Ctrl-key passes `extend = #t`).
/// Dot-repeat is opt-in via `#:repeatable #t` in `(define-command! …)`.
#[derive(Clone)]
pub(in crate::editor) struct ScriptCommand {
    pub(in crate::editor) name: Rc<str>,
    pub(in crate::editor) doc: Rc<str>,
    pub(in crate::editor) body: hume_scripting::ScriptCmdBody,
}

impl ScriptCommand {
    /// Declarative metadata for the dispatch pipeline.
    pub(in crate::editor) fn meta(&self) -> CmdMeta {
        plain_meta(self.body.repeatable)
    }
}

/// A script function (`define-function!`): a procedure scripts reach by
/// name through `call!`. Keys resolve names through
/// `CommandRegistry::get_mappable`, which never answers one, so no key, no
/// `run-command-as-key!` and no list of what a key can run reaches it.
pub(in crate::editor) enum ScriptFunction {
    Defined {
        name: Rc<str>,
        body: hume_scripting::ScriptFnBody,
    },
    /// A lazy plugin's function whose plugin has not loaded, like
    /// [`MappableCommand::Lazy`].
    Lazy {
        name: Rc<str>,
        plugin: hume_scripting::attribution::EntryId,
    },
}

impl ScriptFunction {
    /// The function's registered name.
    pub(in crate::editor) fn name(&self) -> &Rc<str> {
        let (Self::Defined { name, .. } | Self::Lazy { name, .. }) = self;
        name
    }
}

/// The metadata of a native edit, a script command or a `Lazy` stub: only
/// `repeatable` varies.
fn plain_meta(repeatable: bool) -> CmdMeta {
    CmdMeta {
        selection: None,
        is_motion: false,
        defers_paste_commit: false,
        jump: None,
        is_visual_move: false,
        repeatable,
        clears_extend: false,
        aligns_view: false,
        key_only: false,
    }
}

/// A registry command ready to run, as `Editor::resolve_mappable` returns
/// it: a `Lazy` stub is activated into its script command first, so
/// `Editor::dispatch` never sees one.
pub(in crate::editor) enum Dispatchable {
    Native(NativeCommand),
    Script(ScriptCommand),
}

impl Dispatchable {
    /// Declarative metadata for the dispatch pipeline.
    pub(in crate::editor) fn meta(&self) -> CmdMeta {
        match self {
            Self::Native(cmd) => cmd.meta(),
            Self::Script(cmd) => cmd.meta(),
        }
    }
}

/// A command invocable from the `:` command line. It shares
/// [`super::CommandRegistry`]'s namespace with [`MappableCommand`]s, and its
/// body takes an optional argument and a `!` flag rather than a count.
pub(in crate::editor) struct TypedCommand {
    /// Canonical name, e.g. `"write"`; the registry key.
    pub name: Cow<'static, str>,
    /// One line, shown beside the name in the `:` menu and under the usage
    /// in the command's help. Empty for a lazy stub.
    pub doc: Cow<'static, str>,
    /// Other names the `:` line runs the command by, e.g. `w`.
    pub aliases: Vec<Cow<'static, str>>,
    pub body: TypedBody,
}

impl TypedCommand {
    /// The command's name, then its aliases.
    pub(in crate::editor) fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.name)
            .chain(&self.aliases)
            .map(AsRef::as_ref)
    }

    /// What the command takes on the `:` line; `None` for a lazy stub, whose
    /// procedure is not known until its plugin loads.
    pub(in crate::editor) fn takes(&self) -> Option<Takes<'_>> {
        match &self.body {
            TypedBody::Native { native, .. } => Some(native.takes()),
            TypedBody::Script(body) => Some(Takes::of_script(body)),
            TypedBody::Lazy(_) => None,
        }
    }

    /// The doc the `:` line shows for the command. A lazy stub has none
    /// until its plugin loads, so it names the plugin instead.
    pub(in crate::editor) fn shown_doc(&self) -> Cow<'_, str> {
        match &self.body {
            TypedBody::Lazy(entry) => Cow::Owned(not_loaded_doc(entry)),
            TypedBody::Native { .. } | TypedBody::Script(_) => Cow::Borrowed(&self.doc),
        }
    }
}

/// What `%` and `#` mean in a typed command's `:` argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArgExpansion {
    /// A whole-token `%` becomes the current file's path and `#` the
    /// alternate file's.
    Paths,
    /// The argument reaches the command as typed.
    Verbatim,
}

/// How a [`TypedCommand`] executes when dispatched from `:`. `call!` does
/// not reach a typed command: `Script`/`Lazy` mean its body is a Scheme lambda
/// from `(define-typed-command! …)`, run only from the `:` line.
pub(in crate::editor) enum TypedBody {
    /// A command implemented in Rust. Receives the editor, the pane focused
    /// when the `:` line was confirmed (captured once, so a body never reads
    /// focus after its own work may have moved it), and the inputs its
    /// [`NativeTyped`] shape takes.
    ///
    /// It takes `&mut Editor` rather than an `EditorCmd`'s split borrows: it
    /// never runs while the script host is borrowed, and `:e` and
    /// `:set buffer language=` need the shell-level `scripting` field.
    Native {
        native: NativeTyped,
        /// The jump this command declares, which the `:` dispatcher records
        /// in the focused pane's jump list.
        jump: Option<JumpRule>,
    },
    /// The lambda receives the leading part of `(pane arg force)` its
    /// `params` names.
    Script(hume_scripting::ScriptTypedCmdBody),
    /// A lazy plugin's typed command that has not been loaded yet, like
    /// [`MappableCommand::Lazy`].
    Lazy(hume_scripting::attribution::EntryId),
}

/// Whether a typed command takes an argument and a `!`, and how its usage
/// reads. The `:` line refuses either one the command does not take.
#[derive(Debug, Clone, Copy)]
pub(in crate::editor) struct Takes<'a> {
    arg: ArgTaken<'a>,
    force: ForceTaken,
}

/// Whether a typed command takes an argument. A `usage` is the argument's
/// notation as the help box and a usage refusal show it after the name,
/// optional brackets included (`[<path>]`).
#[derive(Debug, Clone, Copy)]
enum ArgTaken<'a> {
    Never,
    /// A script command declares no usage unless `#:usage` gives one.
    Optional {
        usage: Option<&'a str>,
        input: ArgInput<'a>,
    },
    /// It cannot run without one.
    Required {
        usage: &'a str,
        input: ArgInput<'a>,
    },
}

/// How a typed command's argument is completed and expanded.
#[derive(Debug, Clone, Copy)]
struct ArgInput<'a> {
    /// The name of the argument's completion source in
    /// `completion::SourceRegistry`, looked up at completion time so a
    /// Scheme typed command's `#:complete` can name a native or
    /// script-registered source. A name with no source logs only a
    /// `Severity::Trace` line; a built-in names its source through the
    /// constant beside that source's registration
    /// (`completion::THEME_SOURCE` and siblings).
    completer: Option<&'a str>,
    expansion: ArgExpansion,
}

/// When a typed command takes a `!`.
#[derive(Debug, Clone, Copy)]
enum ForceTaken {
    Never,
    Always,
    /// Only on a line with no argument.
    WithoutArg,
}

impl<'a> Takes<'a> {
    /// What a script typed command's lambda takes: an argument when it has a
    /// second injected parameter, a `!` when it has a third. Its usage and
    /// completer are `#:usage` and `#:complete`, which registration refuses
    /// on a lambda that takes no argument, and its `%`/`#` expand to paths.
    pub(in crate::editor) fn of_script(body: &'a hume_scripting::ScriptTypedCmdBody) -> Self {
        let params = body.params.count();
        Self {
            arg: if params >= 2 {
                ArgTaken::Optional {
                    usage: body.usage.as_deref(),
                    input: ArgInput {
                        completer: body.completer.as_deref(),
                        expansion: ArgExpansion::Paths,
                    },
                }
            } else {
                ArgTaken::Never
            },
            force: if params >= 3 {
                ForceTaken::Always
            } else {
                ForceTaken::Never
            },
        }
    }

    /// Whether the command reads an argument.
    pub(in crate::editor) fn takes_arg(&self) -> bool {
        self.input().is_some()
    }

    /// The name of the completion source of the command's argument.
    pub(in crate::editor) fn completer(&self) -> Option<&'a str> {
        self.input()?.completer
    }

    fn input(&self) -> Option<ArgInput<'a>> {
        match self.arg {
            ArgTaken::Never => None,
            ArgTaken::Optional { input, .. } | ArgTaken::Required { input, .. } => Some(input),
        }
    }

    /// How the typed command `name` is typed: `:name`, then `[!]` when it
    /// takes a `!`, then its argument's usage. A command that takes a `!`
    /// only with no argument shows the two forms apart, `:name <usage> |
    /// :name!`.
    pub(in crate::editor) fn usage_line(&self, name: &str) -> String {
        let usage = match self.arg {
            ArgTaken::Optional {
                usage: Some(usage), ..
            }
            | ArgTaken::Required { usage, .. } => Some(usage),
            ArgTaken::Never | ArgTaken::Optional { usage: None, .. } => None,
        };
        match (self.force, usage) {
            (ForceTaken::Never, Some(usage)) => format!(":{name} {usage}"),
            (ForceTaken::Never, None) => format!(":{name}"),
            (ForceTaken::Always, Some(usage)) => format!(":{name}[!] {usage}"),
            (ForceTaken::Always | ForceTaken::WithoutArg, None) => format!(":{name}[!]"),
            (ForceTaken::WithoutArg, Some(usage)) => format!(":{name} {usage} | :{name}!"),
        }
    }

    /// The error for the typed command `name` given no argument, or one not
    /// in the shape its usage gives: a typo to correct, shown and not
    /// logged.
    fn usage_refusal(&self, name: &str) -> CommandError {
        CommandError::transient(format!("Usage: {}", self.usage_line(name)))
    }

    /// `arg` and `force` for the typed command `name`, refusing either one
    /// it does not take, and a missing argument it requires. `expand_paths`
    /// expands `%` and `#` in an accepted argument whose command declares
    /// that expansion, so a refusal is what the user sees, not an expansion
    /// error.
    pub(in crate::editor) fn accept(
        self,
        name: &str,
        arg: Option<&str>,
        force: bool,
        expand_paths: impl FnOnce(&str) -> Result<String, CommandError>,
    ) -> Result<Accepted, CommandError> {
        if arg.is_some() && matches!(self.arg, ArgTaken::Never) {
            return Err(refusal(name, "takes no argument"));
        }
        match (force, self.force) {
            (true, ForceTaken::Never) => return Err(refusal(name, "takes no `!`")),
            (true, ForceTaken::WithoutArg) if arg.is_some() => {
                return Err(refusal(name, "takes no `!` with an argument"));
            }
            _ => {}
        }
        if let (None, ArgTaken::Required { .. }) = (arg, self.arg) {
            return Err(self.usage_refusal(name));
        }
        let arg = arg
            .zip(self.input())
            .map(|(arg, input)| match input.expansion {
                ArgExpansion::Paths => expand_paths(arg),
                ArgExpansion::Verbatim => Ok(arg.to_owned()),
            })
            .transpose()?;
        Ok(Accepted { arg, force })
    }
}

/// The error for a typed command `name` refusing what was typed: an
/// argument or `!` it does not take is the user's mistake, not noise to
/// drop.
fn refusal(name: &str, reason: &str) -> CommandError {
    CommandError::new(format!("`:{name}` {reason}"))
}

/// What a typed command was given on the `:` line. Only [`Takes::accept`]
/// builds one, so a body never runs on an input its command refuses.
pub(in crate::editor) struct Accepted {
    arg: Option<String>,
    force: bool,
}

impl Accepted {
    pub(in crate::editor) fn arg(&self) -> Option<&str> {
        self.arg.as_deref()
    }

    pub(in crate::editor) fn force(&self) -> bool {
        self.force
    }
}

/// What a [`NativeTyped::ArgOrForce`] body gets: the argument, or with none,
/// whether `!` was typed.
#[derive(Debug, Clone, Copy)]
pub(in crate::editor) enum ArgOrForceInput<'a> {
    Arg(&'a str),
    Bare { force: bool },
}

type NativeResult = Result<(), CommandError>;

/// Why a [`NativeTyped::ArgRequired`] body did not run to completion.
#[derive(Debug)]
pub(in crate::editor) enum ArgError {
    /// The argument is not in the shape the command's usage gives. The
    /// dispatcher refuses it with that usage, as it refuses a missing one.
    Usage,
    /// The command failed.
    Failed(CommandError),
}

impl From<CommandError> for ArgError {
    fn from(e: CommandError) -> Self {
        Self::Failed(e)
    }
}

/// A native typed command's body, by the inputs it takes. The shape is the
/// declaration [`Takes`] reads, so a body cannot read an input the `:`
/// line would refuse.
///
/// Every shape that reads an argument carries its [`NativeArg`], so a
/// built-in command cannot take an argument without saying how it is
/// written, and cannot complete or expand one it does not take.
#[derive(Clone, Copy)]
pub(in crate::editor) enum NativeTyped {
    Bare(fn(&mut super::super::Editor, FocusedPane) -> NativeResult),
    Arg(
        fn(&mut super::super::Editor, FocusedPane, Option<&str>) -> NativeResult,
        NativeArg,
    ),
    /// An argument the body cannot run without. A line without one, or with
    /// one the body finds malformed, is refused with the usage.
    ArgRequired(
        fn(&mut super::super::Editor, FocusedPane, &str) -> Result<(), ArgError>,
        NativeArg,
    ),
    Force(fn(&mut super::super::Editor, FocusedPane, bool) -> NativeResult),
    /// An argument, or a `!` on a line with none.
    ArgOrForce(
        fn(&mut super::super::Editor, FocusedPane, ArgOrForceInput<'_>) -> NativeResult,
        NativeArg,
    ),
    /// [`Self::Force`] for a body that changes a file, with the proof that
    /// whoever typed the line may.
    OutsideForce(fn(&mut super::super::Editor, FocusedPane, bool, FilePermit) -> NativeResult),
    /// An optional argument and a `!`, for a body that changes a file,
    /// with the same proof.
    OutsideArgForce(
        fn(&mut super::super::Editor, FocusedPane, Option<&str>, bool, FilePermit) -> NativeResult,
        NativeArg,
    ),
}

/// A built-in typed command's argument: how it is written, completed and
/// expanded.
#[derive(Clone, Copy)]
pub(in crate::editor) struct NativeArg {
    usage: &'static str,
    input: ArgInput<'static>,
}

impl NativeArg {
    /// An argument written as `usage`, with no completer, whose `%` and `#`
    /// expand to paths.
    pub(in crate::editor) const fn new(usage: &'static str) -> Self {
        Self {
            usage,
            input: ArgInput {
                completer: None,
                expansion: ArgExpansion::Paths,
            },
        }
    }

    /// Completed from the source named `source`.
    pub(in crate::editor) const fn completer(mut self, source: &'static str) -> Self {
        self.input.completer = Some(source);
        self
    }

    /// Passed as typed, without `%`/`#` path expansion.
    pub(in crate::editor) const fn verbatim(mut self) -> Self {
        self.input.expansion = ArgExpansion::Verbatim;
        self
    }
}

impl NativeTyped {
    pub(in crate::editor) fn takes(self) -> Takes<'static> {
        let optional = |arg: NativeArg| ArgTaken::Optional {
            usage: Some(arg.usage),
            input: arg.input,
        };
        let (arg, force) = match self {
            Self::Bare(_) => (ArgTaken::Never, ForceTaken::Never),
            Self::Arg(_, arg) => (optional(arg), ForceTaken::Never),
            Self::ArgRequired(_, arg) => (
                ArgTaken::Required {
                    usage: arg.usage,
                    input: arg.input,
                },
                ForceTaken::Never,
            ),
            Self::Force(_) | Self::OutsideForce(_) => (ArgTaken::Never, ForceTaken::Always),
            Self::OutsideArgForce(_, arg) => (optional(arg), ForceTaken::Always),
            Self::ArgOrForce(_, arg) => (optional(arg), ForceTaken::WithoutArg),
        };
        Takes { arg, force }
    }

    /// Runs the body of the typed command `name` with the inputs its shape
    /// takes, `input` having been accepted by [`Self::takes`]. A body that
    /// changes a file gets its proof from `asker`, who typed the line, and
    /// is refused without one.
    pub(in crate::editor) fn run(
        self,
        name: &str,
        ed: &mut super::super::Editor,
        fp: FocusedPane,
        input: &Accepted,
        asker: &Asker,
    ) -> NativeResult {
        let (arg, force) = (input.arg(), input.force());
        let permit = || {
            asker
                .file_permit()
                .map_err(|why| CommandError::new(why.refusal(name)))
        };
        match self {
            Self::OutsideForce(f) => f(ed, fp, force, permit()?),
            Self::OutsideArgForce(f, _) => f(ed, fp, arg, force, permit()?),
            Self::Bare(f) => f(ed, fp),
            Self::Arg(f, _) => f(ed, fp, arg),
            Self::ArgRequired(f, _) => f(ed, fp, arg.expect("a missing argument is refused"))
                .map_err(|e| match e {
                    ArgError::Usage => self.takes().usage_refusal(name),
                    ArgError::Failed(e) => e,
                }),
            Self::Force(f) => f(ed, fp, force),
            Self::ArgOrForce(f, _) => {
                debug_assert!(arg.is_none() || !force, "`!` with an argument is refused");
                f(
                    ed,
                    fp,
                    arg.map_or(ArgOrForceInput::Bare { force }, ArgOrForceInput::Arg),
                )
            }
        }
    }
}
