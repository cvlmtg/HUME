//! Why code is refused what reaches outside the editor, how a refusal is
//! worded and logged, and how the code running stands, as the code that
//! cannot see the run reads it.
//!
//! The run's [`SessionHost`](crate::session_host::SessionHost) decides how
//! the code running stands and tells an [`Outside`] each time that can
//! change. Every refusal is made here from what it was told: a native's,
//! and that of the interpreter's own file procedures and `load`, which get
//! no run to ask.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use hume_core::Severity;
use hume_platform::path::AbsolutePath;

use crate::attribution::Owner;
use crate::host::UntrustedFolder;
use crate::run_state::Standing;

/// Why code may not reach outside the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restricted {
    /// An untrusted folder restricts the code.
    By(UntrustedFolder),
    /// The code asked for a program, and the working directory is outside
    /// every trusted folder.
    In(AbsolutePath),
}

impl Restricted {
    /// The refusal of `what`.
    pub fn refusal(&self, what: &str) -> String {
        format!("{what}: {self}")
    }
}

impl std::fmt::Display for Restricted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::By(folder) => write!(
                f,
                "refused while a file in {} is in view: that folder is not trusted (:trust)",
                hume_platform::path::display_form(folder.folder())
            ),
            Self::In(cwd) => write!(
                f,
                "refused: no program runs in {}, which is not in a trusted folder (:trust)",
                hume_platform::path::display_form(cwd)
            ),
        }
    }
}

/// A refusal, and the line to log for it when it is the first of its kind.
pub(crate) struct Refused {
    refusal: String,
    log: Option<String>,
}

impl Refused {
    /// The refusal's text, with its line handed to `log` when it has one.
    pub(crate) fn logged(self, log: impl FnOnce(Severity, String)) -> String {
        if let Some(line) = self.log {
            log(Severity::Warning, line);
        }
        self.refusal
    }
}

#[derive(Default)]
struct State {
    /// How the code running now stands and whose it is, as the session last
    /// told. `None` before the first run, when no code has run to refuse.
    told: Option<(Standing, Rc<Owner>)>,
    /// The folders outside HUME's directories that hold its own code, as
    /// the editor named them when the run under way started.
    own: Vec<AbsolutePath>,
    /// The lines already logged.
    logged: HashSet<String>,
}

/// One state, shared by the script host and what it gave the interpreter.
#[derive(Clone, Default)]
pub(crate) struct Outside(Rc<RefCell<State>>);

impl Outside {
    /// Starts a run for which `own` are the folders outside HUME's
    /// directories that hold its own code.
    pub(crate) fn start_run(&self, own: Vec<AbsolutePath>) {
        self.0.borrow_mut().own = own;
    }

    /// Whether `folder`, a canonical path, is one of the folders
    /// [`Self::start_run`] was given.
    pub(crate) fn owns(&self, folder: &AbsolutePath) -> bool {
        self.0.borrow().own.contains(folder)
    }

    /// Records how the code running now stands and whose it is. Only the
    /// run's session calls it, each time either can change.
    pub(crate) fn code_stands(&self, standing: Standing, who: Rc<Owner>) {
        self.0.borrow_mut().told = Some((standing, who));
    }

    /// `refusal` as `who`'s, with its log line unless one like it was
    /// logged: the log is HUME's, so code that catches the error cannot hide
    /// the refusal, and a handler that repeats it is named once.
    pub(crate) fn refused(&self, who: &Owner, refusal: String) -> Refused {
        let line = format!("{who}: {refusal}");
        let first = self.0.borrow_mut().logged.insert(line.clone());
        Refused {
            refusal,
            log: first.then_some(line),
        }
    }

    /// The refusal of `what` to the code running now, `None` when it may
    /// reach outside the editor.
    pub(crate) fn refuse(&self, what: &str) -> Option<Refused> {
        self.refuse_as(what, Standing::outside)
    }

    /// The refusal of `what`, a program started in `cwd`, to the code
    /// running now: `None` when it may start one there, which takes a `cwd`
    /// `trusted` holds for.
    pub(crate) fn refuse_program(
        &self,
        what: &str,
        cwd: &AbsolutePath,
        trusted: impl FnOnce(&AbsolutePath) -> bool,
    ) -> Option<Refused> {
        self.refuse_as(what, |standing| standing.program_in(cwd, trusted))
    }

    /// Whether the code running now may not reach outside the editor. It
    /// reads what the session told, and nothing from disk.
    pub(crate) fn restricted(&self) -> bool {
        self.told(|standing, _| standing.outside().is_err())
    }

    /// The refusal of `what` when `rule` refuses the code running now.
    fn refuse_as(
        &self,
        what: &str,
        rule: impl FnOnce(&Standing) -> Result<(), Restricted>,
    ) -> Option<Refused> {
        let (why, who) =
            self.told(|standing, who| Some((rule(standing).err()?, Rc::clone(who))))?;
        Some(self.refused(&who, why.refusal(what)))
    }

    /// `read`, given how the code running now stands and whose it is.
    fn told<R>(&self, read: impl FnOnce(&Standing, &Rc<Owner>) -> R) -> R {
        let state = self.0.borrow();
        let (standing, who) = state
            .told
            .as_ref()
            .expect("a session tells how its code stands before any of it runs");
        read(standing, who)
    }

    /// Lets each refusal be logged again.
    pub(crate) fn forget_logged(&self) {
        self.0.borrow_mut().logged.clear();
    }
}
