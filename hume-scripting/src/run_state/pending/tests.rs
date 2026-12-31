use hume_core::{Behalf, FeatureFilter, ListTier, LspServerConfig, fresh_ids};

use super::*;
use crate::types::PendingLspServerReg;

fn queued(effects: Vec<Effect>) -> Vec<QueuedEffect> {
    effects
        .into_iter()
        .map(|effect| QueuedEffect {
            effect,
            committed: false,
        })
        .collect()
}

fn name(text: &str) -> ServerName {
    ServerName::parse(text).expect("a valid server name")
}

fn register(server: &str, origin: ConfigOrigin) -> Effect {
    Effect::LspServerOp(PendingLspServerOp::Register(PendingLspServerReg {
        name: name(server),
        config: LspServerConfig {
            command: "x".to_owned(),
            args: Vec::new(),
            init_options: None,
            settings: None,
            env: Vec::new(),
        },
        origin,
        permit: crate::OutsidePermit::for_test(),
    }))
}

fn unregister(server: &str, origin: ConfigOrigin) -> Effect {
    Effect::LspServerOp(PendingLspServerOp::Unregister {
        name: name(server),
        origin,
    })
}

fn list(language: &str, tier: ListTier, servers: &[&str]) -> Effect {
    Effect::LspServerOp(PendingLspServerOp::SetLanguageServers {
        language: language.to_owned(),
        tier,
        origin: ConfigOrigin::User,
        entries: Some(
            servers
                .iter()
                .map(|server| ListEntry {
                    name: name(server),
                    filter: FeatureFilter::All,
                })
                .collect(),
        ),
        permit: crate::OutsidePermit::for_test(),
    })
}

fn claim_of<R: Copy + Into<Behalf>>(by: Option<R>) -> Claim<R> {
    let mut claim = Claim::default();
    if let Some(by) = by {
        let _ = claim.claim(by);
    }
    claim
}

fn set_language(buffer: BufferId, language: &str, behalf: Behalf) -> Effect {
    Effect::SetBufferLanguage {
        buffer,
        language: Some(language.to_owned()),
        behalf,
    }
}

#[test]
fn a_buffers_language_follows_the_writes_to_it_that_apply() {
    let [buffer, other] = fresh_ids::<BufferId, 2>();
    let queue = queued(vec![
        set_language(buffer, "rust", Behalf::Own(ConfigOrigin::User)),
        set_language(other, "go", Behalf::Own(ConfigOrigin::User)),
        set_language(buffer, "toml", Behalf::Own(ConfigOrigin::Plugin)),
    ]);
    let language = Pending::new(&queue).buffer_language(buffer, StoredLanguage::default());
    assert_eq!(language.as_deref(), Some("rust"));
}

#[test]
fn a_language_set_by_hand_holds_against_the_users_own_queued_write() {
    let [buffer] = fresh_ids::<BufferId, 1>();
    let stored = StoredLanguage {
        name: Some("rust".to_owned()),
        by: claim_of(Some(Behalf::Hand)),
    };
    let queue = queued(vec![set_language(
        buffer,
        "toml",
        Behalf::Own(ConfigOrigin::User),
    )]);
    let language = Pending::new(&queue).buffer_language(buffer, stored);
    assert_eq!(language.as_deref(), Some("rust"));
}

#[test]
fn a_server_is_registered_by_the_operations_that_apply_to_its_claim() {
    let cases: [(Option<ConfigOrigin>, Vec<Effect>, bool); 4] = [
        (None, vec![register("ra", ConfigOrigin::Plugin)], true),
        (
            Some(ConfigOrigin::User),
            vec![unregister("ra", ConfigOrigin::Plugin)],
            true,
        ),
        (
            Some(ConfigOrigin::Plugin),
            vec![unregister("ra", ConfigOrigin::User)],
            false,
        ),
        (None, vec![register("other", ConfigOrigin::User)], false),
    ];
    for (held, effects, registered) in cases {
        let queue = queued(effects);
        assert_eq!(
            Pending::new(&queue).server_registered(&name("ra"), claim_of(held)),
            registered,
            "{held:?}"
        );
    }
}

#[test]
fn a_languages_servers_follow_its_lists_and_every_registration_in_one_pass() {
    let held =
        |server: &ServerName| claim_of((server.as_str() == "lint").then_some(ConfigOrigin::User));
    let queue = queued(vec![
        register("ra", ConfigOrigin::User),
        list("rust", ListTier::Default, &["lint"]),
        list("rust", ListTier::Explicit, &["ra", "lint", "absent"]),
        list("go", ListTier::Explicit, &["gopls"]),
        unregister("lint", ConfigOrigin::User),
    ]);
    let servers = Pending::new(&queue).language_servers("rust", LanguageLists::default(), held);
    let names: Vec<&str> = servers.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["ra"]);
}
