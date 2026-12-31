use hume_scripting::Standing;
use hume_scripting::host::UntrustedFolder;

use super::*;

fn untrusted() -> UntrustedFolder {
    UntrustedFolder::new(AbsolutePath::rooted("/untrusted"))
}

fn script(restricted_by: Option<UntrustedFolder>) -> Asker {
    Asker::script(Standing::for_test(restricted_by))
}

#[test]
fn the_user_and_a_script_nothing_restricts_may_change_a_file() {
    assert!(Asker::user().file_permit().is_ok());
    assert!(script(None).file_permit().is_ok());
}

#[test]
fn a_restricted_script_may_not_change_a_file_and_is_told_the_folder() {
    let refused = script(Some(untrusted())).file_permit().unwrap_err();
    assert_eq!(refused, Restricted::By(untrusted()));
}

#[test]
fn only_a_script_carries_a_restriction_to_the_scripts_its_command_runs() {
    let handed_on = |asker: Asker| asker.script_standing().map(Standing::outside);
    assert_eq!(handed_on(Asker::user()), None);
    assert_eq!(handed_on(script(None)), Some(Ok(())));
    assert_eq!(
        handed_on(script(Some(untrusted()))),
        Some(Err(Restricted::By(untrusted())))
    );
}
