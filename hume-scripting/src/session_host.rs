//! [`SessionHost`]: the editor as a script session's builtins see it.
//!
//! Every host method is a read or a write, and init-safe or live: a live one
//! touches buffers, panes or other state a config's top level has none of.
//! A builtin reaches the editor only through the gate of its method's kind
//! ([`gates`]), which refuses where the session may not make such a call
//! and hands out the methods of that kind alone.
//!
//! A session may be read-only from its start (a drawer's row renderer, run
//! between `settle` and the frame it renders into) or from a frame up (an
//! `on-paste` handler and whatever it calls): its code may then read the
//! editor but not change it.

use std::cell::Cell;
use std::rc::Rc;

use crate::attribution::{AttributionStack, EntryId, Left, Opened, Owner, PluginId};
use crate::host::{EditorHost, UntrustedFolder};
use crate::outside::Outside;
use crate::run_state::{EffectMark, EvalMode, EvalSession, Standing};

pub(crate) use gates::{Background, Brackets, Live, LiveWrites, Reads, Writes};

/// Why a session cannot change the editor from its start to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadOnlySession {
    /// It renders rows or a text's format.
    Rendering,
    /// It reads a bundled language's configuration.
    LanguageConfig,
}

/// Why the editor cannot be changed, and until when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadOnly {
    /// The whole session.
    Session(ReadOnlySession),
    /// An `on-paste` handler's frame: until the `call!` frame that opened
    /// it is left.
    PasteHandler,
}

impl ReadOnly {
    fn during(self) -> &'static str {
        match self {
            Self::Session(ReadOnlySession::Rendering) => "while rendering",
            Self::Session(ReadOnlySession::LanguageConfig) => {
                "while a language's configuration loads"
            }
            Self::PasteHandler => "while an on-paste handler runs",
        }
    }
}

/// A session's read-only span, and the first write refused in it.
struct Scope {
    read_only: ReadOnly,
    refused: Cell<Option<Refused>>,
}

impl Scope {
    fn new(read_only: ReadOnly) -> Self {
        Self {
            read_only,
            refused: Cell::new(None),
        }
    }
}

/// What a refusal says cannot happen. It names no write: a builtin that
/// raises it puts its own name in front.
#[derive(Clone, Copy)]
enum Refused {
    EditorChange,
    /// Reached through an internal builtin, whose name tells a plugin
    /// author nothing.
    PluginLoad,
}

impl Refused {
    fn message(self, read_only: ReadOnly) -> String {
        let subject = match self {
            Self::EditorChange => "the editor cannot be changed",
            Self::PluginLoad => "a plugin cannot load",
        };
        format!("{subject} {}", read_only.during())
    }
}

/// The text of a live call refused where the session has no editor state.
const NOT_LIVE: &str = "not available during init evaluation";

/// The host a session's builtins reach through `RunState::host`, by the
/// gate of the method they call. The wrapped host is private to it, so no
/// builtin reaches a method around its gate.
///
/// It also holds the run's attribution frames, which only its own methods
/// change, so a frame that opened a read-only scope cannot be left without
/// ending it, and the session the mode is derived from.
pub(crate) struct SessionHost<'h> {
    host: &'h mut dyn EditorHost,
    scope: Option<Scope>,
    /// The frames of attributed code running: plugin bodies, manifests and
    /// `call!`ed commands. Changed only through [`Self::frames`]. See
    /// [`Self::owner`].
    attribution: AttributionStack,
    /// Whose code the session was started for.
    base: Rc<Owner>,
    /// Which entry point started the session.
    session: EvalSession,
    /// The untrusted folder that restricts the session, fixed when it
    /// starts, so moving focus during the run changes nothing.
    restricted_by: Option<UntrustedFolder>,
    /// Where every refusal to reach outside the editor is made, told how
    /// the code running stands and whose it is whenever a frame opens or
    /// closes.
    outside: Outside,
}

impl<'h> SessionHost<'h> {
    /// A session of code credited to `base` that `restricted_by` restricts.
    pub(crate) fn new(
        host: &'h mut dyn EditorHost,
        session: EvalSession,
        base: Rc<Owner>,
        restricted_by: Option<UntrustedFolder>,
        outside: Outside,
    ) -> Self {
        let made = Self {
            host,
            scope: None,
            attribution: AttributionStack::default(),
            base,
            session,
            restricted_by,
            outside,
        };
        made.tell_outside();
        made
    }

    /// The session, read-only from its start to its end, for `why`.
    pub(crate) fn read_only(mut self, why: ReadOnlySession) -> Self {
        self.scope = Some(Scope::new(ReadOnly::Session(why)));
        self
    }

    /// The untrusted folder that keeps the code running from reaching
    /// outside the editor (starting a program, changing a file, loading
    /// outside code), which restricts the work that code schedules too.
    /// `None` where the code may: only the code of a command, a hook or a
    /// callback in a restricted session is kept from it. `init.scm` and a
    /// plugin's body are setup code, which runs the same whatever file is
    /// in view, and so does every command a body calls while it loads: an
    /// activation must not succeed or fail by the file the user happens to
    /// have open.
    pub(crate) fn refusing_folder(&self) -> Option<&UntrustedFolder> {
        match self.mode() {
            EvalMode::Command => self.restricted_by.as_ref(),
            _ => None,
        }
    }

    /// How the code running stands now, as [`Self::refusing_folder`]
    /// answers.
    pub(crate) fn standing(&self) -> Standing {
        Standing::of(self.refusing_folder().cloned())
    }

    /// Whose code is running: the innermost plugin body or `call!`ed
    /// command this session entered, else the code the session was started
    /// for.
    pub(crate) fn owner(&self) -> &Rc<Owner> {
        self.attribution.top_owner().unwrap_or(&self.base)
    }

    /// Where every refusal to reach outside the editor is made.
    pub(crate) fn outside(&self) -> &Outside {
        &self.outside
    }

    /// Tells [`Outside`] how the code running stands and whose it is.
    fn tell_outside(&self) {
        self.outside
            .code_stands(self.standing(), Rc::clone(self.owner()));
    }

    /// Changes the attribution frames with `change`, then tells
    /// [`Outside`]: a frame can change both the mode and the owner.
    fn frames<R>(&mut self, change: impl FnOnce(&mut AttributionStack) -> R) -> R {
        let changed = change(&mut self.attribution);
        self.tell_outside();
        changed
    }

    pub(crate) fn session(&self) -> EvalSession {
        self.session
    }

    /// The effective legality context the gates read. See [`EvalMode`].
    pub(crate) fn mode(&self) -> EvalMode {
        match (self.session, self.attribution.in_body()) {
            (EvalSession::Init, false) => EvalMode::Init,
            (EvalSession::Init, true) => EvalMode::PluginLoad,
            (EvalSession::Runtime | EvalSession::LanguageScript(_), true) => {
                EvalMode::PluginActivation
            }
            (EvalSession::Runtime | EvalSession::LanguageScript(_), false) => EvalMode::Command,
        }
    }

    pub(crate) fn attribution(&self) -> &AttributionStack {
        &self.attribution
    }

    /// Enters a `call!` frame run as `owner`, returning the depth
    /// [`Self::leave_frames_above`] restores.
    pub(crate) fn enter_call(&mut self, owner: Rc<Owner>) -> usize {
        self.frames(|frames| frames.enter_call(owner, false))
    }

    /// [`Self::enter_call`] for an `on-paste` handler: the session is
    /// read-only until the frame is left. An enclosing scope already open
    /// stays, and outlives the frame.
    pub(crate) fn enter_paste_handler_call(&mut self, owner: Rc<Owner>) -> usize {
        let opens = self.scope.is_none();
        if opens {
            self.scope = Some(Scope::new(ReadOnly::PasteHandler));
        }
        self.frames(|frames| frames.enter_call(owner, opens))
    }

    pub(crate) fn push_body(&mut self, id: EntryId, mark: EffectMark) {
        self.frames(|frames| frames.push_body(id, mark));
    }

    /// Leaves the innermost frame when it is a plugin body; see
    /// [`AttributionStack::pop_body`]. A body never opens a read-only
    /// scope, so none ends here.
    pub(crate) fn pop_body(&mut self) -> Option<(EntryId, EffectMark)> {
        self.frames(AttributionStack::pop_body)
    }

    pub(crate) fn push_manifest(&mut self, plugin: PluginId, mark: EffectMark) {
        self.frames(|frames| frames.push_manifest(plugin, mark));
    }

    /// Leaves the innermost frame when it is a manifest; see
    /// [`AttributionStack::pop_manifest`].
    pub(crate) fn pop_manifest(&mut self) -> Option<(PluginId, EffectMark)> {
        self.frames(AttributionStack::pop_manifest)
    }

    /// Leaves every frame above `depth`, ending the read-only scope one of
    /// them opened, and returns the activations they held open, innermost
    /// first.
    pub(crate) fn leave_frames_above(&mut self, depth: usize) -> Vec<Opened> {
        let Left {
            opened,
            read_only_ended,
        } = self.frames(|frames| frames.drain_above(depth));
        if read_only_ended {
            self.scope = None;
        }
        opened
    }

    /// Why the session cannot change the editor now, if it cannot.
    fn read_only_reason(&self) -> Option<ReadOnly> {
        self.scope.as_ref().map(|scope| scope.read_only)
    }

    /// Records `what` as the scope's refusal unless an earlier one is, and
    /// returns its text.
    fn refuse_as(&self, scope: &Scope, what: Refused) -> String {
        if scope.refused.get().is_none() {
            scope.refused.set(Some(what));
        }
        what.message(scope.read_only)
    }

    /// `Err` where the session has no live editor state: `Init` and
    /// `PluginLoad`, where there is no meaningful focused buffer or live
    /// viewport yet. Never recorded as a refusal.
    pub(crate) fn check_live(&self) -> Result<(), String> {
        match self.mode() {
            EvalMode::Init | EvalMode::PluginLoad => Err(NOT_LIVE.to_owned()),
            EvalMode::PluginActivation | EvalMode::Command => Ok(()),
        }
    }

    /// `Err`, recorded as the scope's refusal, while the session cannot
    /// change the editor. The gate of every write, and the check of one
    /// that does not go through the host.
    pub(crate) fn check_write(&self) -> Result<(), String> {
        match &self.scope {
            Some(scope) => Err(self.refuse_as(scope, Refused::EditorChange)),
            None => Ok(()),
        }
    }

    /// Asked before a plugin starts activating. Activation registers
    /// commands, hooks and keys in the editor, so it is refused, before the
    /// plugin's state changes, while the session cannot change the editor.
    /// Code that may not change the editor is expected to run after every
    /// plugin it depends on has activated.
    pub(crate) fn permit_plugin_activation(&self) -> Result<(), String> {
        match &self.scope {
            Some(scope) => Err(self.refuse_as(scope, Refused::PluginLoad)),
            None => Ok(()),
        }
    }

    /// The first write refused in the open scope, as an error message, so
    /// code that caught the error still fails.
    pub(crate) fn take_refusal(&self) -> Option<String> {
        let scope = self.scope.as_ref()?;
        scope
            .refused
            .take()
            .map(|what| what.message(scope.read_only))
    }

    /// The init-safe reads, which every session may make.
    pub(crate) fn read(&mut self) -> Reads<'_> {
        let read_only = self.read_only_reason();
        Reads::new(&mut *self.host, read_only)
    }

    /// The init-safe writes, or the refusal of a session that cannot change
    /// the editor.
    pub(crate) fn write(&mut self) -> Result<Writes<'_>, String> {
        self.check_write()?;
        Ok(Writes::new(&mut *self.host))
    }

    /// The live reads, or the refusal of a session with no live state.
    pub(crate) fn live(&mut self) -> Result<Live<'_>, String> {
        self.check_live()?;
        let read_only = self.read_only_reason();
        Ok(Live::new(&mut *self.host, read_only))
    }

    /// The live writes: refused as [`Self::live`] is, then as
    /// [`Self::write`] is.
    pub(crate) fn live_write(&mut self) -> Result<LiveWrites<'_>, String> {
        self.check_live()?;
        self.check_write()?;
        Ok(LiveWrites::new(&mut *self.host))
    }

    /// The editor's background work: timers and processes, which call back
    /// into the editor later. Refused as [`Self::live`] is, then, while the
    /// session cannot change the editor, as not available, recorded as a
    /// refused change.
    pub(crate) fn background(&mut self) -> Result<Background<'_>, String> {
        self.check_live()?;
        if let Some(scope) = &self.scope {
            self.refuse_as(scope, Refused::EditorChange);
            return Err(gates::absent(Some(scope.read_only)));
        }
        Ok(Background::new(&mut *self.host))
    }

    /// The session's own machinery around the code it runs: the dispatch
    /// group and the inline-output bracket. `None`, recording nothing, while
    /// the session cannot change the editor, since then it runs no command
    /// and writes nothing to the terminal.
    pub(crate) fn brackets(&mut self) -> Option<Brackets<'_>> {
        match self.scope {
            Some(_) => None,
            None => Some(Brackets::new(&mut *self.host)),
        }
    }
}

mod gates;
#[cfg(test)]
mod tests;
