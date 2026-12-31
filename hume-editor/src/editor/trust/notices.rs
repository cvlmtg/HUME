//! What the user is told about trust unasked: the folder a buffer waits
//! for, and an answer that cannot be read.

use std::cell::RefCell;

use hume_core::{BufferId, Severity};
use hume_platform::path::{AbsolutePath, Reach, display_form};
use rustc_hash::FxHashSet;

use crate::editor::{Editor, EditorState};

/// What the user has yet to be told, and what they were told already.
#[derive(Default)]
pub(super) struct Notices {
    /// The buffers whose servers or git asked for an answer the user has
    /// yet to be told is missing. The folder each waits about is read from
    /// its file once it is focused ([`EditorState::waits_for`]).
    asking: FxHashSet<BufferId>,
    /// The folders the user was told have no answer.
    named: FxHashSet<AbsolutePath>,
    /// Every error found reading an answer or resolving a folder, each
    /// reported once.
    unreadable: RefCell<FxHashSet<String>>,
    /// Those of them the user has not been told about.
    unreported: RefCell<Vec<String>>,
}

impl Notices {
    /// Makes `bid` ask for an answer.
    pub(super) fn ask(&mut self, bid: BufferId) {
        self.asking.insert(bid);
    }

    pub(super) fn forget_buffer(&mut self, bid: BufferId) {
        self.asking.remove(&bid);
    }

    /// Notes that the user knows `folder` has no answer. `false` when they
    /// already did.
    pub(super) fn name(&mut self, folder: AbsolutePath) -> bool {
        self.named.insert(folder)
    }

    /// Notes `error`, of an answer that cannot be read or a folder that
    /// does not resolve, for the user to be told once.
    pub(super) fn found_unreadable(&self, error: String) {
        if self.unreadable.borrow_mut().insert(error.clone()) {
            self.unreported.borrow_mut().push(error);
        }
    }

    /// Whether `bid` asked for an answer the user has yet to be told is
    /// missing.
    #[cfg(test)]
    pub(super) fn asks(&self, bid: BufferId) -> bool {
        self.asking.contains(&bid)
    }
}

impl EditorState {
    /// Makes `bid` ask for an answer about the git repository its file is
    /// in, when there is one and it is not trusted.
    pub(in crate::editor) fn ask_trust(&mut self, bid: BufferId) {
        let Some(folder) = self.buffers.get(bid).folder() else {
            return;
        };
        if !self.runs_code_from(&folder) && Reach::above(folder).repository().is_some() {
            self.trust.notices.ask(bid);
        }
    }

    /// The folder `bid` waits for an answer about, as
    /// [`Self::untrusted_for`] finds it for the root its servers start at.
    /// `None` when code may run from both, or `bid` has no file.
    pub(super) fn waits_for(&self, bid: BufferId) -> Option<AbsolutePath> {
        self.untrusted_for(bid, self.lsp_root_of(bid).as_ref())
            .map(|untrusted| untrusted.folder().clone())
    }
}

impl Editor {
    /// Reports each error found reading the answers, then names the folder the
    /// focused buffer waits for, once a session, in a warning that gives the
    /// command that answers, or says that none does for a folder that takes
    /// no answer. No key answers: one typed for the buffer could then trust
    /// a folder.
    pub(in crate::editor) fn name_untrusted_folder(&mut self) {
        for error in self.state.trust.notices.unreported.take() {
            self.report(Severity::Warning, format!("folder trust: {error}"));
        }
        let bid = self.focused_buffer_id();
        if !self.state.trust.notices.asking.remove(&bid) {
            return;
        }
        let Some(folder) = self.state.waits_for(bid) else {
            return;
        };
        if !self.state.trust.notices.name(folder.clone()) {
            return;
        }
        let shown = display_form(&folder);
        self.report_behind_message(if self.state.takes_no_answer(&folder) {
            format!(
                "no language server or git runs for a file right in {shown}: trusting {shown} would trust the folders below it, your downloads included. Move the file to a folder of its own"
            )
        } else {
            format!("run :trust to let language servers and git run code from {shown}")
        });
    }
}
