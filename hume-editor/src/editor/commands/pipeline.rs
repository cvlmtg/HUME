//! The native command dispatch pipeline: `run_body` executes a command's own
//! effect; the `step_*` functions are the bookkeeping (dot-repeat, jump
//! list, selection recipe, sticky extend) that wraps every dispatch,
//! composed into one pipeline by `run`.

use std::rc::Rc;

use hume_engine::pipeline::EngineView;

use crate::editor::EditorState;
use crate::editor::asker::{Asker, FilePermit, ProgramDir, Restricted};
use crate::editor::dispatch::CmdCtx;
use crate::editor::error::CommandError;
use crate::editor::jump_list::with_jump;
use crate::editor::paste_plan::PlannedPaste;
use crate::editor::registry::{
    CmdMeta, EditFn, EditorCmdBody, FocusedCmdFn, NativeCommand, OutsidePaneCmdFn, PaneCharCmdFn,
    PaneCmdFn, PaneTextCmdFn, PasteCmdFn, Permitted, PickedWordFn, ProgramTextCmdFn, SelectionBody,
    TextPrompt,
};
use crate::editor::replay::{Answer, InputOpener, NewChange, SelectionStep, record_change};
use crate::editor::selection_history::Record;
use crate::editor::settings::ObjectJumpAlign;
use hume_core::{CommandArg, PaneRef, Severity};
use hume_ops::{MotionMode, WordCtx};
use hume_rope::cluster::ClusterRange;

use super::quote::seek_quote_pair;
use super::structural::{seek_elements, seek_structural};
use super::target::{CommandPane, FocusedPane, TargetError};
use super::{
    apply_pane_edit, apply_pane_motion, effective_word_chars, effective_word_whitespace,
    line_end_for, seek_pane_motion,
};

/// A native command's target: the pane its body acts through, typed by
/// whether it is the focused pane. Private to this module: the only way to
/// get one is bound to a body that needs exactly that variant, inside
/// [`Bound`]; nothing outside this file ever names `Target` at all, so a
/// caller cannot pair a `Target::Pane` with a body that requires focus (see
/// [`Bound`]'s own doc for why that pairing is ruled out).
///
/// A `FocusedPane`-only body ([`Bound::FocusedCmd`]) never holds a `Target`
/// at all. It carries a bare [`FocusedPane`] directly, since it has no
/// `Target::Pane` case to be confused with. Every other body's `Target` still
/// comes back [`Self::Focused`] when the resolved pane happens to be focus:
/// [`Self::resolve`] is the only place that checks, so `Self::Pane(t)`
/// reaching anywhere else already means `t` is *not* the focused pane.
#[derive(Clone, Copy)]
enum Target {
    Pane(CommandPane),
    Focused(FocusedPane),
}

impl Target {
    /// `handle`'s target for a body that accepts any pane showing its
    /// buffer: the `(call! "cmd" pane)` path, where the pane need not be
    /// focused. A handle that does name the focused pane still comes back
    /// [`Self::Focused`] (see this type's own doc), checked once, here,
    /// rather than re-derived by every reader.
    fn resolve(
        state: &EditorState,
        view: &EngineView,
        handle: PaneRef,
    ) -> Result<Self, TargetError> {
        let t = CommandPane::resolve(state, view, handle)?;
        Ok(match FocusedPane::of(t, view) {
            Some(fp) => Self::Focused(fp),
            None => Self::Pane(t),
        })
    }

    /// The pane the body acts through, whichever variant this is.
    fn pane(self) -> CommandPane {
        match self {
            Self::Pane(t) => t,
            Self::Focused(fp) => fp.pane(),
        }
    }

    /// This target as the focused pane, if it is one. Decides which
    /// BEFORE/AFTER bookkeeping steps in [`run`] run. A dispatch through a
    /// pane other than focus (a `call!` from a hook) never touches the
    /// focused pane's paste session, typed run, dot-repeat recipe, or Extend
    /// flag: those describe what the user is doing in the pane they're
    /// looking at, not what a hook just did elsewhere.
    fn focused(self) -> Option<FocusedPane> {
        match self {
            Self::Focused(fp) => Some(fp),
            Self::Pane(_) => None,
        }
    }
}

// ── Native dispatch funnel ──────────────────────────────────────────────────

/// Wraps a [`NativeCommand`] variant's body (`SelectionBody`, the
/// `Edit` fn pointer, or an
/// [`EditorCmdBody`])
/// so that destructuring `NativeCommand::Motion { fun, .. }` (or any of its
/// three siblings) anywhere outside this file yields an opaque value with no
/// way to call it. `.0` is readable only here, where it's defined: the one
/// place a native variant's body may actually run, unwrapped once by
/// [`BoundCommand::focused`]/[`BoundCommand::resolve`] into a [`Bound`] that
/// [`run`] then carries through the same bookkeeping every dispatch needs
/// (paste-session commit, jump-list update, dot-repeat recording). A second
/// naked match on `fun` elsewhere would silently drop that whole cluster.
///
/// No public accessor by design: [`Self::new`] is the only part of this type
/// that registration code outside `commands` (`registry/defaults/`) ever
/// touches. A private field is enforced by the compiler everywhere, tests
/// included, where a source-scanning lint checking for the destructuring
/// pattern by hand would miss one `rustfmt` wraps across lines, and would
/// never scan `tests/` directories.
#[derive(Clone, Copy)]
pub(in crate::editor) struct NativeBody<F>(F);

impl<F> NativeBody<F> {
    pub(in crate::editor) fn new(body: F) -> Self {
        Self(body)
    }
}

// ── Body bound to its target ────────────────────────────────────────────────

/// A native command's fn-pointer body, paired with the target it will act
/// through. One arm per body shape, each carrying exactly the target type
/// that shape's signature needs: `FocusedCmd` a bare [`FocusedPane`], every
/// other arm a [`Target`] (`Pane` or `Focused`, since those bodies accept
/// either). A loose `(NativeCommand, Target)` pair would allow pairing an
/// `EditorCmdBody::FocusedPane` handler with a `Target::Pane` built for some
/// other command. Only a runtime check could catch that, as a panic in
/// release builds, reachable by any caller that constructs a `Target`
/// independently of the body it's handed to. A `Bound` cannot express that pair at all: there is no variant whose
/// fields are `(FocusedCmdFn, Target)`.
///
/// Built only by [`BoundCommand::focused`]/[`BoundCommand::resolve`], which
/// derive each arm's target from the very `NativeCommand` they destructure,
/// never from an independently-obtained `Target`, and by
/// [`BoundCommand::word`], which takes its body from a [`PendingWord`].
enum Bound {
    /// Motion + Selection: both wrap [`SelectionBody`], dispatched
    /// identically.
    Selection(SelectionBody, Target),
    Edit(EditFn, Target),
    /// `EditorCmdBody::Pane`.
    Pane(PaneCmdFn, Target),
    /// `EditorCmdBody::FocusedPane`.
    FocusedCmd(FocusedCmdFn, FocusedPane),
    /// `EditorCmdBody::FocusedPaste`.
    Paste(PasteCmdFn, FocusedPane),
    /// `EditorCmdBody::PaneChar`, with the character its operand named.
    PaneChar(PaneCharCmdFn, Target, char),
    /// `EditorCmdBody::PaneText`, with the pattern its operand named.
    PaneText(PaneTextCmdFn, Target, String),
    /// `EditorCmdBody::PaneWord`, with the word the user picked.
    PaneWord(PickedWordFn, Target, ClusterRange),
    /// `OutsideBody::Pane`, with the proof that whoever asked may change a
    /// file.
    OutsidePane(OutsidePaneCmdFn, Target, FilePermit),
    /// `OutsideBody::PaneText`, with the text its operand named and the
    /// directory its program starts in.
    Program(ProgramTextCmdFn, Target, String, ProgramDir),
}

impl Bound {
    /// The pane this body acts through, whichever arm this is.
    fn pane(&self) -> CommandPane {
        match self {
            Self::Selection(_, t)
            | Self::Edit(_, t)
            | Self::Pane(_, t)
            | Self::PaneChar(_, t, _)
            | Self::PaneText(_, t, _)
            | Self::PaneWord(_, t, _)
            | Self::OutsidePane(_, t, _)
            | Self::Program(_, t, _, _) => t.pane(),
            Self::FocusedCmd(_, fp) | Self::Paste(_, fp) => fp.pane(),
        }
    }

    /// This body's target as the focused pane, if it is one. See
    /// [`Target::focused`].
    fn focused(&self) -> Option<FocusedPane> {
        match self {
            Self::Selection(_, t)
            | Self::Edit(_, t)
            | Self::Pane(_, t)
            | Self::PaneChar(_, t, _)
            | Self::PaneText(_, t, _)
            | Self::PaneWord(_, t, _)
            | Self::OutsidePane(_, t, _)
            | Self::Program(_, t, _, _) => t.focused(),
            Self::FocusedCmd(_, fp) | Self::Paste(_, fp) => Some(*fp),
        }
    }

    /// The operand this body was bound with, as a recorded change or
    /// recipe step hands it back on replay. A picked word is none: it names
    /// a place in one text, where a replay starts from another cursor.
    fn operand(&self) -> Option<CommandArg> {
        match self {
            Self::PaneChar(_, _, ch) => Some(CommandArg::Char(*ch)),
            Self::PaneText(_, _, text) | Self::Program(_, _, text, _) => {
                Some(CommandArg::Text(text.clone()))
            }
            Self::Selection(..)
            | Self::Edit(..)
            | Self::Pane(..)
            | Self::FocusedCmd(..)
            | Self::Paste(..)
            | Self::PaneWord(..)
            | Self::OutsidePane(..) => None,
        }
    }
}

/// Why a command's operand doesn't fit the body it was handed to. Checked
/// once, while binding, so a body never runs with an operand it can't use
/// and an operand is never dropped unread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum ArgError {
    /// A command that takes no operand was given one.
    Unexpected,
    /// The operand is the wrong kind for the body: a string for a character
    /// command, or a character for a text command.
    WrongKind(CommandArg),
}

impl std::fmt::Display for ArgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unexpected => write!(f, "takes no argument"),
            Self::WrongKind(CommandArg::Text(_)) => write!(f, "needs a character, got a string"),
            Self::WrongKind(CommandArg::Char(_)) => {
                write!(f, "takes a text argument, got a character")
            }
        }
    }
}

/// The operand of a character command.
fn char_operand(arg: CommandArg) -> Result<char, ArgError> {
    match arg {
        CommandArg::Char(ch) => Ok(ch),
        text @ CommandArg::Text(_) => Err(ArgError::WrongKind(text)),
    }
}

/// The operand of a text command.
fn text_operand(arg: CommandArg) -> Result<String, ArgError> {
    match arg {
        CommandArg::Text(s) => Ok(s),
        ch @ CommandArg::Char(_) => Err(ArgError::WrongKind(ch)),
    }
}

/// The operand a native command was dispatched without, to read from the
/// user before it runs.
pub(in crate::editor) struct Missing {
    /// The command waiting for the operand.
    pub(super) cmd: NativeCommand,
    /// Whether starting the read commits the open paste session, as the
    /// command's own run would ([`step_paste_commit`]): it targets the
    /// focused pane and doesn't defer the commit.
    pub(super) commits_paste: bool,
    /// How its operand read opens: a repeatable command's read seeds its
    /// own change rather than ending one in flight.
    pub(super) opener: InputOpener,
    pub(super) operand: MissingOperand,
}

pub(super) enum MissingOperand {
    /// The next key's character.
    Char,
    /// Text typed at `prompt`, opened in the focused pane `fp`.
    Text { prompt: TextPrompt, fp: FocusedPane },
    /// A word of the view of `pane`, the pane the command resolved to,
    /// picked by a label read, for the `body` that takes it.
    Word {
        body: PickedWordFn,
        pane: CommandPane,
    },
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.operand {
            MissingOperand::Char => write!(f, "needs a character"),
            MissingOperand::Text { prompt, .. } => write!(f, "needs {}", prompt.operand_noun()),
            MissingOperand::Word { .. } => write!(f, "needs a word picked in view"),
        }
    }
}

/// A native command waiting for its operand, run on `pane` as dispatched
/// with `ctx` once the user supplies it ([`run_collected`](super::run_collected)).
#[derive(Clone)]
pub(in crate::editor) struct PendingDispatch {
    pub(in crate::editor) cmd: NativeCommand,
    pub(in crate::editor) pane: PaneRef,
    pub(in crate::editor) ctx: CmdCtx,
    /// Who asked for the command, which the operand's arrival does not
    /// change.
    pub(in crate::editor) asker: Asker,
}

/// A word command waiting for the word a label read picks, run on `pane`
/// as dispatched with `ctx` once it has
/// ([`run_picked`](super::run_picked)). It holds the command's word body
/// itself, so the picked word binds to no other shape.
pub(in crate::editor) struct PendingWord {
    name: Rc<str>,
    meta: CmdMeta,
    body: PickedWordFn,
    pub(in crate::editor) pane: PaneRef,
    ctx: CmdCtx,
    asker: Asker,
}

impl PendingWord {
    /// `pending`, whose command's body is `body`.
    pub(super) fn new(pending: PendingDispatch, body: PickedWordFn) -> Self {
        let PendingDispatch {
            cmd,
            pane,
            ctx,
            asker,
        } = pending;
        Self {
            name: cmd.name().clone(),
            meta: cmd.meta(),
            body,
            pane,
            ctx,
            asker,
        }
    }

    pub(in crate::editor) fn name(&self) -> &Rc<str> {
        &self.name
    }
}

/// Refuses an operand handed to a command that takes none.
fn no_operand(arg: Option<CommandArg>) -> Result<(), ArgError> {
    match arg {
        None => Ok(()),
        Some(_) => Err(ArgError::Unexpected),
    }
}

/// Why a command's body does not fit what it was dispatched with: its
/// handle didn't resolve ([`TargetError`]), its operand doesn't fit it
/// ([`ArgError`]), or it takes one and was given none where none is read
/// ([`Missing`]).
pub(in crate::editor) enum Unfit {
    Target(TargetError),
    Arg(ArgError),
    Missing(Missing),
}

impl std::fmt::Display for Unfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Target(e) => e.fmt(f),
            Self::Arg(e) => e.fmt(f),
            Self::Missing(missing) => missing.fmt(f),
        }
    }
}

/// Why a command did not bind.
pub(in crate::editor) enum Unbound {
    Unfit(Unfit),
    /// The command reaches outside the editor and whoever asked for it may
    /// not.
    Restricted(Restricted),
}

impl Unbound {
    /// Report why command `name` did not bind, for a dispatch with no
    /// script caller to raise to (a keypress, a dot-repeat replay, a
    /// collected operand). A refusal to reach outside the editor is worded
    /// as a script's own call is refused.
    pub(in crate::editor) fn report(&self, state: &mut EditorState, name: &str) {
        match self {
            Self::Restricted(why) => state.report(Severity::Warning, why.refusal(name)),
            Self::Unfit(unfit) => state.report(Severity::Error, format!("{name}: {unfit}")),
        }
    }
}

impl From<Restricted> for Unbound {
    fn from(why: Restricted) -> Self {
        Self::Restricted(why)
    }
}

impl From<TargetError> for Unbound {
    fn from(e: TargetError) -> Self {
        Self::Unfit(Unfit::Target(e))
    }
}

impl From<ArgError> for Unbound {
    fn from(e: ArgError) -> Self {
        Self::Unfit(Unfit::Arg(e))
    }
}

/// Why [`BoundCommand::focused`] could not bind `cmd`: it was given no
/// operand and is to read one, or it did not bind for `why`.
pub(in crate::editor) enum FocusedBindError {
    NeedsOperand(Missing),
    Unbound { name: Rc<str>, why: Box<Unbound> },
}

/// Bind `cmd`'s body to its target, then to its operand `arg`: `any`
/// resolves the target of a body that runs on any pane, `focused` that of a
/// body bound to the focused pane. A body that reaches outside the editor
/// is bound to the proof `asker`, who asked for `cmd`, gets for it from
/// `state`, and refused without one before its target is resolved. `Err`
/// when `cmd` takes an operand it was given none of, once its target
/// resolved.
fn bind_body<E: From<ArgError> + From<Restricted>>(
    cmd: NativeCommand,
    arg: Option<CommandArg>,
    any: impl FnOnce() -> Result<Target, E>,
    focused: impl FnOnce() -> Result<FocusedPane, E>,
    state: &EditorState,
    asker: &Asker,
) -> Result<Result<Bound, E>, Missing> {
    let body = match cmd {
        NativeCommand::Motion { fun, .. } | NativeCommand::Selection { fun, .. } => {
            any().and_then(|t| {
                no_operand(arg)?;
                Ok(Bound::Selection(fun.0, t))
            })
        }
        NativeCommand::Edit { fun, .. } => any().and_then(|t| {
            no_operand(arg)?;
            Ok(Bound::Edit(fun.0, t))
        }),
        NativeCommand::EditorCmd { fun, .. } => match fun.0 {
            EditorCmdBody::Pane(f) => any().and_then(|t| {
                no_operand(arg)?;
                Ok(Bound::Pane(f, t))
            }),
            EditorCmdBody::FocusedPane(f) => focused().and_then(|fp| {
                no_operand(arg)?;
                Ok(Bound::FocusedCmd(f, fp))
            }),
            EditorCmdBody::FocusedPaste(f) => focused().and_then(|fp| {
                no_operand(arg)?;
                Ok(Bound::Paste(f, fp))
            }),
            EditorCmdBody::PaneChar(f) => match arg {
                Some(arg) => any().and_then(|t| Ok(Bound::PaneChar(f, t, char_operand(arg)?))),
                None => match any() {
                    Ok(t) => {
                        let focused = t.focused().is_some();
                        return Err(missing(&cmd, focused, MissingOperand::Char));
                    }
                    Err(e) => Err(e),
                },
            },
            EditorCmdBody::PaneText(f, prompt) => {
                bind_text(&cmd, arg, prompt, any, focused, |t, text| {
                    Bound::PaneText(f, t, text)
                })?
            }
            EditorCmdBody::Outside(body) => match body.permitted(state, asker) {
                Err(why) => Err(why.into()),
                Ok(Permitted::Pane(f, permit)) => any().and_then(|t| {
                    no_operand(arg)?;
                    Ok(Bound::OutsidePane(f, t, permit))
                }),
                // The prompt opens once the program is known to be let.
                Ok(Permitted::PaneText(f, prompt, dir)) => {
                    bind_text(&cmd, arg, prompt, any, focused, |t, text| {
                        Bound::Program(f, t, text, dir)
                    })?
                }
            },
            EditorCmdBody::PaneWord(body) => {
                let target = any().and_then(|t| {
                    no_operand(arg)?;
                    Ok(t)
                });
                match target {
                    Ok(t) => {
                        let operand = MissingOperand::Word {
                            body,
                            pane: t.pane(),
                        };
                        return Err(missing(&cmd, t.focused().is_some(), operand));
                    }
                    Err(e) => Err(e),
                }
            }
        },
    };
    Ok(body)
}

/// Bind a body of `cmd` that takes text: `bound` makes it of the target
/// `any` resolves and the text `arg` holds. Given no `arg`, `Err` for the
/// text to be read from `prompt`, which opens in the focused pane.
fn bind_text<E: From<ArgError>>(
    cmd: &NativeCommand,
    arg: Option<CommandArg>,
    prompt: TextPrompt,
    any: impl FnOnce() -> Result<Target, E>,
    focused: impl FnOnce() -> Result<FocusedPane, E>,
    bound: impl FnOnce(Target, String) -> Bound,
) -> Result<Result<Bound, E>, Missing> {
    match arg {
        Some(arg) => Ok(any().and_then(|t| Ok(bound(t, text_operand(arg)?)))),
        None => match focused() {
            Ok(fp) => Err(missing(cmd, true, MissingOperand::Text { prompt, fp })),
            Err(e) => Ok(Err(e)),
        },
    }
}

/// `cmd` needs `operand` read before it runs, on the focused pane when
/// `focused`.
fn missing(cmd: &NativeCommand, focused: bool, operand: MissingOperand) -> Missing {
    let meta = cmd.meta();
    Missing {
        cmd: cmd.clone(),
        commits_paste: focused && !meta.defers_paste_commit,
        opener: if meta.repeatable {
            InputOpener::RepeatableOperand
        } else {
            InputOpener::Code
        },
        operand,
    }
}

/// Whether whoever `asker` names may have the command `cmd` run: `Err`
/// for one that reaches outside the editor when they may not, as binding
/// it would refuse. Asked when a command is queued, so the code that asked
/// hears the refusal.
pub(in crate::editor) fn permit(
    state: &EditorState,
    cmd: &NativeCommand,
    asker: &Asker,
) -> Result<(), Restricted> {
    match cmd {
        NativeCommand::EditorCmd { fun, .. } => match fun.0 {
            EditorCmdBody::Outside(body) => body.permitted(state, asker).map(drop),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

/// A native command resolved against its target: the single value
/// [`run`]/[`run_body`] accept, replacing the `(NativeCommand, Target)`
/// pair [`Bound`]'s own doc explains. Built only by [`Self::focused`]/
/// [`Self::resolve`], which always derive `body`'s target from `cmd`'s own
/// shape, and by [`Self::word`], whose body takes any pane, so there is no
/// way to construct one whose body and target disagree.
pub(in crate::editor) struct BoundCommand {
    name: Rc<str>,
    meta: CmdMeta,
    body: Bound,
}

impl BoundCommand {
    /// Bind `cmd` and its operand `arg` to the focused pane, the shape every
    /// keypress and dot-repeat replay dispatch through.
    pub(in crate::editor) fn focused(
        state: &EditorState,
        cmd: NativeCommand,
        fp: FocusedPane,
        arg: Option<CommandArg>,
        asker: &Asker,
    ) -> Result<Self, FocusedBindError> {
        let name = cmd.name().clone();
        let meta = cmd.meta();
        match bind_body(
            cmd,
            arg,
            || Ok(Target::Focused(fp)),
            || Ok(fp),
            state,
            asker,
        ) {
            Ok(Ok(body)) => Ok(Self { name, meta, body }),
            Ok(Err(why)) => Err(FocusedBindError::Unbound {
                name,
                why: Box::new(why),
            }),
            Err(missing) => Err(FocusedBindError::NeedsOperand(missing)),
        }
    }

    /// Bind `cmd` to the pane `handle` names: the `(call! "cmd" pane)` path
    /// (`EditorHostImpl::run_command_sync`), where the pane need not be
    /// focused unless `cmd`'s own body requires it. A body that accepts any
    /// pane still comes back bound to the focused pane when `handle` happens
    /// to name it (see [`Target::resolve`]'s own doc).
    pub(in crate::editor) fn resolve(
        state: &EditorState,
        view: &EngineView,
        cmd: NativeCommand,
        handle: PaneRef,
        arg: Option<CommandArg>,
        asker: &Asker,
    ) -> Result<Self, Unbound> {
        let name = cmd.name().clone();
        let meta = cmd.meta();
        let body = bind_body(
            cmd,
            arg,
            || Target::resolve(state, view, handle).map_err(Unbound::from),
            || FocusedPane::resolve(state, view, handle).map_err(Unbound::from),
            state,
            asker,
        )
        .map_err(|missing| Unbound::Unfit(Unfit::Missing(missing)))??;
        Ok(Self { name, meta, body })
    }

    /// Bind `pending` to its pane and to `word`, the word the user picked
    /// for it, a word of the text that pane shows. Returns the command with
    /// the context it was dispatched with.
    pub(in crate::editor) fn word(
        state: &EditorState,
        view: &EngineView,
        pending: PendingWord,
        word: ClusterRange,
    ) -> Result<(Self, CmdCtx, Asker), TargetError> {
        let PendingWord {
            name,
            meta,
            body,
            pane,
            ctx,
            asker,
        } = pending;
        let target = Target::resolve(state, view, pane)?;
        let body = Bound::PaneWord(body, target, word);
        Ok((Self { name, meta, body }, ctx, asker))
    }

    fn pane(&self) -> CommandPane {
        self.body.pane()
    }

    /// This command's target as the focused pane, if it is one. See
    /// [`Target::focused`]. Named apart from [`Self::focused`] (the
    /// constructor), which it would otherwise shadow.
    fn target_focused(&self) -> Option<FocusedPane> {
        self.body.focused()
    }

    /// The operand this command was bound with.
    fn operand(&self) -> Option<CommandArg> {
        self.body.operand()
    }

    /// Whether this command's body plans a paste.
    pub(in crate::editor) fn plans_paste(&self) -> bool {
        matches!(self.body, Bound::Paste(..))
    }
}

// ── Native command body execution ───────────────────────────────────────────

/// Run a bound native command's body with no dispatch bookkeeping: [`run`]
/// wraps it with the bookkeeping every dispatch needs, and dot-repeat replay
/// ([`crate::editor::Editor::replay_recipe`]) runs its selection-recipe steps
/// through it directly.
///
/// Its outcome is [`Refused`] when the body refused. The body's `Err` is
/// reported here at the error's own severity (search's "no match" is
/// transient, statusline only; an I/O failure is logged; see
/// `CommandError::new` vs `::transient`), and every `Err` counts as a
/// refusal regardless of severity: rollback is about whether an edit
/// happened, not about how loudly the failure is recorded.
pub(in crate::editor) fn run_body(
    state: &mut EditorState,
    view: &mut EngineView,
    bound: BoundCommand,
    ctx: &CmdCtx,
) -> CommandOutcome {
    let count = ctx.count;
    let motion_mode = if ctx.extend {
        MotionMode::Extend
    } else {
        MotionMode::Move
    };
    let outcome = match bound.body {
        Bound::Selection(fun, target) => {
            let t = target.pane();
            let buf = t.bid(view);
            match fun {
                SelectionBody::Plain(fun) => {
                    apply_pane_motion(state, view, t, |st| fun(st, count.get(), motion_mode));
                    Ok(())
                }
                SelectionBody::Seek(fun) => {
                    seek_pane_motion(state, view, t, |st| fun(st, count.get(), motion_mode))
                }
                SelectionBody::LineEnd(fun) => {
                    let end = line_end_for(state, t.pid(), buf);
                    apply_pane_motion(state, view, t, |st| fun(st, count.get(), motion_mode, end));
                    Ok(())
                }
                SelectionBody::Word(fun) => {
                    let doc = state.buffers.get(buf);
                    let ctx = WordCtx {
                        mode: motion_mode,
                        whitespace: effective_word_whitespace(doc, &state.settings),
                        chars: effective_word_chars(doc, &state.settings),
                    };
                    // Can't route through `apply_pane_motion` (takes `&mut
                    // EditorState` wholesale): `ctx.chars` borrows out of
                    // `state.buffers`, which must stay borrowed alongside
                    // the `&mut state.panes.entries` the motion itself needs:
                    // exactly the disjoint-borrow case `apply_doc_motion`
                    // exists to take directly.
                    crate::editor::doc_ops::apply_doc_motion(
                        &state.buffers,
                        &mut state.panes.entries,
                        t.pid(),
                        buf,
                        |st| fun(st, count.get(), ctx),
                    );
                    Ok(())
                }
                SelectionBody::Structural(body) => {
                    seek_structural(state, view, t, body, count.get(), motion_mode)
                }
                SelectionBody::Elements(fun) => seek_elements(state, view, t, |st, elements| {
                    fun(st, motion_mode, elements)
                }),
                SelectionBody::Quote { quote, object } => {
                    seek_quote_pair(state, view, t, |st, strings| {
                        object(st, motion_mode, quote, strings)
                    })
                }
            }
            .map(|()| PlannedPaste::NONE)
        }
        Bound::Edit(fun, target) => {
            let t = target.pane();
            // `apply_pane_edit` itself routes into the grouped path when an
            // edit group is already open (insert session or dot-repeat
            // replay), so the edit composes into the open group rather than
            // creating a standalone undo revision. `Err` when another pane
            // holds one instead: same reporting shape as `EditorCmd`'s
            // fallible arms below.
            no_paste(apply_pane_edit(state, view, t, fun))
        }
        // Any target will do: a focused pane is also a pane.
        Bound::Pane(f, target) => no_paste(f(state, view, target.pane(), count, motion_mode)),
        Bound::FocusedCmd(f, fp) => no_paste(f(state, view, fp, count, motion_mode)),
        Bound::Paste(f, fp) => f(state, view, fp, count, motion_mode),
        Bound::PaneChar(f, target, ch) => {
            no_paste(f(state, view, target.pane(), count, motion_mode, ch))
        }
        Bound::PaneText(f, target, text) => {
            no_paste(f(state, view, target.pane(), count, motion_mode, &text))
        }
        Bound::OutsidePane(f, target, permit) => {
            no_paste(f(state, view, target.pane(), count, motion_mode, permit))
        }
        Bound::Program(f, target, text, dir) => no_paste(f(
            state,
            view,
            target.pane(),
            count,
            motion_mode,
            &text,
            dir,
        )),
        Bound::PaneWord(f, target, word) => {
            let t = target.pane();
            let whitespace =
                effective_word_whitespace(state.buffers.get(t.bid(view)), &state.settings);
            apply_pane_motion(state, view, t, |st| f(st, word, motion_mode, whitespace));
            Ok(PlannedPaste::NONE)
        }
    };
    outcome.map_err(|e| {
        state.report_error(&e);
        Refused
    })
}

/// The outcome of a body that plans no paste.
fn no_paste(outcome: Result<(), CommandError>) -> Result<PlannedPaste, CommandError> {
    outcome.map(|()| PlannedPaste::NONE)
}

/// What running a native command did: the paste its body planned, which
/// the caller finishes, or [`Refused`].
pub(in crate::editor) type CommandOutcome = Result<PlannedPaste, Refused>;

/// A command body refused, and its error was reported.
pub(in crate::editor) struct Refused;

// ── Dispatch step functions ─────────────────────────────────────────────────

// ── Shared steps (used by both native and script dispatch paths) ──────────────

/// Commit paste session unless the command defers it (ring-cycle pastes).
pub(in crate::editor) fn step_paste_commit(state: &mut EditorState, defers: bool) {
    if !defers {
        state.commit_paste_session();
    }
}

// ── AFTER (native steps) ────────────────────────────────────────────────────

/// Re-align the viewport after a forward object jump (`}`,
/// `goto-next-<kind>`), per `EditorSettings::object_jump_align`.
///
/// `Top`/`Center` delegate to `view_top`/`view_center` verbatim (the same
/// primitives `z k`/`z z` call), so there is exactly one implementation of
/// "put the head at this viewport row". `moved` is `with_jump`'s
/// result: a `}` press on the last paragraph finds nothing and must not
/// yank the viewport around on every repeated press.
pub(in crate::editor::commands::pipeline) fn step_align_view(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    aligns_view: bool,
    moved: bool,
) {
    if !(aligns_view && moved) {
        return;
    }
    match state.settings.scroll_jump_align {
        ObjectJumpAlign::Off => {}
        ObjectJumpAlign::Top => super::view_top(state, view, t.pid()),
        ObjectJumpAlign::Center => super::view_center(state, view, t.pid()),
    }
}

/// Exit sticky Extend mode after a selection-consuming edit.
///
/// Mirrors the "done selecting" signal of `;` (collapse) and Vim's visual-mode
/// operator exit. `set_extend(false)` only ever writes `Base`'s own flag: a
/// `change` command (which already entered Insert by the time the AFTER
/// block runs) is unaffected either way, visibly or otherwise: `Base` isn't
/// the current mode layer while Insert is open, and `push_mode_layer`
/// already cleared the flag on the way in.
pub(in crate::editor::commands::pipeline) fn step_clear_extend(
    state: &mut EditorState,
    clears_extend: bool,
) {
    if clears_extend {
        state.input.set_extend(false);
    }
}

// ── Native dispatch pipeline (composed from step functions) ────────────────

/// Execute a native command through the full dispatch pipeline. The
/// keypress path binds via [`BoundCommand::focused`]; `(call! "cmd" pane)`
/// (`EditorHostImpl::run_command_sync`) binds via [`BoundCommand::resolve`],
/// which may name a pane other than the focused one.
///
/// Its [`CommandOutcome`] says whether the body refused outright (see
/// [`run_body`]) and carries the paste the body planned:
/// `Editor::finish_command` finishes it, and `run_command_sync` parks it for
/// the `%finish-paste!` after the script's `call!`, forwarding whether the
/// body ran as the outcome of the dispatch. A refusal already reported
/// itself via `state.report` inside the body.
///
/// Composed from the step functions above. Every BEFORE/AFTER step that
/// touches focus-bound state (paste session, typed run, dot-repeat recipe,
/// Extend flag) runs only when `bound`'s target is the focused pane (see
/// [`Target::focused`]). Jump-list capture/record and view alignment run
/// against the target's own pane either way.
pub(in crate::editor) fn run(
    state: &mut EditorState,
    view: &mut EngineView,
    bound: BoundCommand,
    ctx: CmdCtx,
) -> CommandOutcome {
    let meta = bound.meta;
    // Clone the name once, before the body consumes `bound`.
    let name = bound.name.clone();
    // A command cannot be both repeatable (an edit that modifies the buffer)
    // and a selection-builder (a pure cursor movement): the fresh-recording
    // begin below and update_recipe would both fire. This is a property
    // of the registry, fixed at registration time, so it's checked once for
    // every command by
    // `registry::tests::no_command_is_both_repeatable_and_a_selection_builder`
    // rather than re-probed here on every dispatch.
    let pane = bound.pane();
    let focused = bound.target_focused();
    // BEFORE
    if focused.is_some() {
        step_paste_commit(state, meta.defers_paste_commit);
    }
    let pre_recipe = focused.and_then(|_| state.take_recipe(meta.repeatable));
    // `pre_recipe` is the new change's selection recipe, and is dropped
    // rather than restored into `state.selection_recipe`: every repeatable
    // command builds no selections (enforced by
    // `registry::tests::no_command_is_both_repeatable_and_a_selection_builder`),
    // so `update_recipe` below clears it unconditionally.
    let change = pre_recipe.map(|recipe| NewChange {
        command: name.clone(),
        count: ctx.count,
        seed: bound.operand().map(Answer::from),
        recipe,
    });
    // A recipe step records its operand, and the find a replayed `=` or `-`
    // repeats, as they were before the body ran.
    let step = focused
        .and(meta.selection)
        .filter(|role| role.recipe_step)
        .map(|role| {
            let step = SelectionStep {
                command: name,
                ctx,
                operand: bound.operand(),
                last_find: state.last_find,
            };
            (role.effect, step)
        });
    // Only snapshot the selection when the command records into the
    // selection history, which is also every case update_recipe could push
    // a step in: a Move-mode Motion (the overwhelming majority of
    // keypresses) needs none.
    let recording = meta
        .selection
        .and_then(|role| Record::of(role.effect, ctx.extend))
        .map(|record| state.begin_selection_record(view, pane, record));

    // BODY: bound moved in; meta captured above.
    // A cursor-moving command runs inside the jump list's capture. Selection
    // commands are excluded from that rule: a large text-object selection is
    // a select-then-act staging step, so only those declaring a jump record.
    let (outcome, moved) = record_change(state, change, ctx.register, |state| {
        let (outcome, moved) = match meta.jump_rule() {
            Some(rule) => with_jump(state, view, pane, rule, |state, view| {
                run_body(state, view, bound, &ctx)
            }),
            None => (run_body(state, view, bound, &ctx), false),
        };
        let ran = outcome.is_ok();
        ((outcome, moved), ran)
    });

    // AFTER
    step_align_view(state, view, pane, meta.aligns_view, moved);
    let selection_changed = recording.map(|recording| recording.finish(state, view, pane));
    // The recipe belongs to the focused pane's dot-repeat state (see this
    // fn's own doc).
    if focused.is_some() {
        state.update_recipe(step, selection_changed);
        step_clear_extend(state, meta.clears_extend);
    }
    outcome
}
