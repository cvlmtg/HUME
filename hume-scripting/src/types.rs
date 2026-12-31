use hume_core::{
    BindMode, BufferId, ConfigOrigin, GrammarSource, LanguageFields, LanguageIdentity, Side,
    TriggerListener,
};

use std::rc::Rc;

use hume_rope::spanned::SpannedText;

use crate::command_procs::{CallableProc, CommandProc, TypedProc};
use crate::host::{CommandHolder, MarkedLines, TypedNames};
use crate::run_state::OutsidePermit;

mod lsp;
pub use lsp::{
    CapabilityQuery, DocSpan, LspErrKind, LspRoute, LspServerStatusEntry, LspServerTarget, Params,
    PendingLspNotify, PendingLspRequest, PendingLspServerOp, PendingLspServerReg, RequestMode,
    RequestParams, RouteSpec, TriggerScope, WhenUnavailable,
};

/// How many leading arguments the editor passes a command's procedure: the
/// pane, then count and extend for an editor command, or arg and force for
/// a typed command. A procedure with a rest parameter is passed all three.
/// Minted at definition from the procedure's shape, so a procedure that
/// needs more than three never registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeadingParams(u8);

impl LeadingParams {
    /// The most leading arguments the editor passes.
    pub(crate) const MOST: u8 = 3;

    /// The params of a procedure that needs `least` arguments and, when
    /// `variadic`, takes a rest parameter. `None` when `least` exceeds
    /// [`Self::MOST`].
    pub(crate) fn of(least: u16, variadic: bool) -> Option<Self> {
        let least = u8::try_from(least)
            .ok()
            .filter(|&least| least <= Self::MOST)?;
        Some(Self(if variadic { Self::MOST } else { least }))
    }

    /// How many leading arguments the procedure is passed.
    pub fn count(self) -> usize {
        usize::from(self.0)
    }

    /// The leading arguments the procedure is passed, of `pane`, `first`
    /// and `second` (count and extend, or arg and force): the one list a
    /// key press and a `call!` both build.
    pub fn leading<T>(self, pane: T, first: T, second: T) -> Vec<T> {
        [pane, first, second]
            .into_iter()
            .take(self.count())
            .collect()
    }

    /// The params of a procedure passed `count` leading arguments, for a
    /// test that builds a command body by hand. Panics past three.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test(count: u8) -> Self {
        assert!(count <= Self::MOST, "at most 3 leading params");
        Self(count)
    }
}

/// A script command definition built by `define-command!` during init or
/// plugin load, passed straight to
/// [`crate::host::CommandWrites::register_command`].
#[derive(Debug)]
pub struct ScriptCmdDef {
    pub name: String,
    pub doc: String,
    /// What the editor stores on the registry entry and dispatches from.
    pub body: ScriptCmdBody,
}

/// The part of a `define-command!` definition that only a script command has.
#[derive(Clone, Debug)]
pub struct ScriptCmdBody {
    /// How many of `(pane count extend)` the lambda is passed.
    pub params: LeadingParams,
    /// `true` if dispatch should bracket this command with an alt-screen exit
    /// so subprocess output streams live to the terminal.
    pub inline_output: bool,
    /// `#:repeatable #t`: pressing `.` repeats this command. Exclusive with
    /// `inline_output`, checked at definition.
    pub repeatable: bool,
    /// The lambda and the owner it was defined under, stored on the
    /// registry entry so dispatch runs the proc of the entry it resolved.
    pub proc: CallableProc,
}

/// A script function definition built by `define-function!` during init or
/// plugin load, passed straight to
/// [`crate::host::CommandWrites::register_function`].
#[derive(Debug)]
pub struct ScriptFnDef {
    pub name: String,
    /// The function's description, for help and completion to show. The
    /// editor's registry does not store it, since nothing there shows a
    /// function's doc; `define-function!` requires it so every plugin's
    /// functions carry one.
    pub doc: String,
    /// What the editor stores on the registry entry and `call!` runs.
    pub body: ScriptFnBody,
}

/// The part of a `define-function!` definition the registry stores. It has
/// no leading params: `call!` passes a function its arguments as given.
#[derive(Clone, Debug)]
pub struct ScriptFnBody {
    /// `true` if a `call!` of it brackets the call with an alt-screen exit,
    /// so subprocess output streams live to the terminal.
    pub inline_output: bool,
    /// The lambda and the owner it was defined under.
    pub proc: CallableProc,
}

/// A script typed-command definition built by `define-typed-command!` during
/// init or plugin load, passed straight to
/// [`crate::host::CommandWrites::register_typed_command`].
#[derive(Debug)]
pub struct ScriptTypedCmdDef {
    pub names: TypedNames,
    pub doc: String,
    /// What the editor stores on the registry entry and dispatches from.
    pub body: ScriptTypedCmdBody,
}

impl ScriptTypedCmdDef {
    /// Whether the command may be defined under each of its names, which
    /// `holder` looks up: [`CommandProc::check_define`] for all of them, so a
    /// host checks before it registers any.
    pub fn check_define(
        &self,
        holder: impl Fn(&str) -> Option<CommandHolder>,
    ) -> Result<(), String> {
        let proc = CommandProc::Typed(self.body.proc.clone());
        self.names
            .iter()
            .try_for_each(|name| proc.check_define(name, holder(name)))
    }
}

/// The part of a `define-typed-command!` definition that only a script typed
/// command has. No `repeatable`: `.` does not repeat a `:` command, and
/// `define-typed-command!` declares no `#:repeatable` keyword.
#[derive(Clone, Debug)]
pub struct ScriptTypedCmdBody {
    /// How many of `(pane arg force)` the lambda is passed.
    pub params: LeadingParams,
    /// `true` if dispatch should bracket this command with an alt-screen exit
    /// so subprocess output streams live to the terminal.
    pub inline_output: bool,
    /// `#:usage`: the argument's notation, shown after the name in the
    /// command's help.
    pub usage: Option<Rc<str>>,
    /// `#:complete`: the name of the completion source (one
    /// `register-completion-source!` registered, or a native one such as
    /// `"path"`) that completes the argument on Tab, resolved by name at
    /// completion time.
    pub completer: Option<Rc<str>>,
    /// The lambda and the owner it was defined under.
    pub proc: TypedProc,
}

/// Language registration queued by `(define-language! …)`,
/// `(configure-language! …)` or `(register-grammar! …)`, applied in queue
/// order as an [`Effect::LanguageReg`].
#[derive(Debug)]
pub enum PendingLanguageReg {
    Identity {
        name: String,
        identity: LanguageIdentity,
        origin: ConfigOrigin,
    },
    /// Per-language values; `None` leaves a field as it is.
    Configure {
        name: String,
        fields: LanguageFields,
        origin: ConfigOrigin,
    },
    Grammar(GrammarReg),
}

/// Everything `(register-grammar! …)` supplies, so the init-mode effect and
/// the command-mode host call hand the language registry one payload.
#[derive(Debug, Clone)]
pub struct GrammarReg {
    pub name: String,
    pub source: GrammarSource,
    /// Whose code registered it: it never replaces a grammar a higher
    /// origin registered ([`hume_core::Ranked::rank`]).
    pub origin: ConfigOrigin,
    /// Proof that the code that registered it may reach outside the editor:
    /// loading the grammar opens its library, which runs the library's code.
    pub permit: OutsidePermit,
}

/// One `(set-virtual-lines! …)` entry but its line, decoded from its Scheme
/// hashmap shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualLineSpec {
    /// The text, and the scope name styling each `'segments` part of it.
    pub content: SpannedText<String>,
    /// `'side 'before` renders above its line, the default `'after` below.
    pub side: Side,
    /// Whole-line base style; chars not covered by a segment fall back to
    /// this (or `ui.virtual` if also absent).
    pub scope: Option<String>,
}

/// One `(set-conceals! …)` entry, decoded from its Scheme hashmap shape. The
/// decoder never produces an empty hidden range; the host refuses one built
/// by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConcealSpec {
    pub span: ConcealSpecSpan,
    /// `'reveal`: the lines revealed as one unit with this entry's own.
    pub reveal: Option<MarkedLines>,
}

hume_core::named_enum! {
    /// What `set-conceals!` does with an entry that overlaps an earlier one:
    /// `Refuse` raises naming it, `DropLater` leaves it out, so the earlier
    /// entry in the list wins. `#:overlaps` names it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ConcealOverlaps {
        Refuse => "error",
        DropLater => "drop",
    }
}

/// What a [`ConcealSpec`] does, in char offsets of the buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConcealSpecSpan {
    /// `'start-char`..`'end-char`, non-empty, hidden and drawn as `text` when
    /// given.
    Hidden {
        start: usize,
        end: usize,
        text: Option<ConcealSpecText>,
    },
    /// An empty `'start-char`..`'end-char` with `'text`: drawn before the
    /// char at `at`.
    Inserted { at: usize, text: ConcealSpecText },
}

/// A conceal's drawn text and the scope naming its style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConcealSpecText {
    /// Non-empty, free of line breaks and control characters.
    pub text: String,
    pub scope: Option<String>,
}

/// What a text formatter returns for its text: the entries
/// `set-conceals!`, `set-line-backgrounds!` and `set-extra-highlights!` take,
/// in char offsets and content lines of that text rather than of a buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFormatSpec {
    pub conceals: Vec<ConcealSpec>,
    /// What an overlapping conceal does, as `set-conceals!`'s `#:overlaps`.
    pub overlaps: ConcealOverlaps,
    /// Each entry's lines and scope name.
    pub line_backgrounds: Vec<(MarkedLines, String)>,
    pub highlights: ScopedSpans,
}

/// Char-offset spans that name their scope by its place in `scopes`, so a
/// scope many spans share is decoded once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopedSpans {
    /// Each distinct scope name, in the order a span first named it.
    pub scopes: Vec<String>,
    /// Each span's `(start-char, end-char, index into scopes)`.
    pub spans: Vec<(usize, usize, usize)>,
}

/// A side effect a builtin queues during an eval because it needs
/// `&mut Editor` state the eval-time `EditorHost` doesn't hold.
///
/// Every eval entry point ([`super::SchemeHost::call_script_cmd`],
/// [`super::SchemeHost::fire_hook`], [`super::SchemeHost::run_script_calls`],
/// [`super::SchemeHost::eval_init`], [`super::SchemeHost::activate_plugin_inline`])
/// returns the effects it queued in the order builtins pushed them, and the
/// editor applies them in that order.
#[derive(Debug)]
pub enum Effect {
    LanguageReg(PendingLanguageReg),
    LspServerOp(PendingLspServerOp),
    /// `(set-buffer-option! buffer "language" name)`: `None` clears the
    /// language. The editor resolves the name when the effect applies, and
    /// drops it when a higher behalf asserted the buffer's language.
    SetBufferLanguage {
        buffer: BufferId,
        language: Option<String>,
        behalf: hume_core::Behalf,
    },
    /// A language name for which `(register-grammar! …)` just attached a
    /// grammar in command mode; the executor sweeps open buffers of that
    /// language (and buffers with injection sites) via
    /// `sweep_buffers_for_grammars`.
    GrammarSweep(String),
    LspRequest(PendingLspRequest),
    LspNotify(PendingLspNotify),
    /// `(lsp-cancel! buffer key)`: queued with the requests, so it cancels a
    /// request the same evaluation queued before it.
    LspCancel {
        bid: BufferId,
        key: crate::host::SupersedeKey,
    },
    /// `(bind-key! …)`: applied to the global keymap,
    /// or with `#:keymap` to that named keymap.
    ///
    /// Queued so a failed plugin activation's binds are never applied:
    /// `RunState::settle` drops them with the rest of the failed
    /// body's effects, and a binding they would have shadowed stays
    /// untouched. Mode and key-sequence validation still fails synchronously
    /// inside the builtin.
    BindKey {
        mode: BindMode,
        keys: Vec<crate::keys::CanonicalKey>,
        cmd: String,
        keymap: crate::host::KeymapTarget,
        /// Whose code bound it: a higher origin's binding of the sequence
        /// stays in force.
        origin: ConfigOrigin,
    },
    /// `(unbind-key! …)`: unbinds a sequence in the keymap `keymap` names,
    /// for `origin` and every lower origin. Queued so a same-eval
    /// bind-then-unbind on one key applies in emission order.
    UnbindKey {
        mode: BindMode,
        keys: Vec<crate::keys::CanonicalKey>,
        keymap: crate::host::KeymapTarget,
        origin: ConfigOrigin,
    },
    /// `(attach-keymap! buffer name)`: the named keymap applies in `buffer`.
    /// Queued so a same-eval bind-then-attach applies in order.
    AttachKeymap {
        buffer: BufferId,
        name: String,
    },
    /// `(detach-keymap! buffer name)`.
    DetachKeymap {
        buffer: BufferId,
        name: String,
    },
    /// `(register-completion-source! …)`, queued so a failed plugin
    /// activation's registration is never applied, as [`Effect::BindKey`]
    /// is. Argument validation (a callable `proc`, a `#:target` that exists)
    /// still fails synchronously inside the builtin.
    RegisterCompletionSource(crate::host::PendingCompletionSource),
    /// `(set-hook-triggers! language source chars)`,
    /// `(set-completion-triggers! language source chars)` or their
    /// `set-attachment-…` forms: `listener`'s trigger characters in `scope`,
    /// replacing that pair's previous set; an empty `chars` removes it. A
    /// `Completion` listener must name a registered `Buffer` source, checked
    /// when this applies so that a `register-completion-source!` earlier in
    /// the same eval counts.
    SetTriggers {
        listener: TriggerListener,
        scope: TriggerScope,
        chars: Vec<char>,
    },
}

/// One entry in the host's effect log.
#[derive(Debug)]
pub(crate) struct QueuedEffect {
    pub(crate) effect: Effect,
    /// Set by `RunState::settle` when the plugin activation
    /// that queued this effect succeeds. A committed effect survives an
    /// enclosing eval's failure.
    pub(crate) committed: bool,
}

/// What an entry point whose runs queued `effects` hands back: all of them
/// when it succeeded, only the ones a nested successful plugin activation
/// committed (`QueuedEffect::committed`) when it failed, since that
/// activation already committed irreversible state. The rest of what a
/// failed entry point queued is discarded.
pub(crate) fn take_effects(effects: Vec<QueuedEffect>, failed: bool) -> Vec<Effect> {
    effects
        .into_iter()
        .filter(|queued| !failed || queued.committed)
        .map(|queued| queued.effect)
        .collect()
}

/// A failed eval, carrying effects committed by nested successful plugin
/// activations. Callers must apply `effects`, in order, before reporting
/// `message`: a committed activation's effects are delivered whatever
/// happens to the enclosing eval.
#[derive(Debug)]
pub struct EvalError {
    pub message: String,
    pub effects: Vec<Effect>,
}

impl From<String> for EvalError {
    fn from(message: String) -> Self {
        Self {
            message,
            effects: Vec::new(),
        }
    }
}

impl EvalError {
    /// `self` with `prefix` ahead of its message, naming what failed.
    pub(crate) fn prefixed(mut self, prefix: &str) -> Self {
        self.message.insert_str(0, prefix);
        self
    }
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[cfg(test)]
mod tests;
