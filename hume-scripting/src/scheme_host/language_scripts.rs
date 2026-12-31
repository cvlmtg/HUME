//! The scripts a buffer runs when it takes a language: one HUME ships and one
//! of the user's.

use std::path::PathBuf;

use hume_core::BufferId;

use super::{About, SchemeHost, settle};
use crate::Effect;
use crate::attribution::{Owner, Provenance};
use crate::dirs::ScriptDirs;
use crate::host::EditorHost;
use crate::host::RunSubject;
use crate::procedures::fs::lists_entry;
use crate::run_state::EvalSession;
use crate::types::EvalError;

/// One of the two scripts a language can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageScript {
    /// The file of the runtime directory's `languages/`, HUME's own code.
    Shipped,
    /// The file of the `languages/` beside the config file, the user's code.
    User,
}

impl LanguageScript {
    /// The directory that holds the script, `None` with no runtime
    /// directory and with no config file to be beside.
    fn dir(self, dirs: &ScriptDirs) -> Option<PathBuf> {
        let parent = match self {
            Self::Shipped => &dirs.runtime_dir,
            Self::User => &dirs.init_dir,
        };
        parent.as_deref().map(|parent| parent.join("languages"))
    }

    /// The directory as a report names it.
    fn shown_dir(self) -> &'static str {
        match self {
            Self::Shipped => "runtime/languages",
            Self::User => "languages",
        }
    }

    fn owner(self) -> Owner {
        match self {
            Self::Shipped => Owner::Core,
            Self::User => Owner::User,
        }
    }
}

impl SchemeHost {
    /// Runs `script` of `language` for `buffer`, which
    /// `(language-script-buffer)` answers until the run ends, and returns the
    /// effects it queued. The script runs in an environment of its own that
    /// imports the layers, with the budget of a command.
    ///
    /// The script is found only when its directory lists `<language>.scm`
    /// spelled the same. With no such entry or no directory, nothing runs. A
    /// failure's message starts with the file's name.
    pub fn run_language_script(
        &mut self,
        script: LanguageScript,
        language: &str,
        buffer: BufferId,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let Some(dir) = script.dir(&self.dirs) else {
            return Ok(Vec::new());
        };
        let file = format!("{language}.scm");
        let prefix = format!("{}/{file}: ", script.shown_dir());
        match lists_entry(&dir, file.as_ref()) {
            Ok(true) => {}
            Ok(false) => return Ok(Vec::new()),
            Err(e) => {
                let message = format!("reading {}: {e}", dir.display());
                return Err(EvalError::from(message).prefixed(&prefix));
            }
        }
        let path = self.text_root(dir.join(file).to_string_lossy().into_owned());
        let budget_ms = host.settings().script_command_budget_ms();
        let mut effects = Vec::new();
        let outcome = self.run(
            budget_ms,
            EvalSession::LanguageScript(buffer),
            None,
            About::view(Some(RunSubject::Buffer(buffer))),
            Provenance::own(script.owner()),
            host,
            &mut effects,
            |interpreter, ctx| {
                let procedure = ctx.procedure(|procedures| &procedures.load_language_script);
                interpreter.call(ctx, &procedure, &[&path])
            },
        );
        settle(effects, outcome).map_err(|e| e.prefixed(&prefix))
    }
}
