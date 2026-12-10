//! The effects a run queued, read as the editor will apply them, for a query
//! that answers before they apply.

use std::collections::HashMap;

use hume_core::{
    BufferId, Claim, ConfigOrigin, LanguageLists, ListEntry, ServerName, ServerRegistrationTie,
};

use crate::host::StoredLanguage;
use crate::types::{Effect, PendingLspServerOp, QueuedEffect};

/// The effects queued so far in a run's entry point, in the order they were
/// queued. Each query folds the effects of its kind onto the value the
/// editor holds now, which the caller passes in, with the rule the editor
/// applies them by.
pub(crate) struct Pending<'q> {
    queued: &'q [QueuedEffect],
}

/// What a queued operation does to the registration of the server it names.
#[derive(Clone, Copy)]
enum Registration {
    Claim(ConfigOrigin),
    Clear(ConfigOrigin),
}

impl Registration {
    /// The registration change `op` makes, with the server it names.
    fn of(op: &PendingLspServerOp) -> Option<(&ServerName, Self)> {
        match op {
            PendingLspServerOp::Register(registration) => {
                Some((&registration.name, Self::Claim(registration.origin)))
            }
            PendingLspServerOp::Unregister { name, origin } => Some((name, Self::Clear(*origin))),
            PendingLspServerOp::SetLanguageServers { .. }
            | PendingLspServerOp::Stop { .. }
            | PendingLspServerOp::Restart { .. }
            | PendingLspServerOp::ShowStatus { .. } => None,
        }
    }

    /// Applies the change to `held`, as the editor's registry applies it: a
    /// write a higher origin holds against changes nothing.
    fn apply(self, held: &mut Claim<ServerRegistrationTie>) {
        match self {
            Self::Claim(origin) => {
                let _ = held.claim(origin);
            }
            Self::Clear(origin) => {
                let _ = held.clear(origin);
            }
        }
    }
}

impl<'q> Pending<'q> {
    pub(crate) fn new(queued: &'q [QueuedEffect]) -> Self {
        Self { queued }
    }

    fn effects(&self) -> impl Iterator<Item = &'q Effect> {
        self.queued.iter().map(|queued| &queued.effect)
    }

    /// The language of `buffer`, whose stored language is `stored`, once the
    /// queued language writes to it apply; `None` for none.
    pub(crate) fn buffer_language(
        &self,
        buffer: BufferId,
        mut stored: StoredLanguage,
    ) -> Option<String> {
        for effect in self.effects() {
            if let Effect::SetBufferLanguage {
                buffer: written_to,
                language,
                origin,
            } = effect
                && *written_to == buffer
                && stored.by.claim(*origin).is_applied()
            {
                stored.name.clone_from(language);
            }
        }
        stored.name
    }

    /// Whether the server `name`, whose registration the editor holds as
    /// `held`, is registered once the queued registrations apply.
    pub(crate) fn server_registered(
        &self,
        name: &ServerName,
        mut held: Claim<ServerRegistrationTie>,
    ) -> bool {
        for effect in self.effects() {
            if let Effect::LspServerOp(op) = effect
                && let Some((named, change)) = Registration::of(op)
                && named == name
            {
                change.apply(&mut held);
            }
        }
        held.by().is_some()
    }

    /// The servers of `language`, whose lists the editor holds as `lists`,
    /// once the queued list writes and registrations apply: the entries of
    /// the deciding list that name a registered server, in order. `held`
    /// gives the registration the editor holds for a server.
    pub(crate) fn language_servers(
        &self,
        language: &str,
        mut lists: LanguageLists,
        held: impl Fn(&ServerName) -> Claim<ServerRegistrationTie>,
    ) -> Vec<ListEntry> {
        let mut claims: HashMap<&ServerName, Claim<ServerRegistrationTie>> = HashMap::new();
        for effect in self.effects() {
            let Effect::LspServerOp(op) = effect else {
                continue;
            };
            if let PendingLspServerOp::SetLanguageServers {
                language: written,
                tier,
                origin,
                entries,
            } = op
                && written == language
            {
                lists.set(*tier, *origin, entries.clone());
            }
            if let Some((name, change)) = Registration::of(op) {
                change.apply(claims.entry(name).or_insert_with(|| held(name)));
            }
        }
        lists
            .plan(|name| {
                claims
                    .get(name)
                    .map_or_else(|| held(name).by().is_some(), |claim| claim.by().is_some())
            })
            .into_iter()
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests;
