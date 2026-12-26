//! The editor commands a key can run in a buffer, each with the key
//! sequences that run it, as `key-commands` lists them.

use super::*;
use crate::editor::bench::CommandPaletteBench;
use crate::editor::key_hints::HintTarget;
use crate::editor::keymap::RESOLVED;
use hume_core::{BindMode, ConfigOrigin};
use hume_scripting::CanonicalKey;
use hume_scripting::host::KeyCommand;
use pretty_assertions::assert_eq;

/// What `key-commands` lists for the focused buffer in the current mode.
fn listing(ed: &Editor) -> Vec<KeyCommand> {
    ed.state
        .config
        .key_commands(ed.focused_buffer_id(), ed.state.mode())
}

/// The row named `name`, `None` when no row has that name.
fn row_of(ed: &Editor, name: &str) -> Option<KeyCommand> {
    listing(ed).into_iter().find(|row| row.name == name)
}

/// The keys of the row named `name`, `None` when no row has that name.
fn keys_of(ed: &Editor, name: &str) -> Option<Vec<String>> {
    row_of(ed, name).map(|row| row.keys)
}

fn strings(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|&key| key.to_owned()).collect()
}

#[test]
fn a_row_shows_every_key_of_its_command_and_its_doc() {
    let ed = editor_from("-[a]>bc\n");
    let row = |name: &str| row_of(&ed, name).unwrap();
    assert_eq!(
        row("move-left"),
        KeyCommand {
            name: "move-left".to_owned(),
            keys: strings(&["h", "left"]),
            doc: "Move cursors one grapheme to the left.".to_owned(),
        }
    );
    assert_eq!(row("goto-first-line").keys, strings(&["g g"]));
    assert_eq!(row("search-backward").keys, strings(&["?"]));
}

#[test]
fn a_row_shows_the_first_line_of_a_script_commands_doc() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "test/bound" "Bound.\nSecond line." (lambda (pane) #t))
           (bind-key! 'normal "M q" "test/bound")"#,
    );
    let row = row_of(&ed, "test/bound").unwrap();
    assert_eq!(row.keys, strings(&["M q"]));
    assert_eq!(row.doc, "Bound.");
}

#[test]
fn a_script_reads_the_rows_as_hashmaps() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "probe" "" (lambda (pane)
             (let ([row (car (filter (lambda (row) (equal? (hashmap-ref row 'name) "move-left"))
                                     (key-commands pane)))])
               (log! 'info (string-append (string-join (hashmap-ref row 'keys) ",")
                                          "|" (hashmap-ref row 'doc))))))"#,
    );
    ed.execute_keymap_command("probe", Count::UNTYPED, false);
    ed.settle();
    assert_eq!(
        ed.state.status_msg.text(),
        Some("h,left|Move cursors one grapheme to the left.")
    );
}

#[test]
fn a_local_keymap_binding_is_listed_only_over_its_buffer() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_here(
        &mut ed,
        BindMode::Normal,
        &[key('M'), key('x')],
        "buffer-goto-alternate",
    );
    assert_eq!(
        keys_of(&ed, "buffer-goto-alternate"),
        Some(strings(&["M x"]))
    );

    open_other_buffer(&mut ed, "xyz\n");
    assert_eq!(keys_of(&ed, "buffer-goto-alternate"), Some(Vec::new()));
}

#[test]
fn an_unbound_key_is_not_listed_for_its_old_command() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.state
        .config
        .keymap
        .unbind(BindMode::Normal, &[key('h')], ConfigOrigin::User);
    assert_eq!(keys_of(&ed, "move-left"), Some(strings(&["left"])));
}

#[test]
fn a_sequence_a_higher_layer_hides_is_listed_under_the_command_that_wins() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key('g'), key('g')],
        "move-right",
    );
    assert_eq!(
        keys_of(&ed, "move-right"),
        Some(strings(&["g g", "l", "right"]))
    );
    assert_eq!(keys_of(&ed, "goto-first-line"), Some(Vec::new()));
}

#[test]
fn a_shorter_binding_hides_the_sequences_under_it() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(&mut ed, BindMode::Normal, &[key('G')], "move-left");
    assert_eq!(
        keys_of(&ed, "move-left"),
        Some(strings(&["G", "h", "left"]))
    );
    let listed = listing(&ed);
    assert!(
        !listed
            .iter()
            .flat_map(|row| &row.keys)
            .any(|keys| keys.starts_with("G ")),
        "{listed:?}"
    );
}

#[test]
fn an_unbound_built_in_is_listed_with_no_key() {
    let ed = editor_from("-[a]>bc\n");
    assert_eq!(keys_of(&ed, "buffer-goto-alternate"), Some(Vec::new()));
}

#[test]
fn a_built_in_that_acts_only_in_insert_mode_is_listed_only_under_its_keys() {
    let mut ed = editor_from("-[a]>bc\n");
    assert_eq!(keys_of(&ed, "completion-trigger"), None);
    assert_eq!(keys_of(&ed, "exit-insert"), None);

    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key('M'), key('q')],
        "exit-insert",
    );
    assert_eq!(keys_of(&ed, "exit-insert"), Some(strings(&["M q"])));
}

#[test]
fn a_built_in_only_an_insert_mode_key_runs_is_listed_with_no_key() {
    let mut ed = editor_from("-[a]>bc\n");
    assert_eq!(keys_of(&ed, "delete-word-backward"), Some(Vec::new()));

    bind_global(
        &mut ed,
        BindMode::Insert,
        &[key_ctrl('x')],
        "buffer-goto-alternate",
    );
    assert_eq!(keys_of(&ed, "buffer-goto-alternate"), Some(Vec::new()));
}

#[test]
fn an_unbound_script_command_is_listed_with_no_key() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "test/bound" "Bound." (lambda (pane) #t))
           (define-command! "test/unbound" "Unbound." (lambda (pane) #t))
           (bind-key! 'normal "M q" "test/bound")"#,
    );
    assert_eq!(keys_of(&ed, "test/bound"), Some(strings(&["M q"])));
    assert_eq!(
        row_of(&ed, "test/unbound"),
        Some(KeyCommand {
            name: "test/unbound".to_owned(),
            keys: Vec::new(),
            doc: "Unbound.".to_owned(),
        })
    );
}

#[test]
fn a_script_function_is_never_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-function! "test/bound-fn" "Bound." (lambda (pane) #t))
           (define-function! "test/unbound-fn" "Unbound." (lambda (pane) #t))
           (bind-key! 'normal "M q" "test/bound-fn")"#,
    );
    assert_eq!(keys_of(&ed, "test/bound-fn"), None);
    assert_eq!(keys_of(&ed, "test/unbound-fn"), None);
}

#[test]
fn an_unbound_lazy_command_is_listed_and_a_lazy_function_is_not() {
    use hume_scripting::attribution::{EntryId, PluginId};
    use hume_scripting::host::{DeclaredNames, EditorHost};

    let mut ed = editor_from("-[a]>bc\n");
    let plugin = PluginId::User {
        user: "user".to_owned(),
        repo: "tp".to_owned(),
    };
    {
        let mut host = init_host!(ed);
        host.commands()
            .register_lazy_commands(
                &EntryId::main(plugin),
                &DeclaredNames {
                    commands: vec!["tp/lazy".into()],
                    functions: vec!["tp/lazy-fn".into()],
                    ..Default::default()
                },
            )
            .expect("free names");
    }
    let row = row_of(&ed, "tp/lazy").unwrap();
    assert_eq!(row.keys, Vec::<String>::new());
    assert!(row.doc.ends_with(", not loaded)"), "{}", row.doc);
    assert_eq!(keys_of(&ed, "tp/lazy-fn"), None);
}

#[test]
fn a_bound_lazy_command_is_listed_with_its_plugin_in_place_of_a_doc() {
    use hume_scripting::attribution::{EntryId, PluginId};
    use hume_scripting::host::EditorHost;

    let mut ed = editor_from("-[a]>bc\n");
    let plugin = PluginId::User {
        user: "user".to_owned(),
        repo: "tp".to_owned(),
    };
    {
        let mut host = init_host!(ed);
        host.commands()
            .register_lazy_commands(
                &EntryId::main(plugin),
                &hume_scripting::host::DeclaredNames {
                    commands: vec!["tp/lazy".into()],
                    ..Default::default()
                },
            )
            .expect("a free name");
    }
    bind_global(&mut ed, BindMode::Normal, &[key('M'), key('q')], "tp/lazy");
    let row = row_of(&ed, "tp/lazy").unwrap();
    assert_eq!(row.keys, strings(&["M q"]));
    assert!(row.doc.ends_with(", not loaded)"), "{}", row.doc);
}

#[test]
fn a_key_bound_to_no_command_is_not_listed() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key('M'), key('q')],
        "no-such-command",
    );
    let listed = listing(&ed);
    assert!(
        !listed
            .iter()
            .any(|row| row.name == "no-such-command" || row.keys.iter().any(|keys| keys == "M q")),
        "{listed:?}"
    );
}

#[test]
fn extend_mode_lists_an_override_under_its_command() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Extend,
        &[key('M'), key('M')],
        "move-left",
    );
    assert_eq!(keys_of(&ed, "move-left"), Some(strings(&["h", "left"])));
    assert_eq!(
        keys_of(&ed, "select-uppercase-word"),
        Some(strings(&["M M"]))
    );

    ed.feed_key(key('e'));
    assert_eq!(
        keys_of(&ed, "move-left"),
        Some(strings(&["h", "left", "M M"]))
    );
    assert_eq!(keys_of(&ed, "select-uppercase-word"), Some(Vec::new()));
}

#[test]
fn bound_rows_come_first_in_key_order_then_unbound_commands_by_name() {
    let ed = editor_from("-[a]>bc\n");
    let rows = listing(&ed);
    let split = rows
        .iter()
        .position(|row| row.keys.is_empty())
        .expect("some built-in is unbound");
    let (bound, unbound) = rows.split_at(split);
    assert!(unbound.iter().all(|row| row.keys.is_empty()));

    let first_keys: Vec<(String, bool)> = bound
        .iter()
        .map(|row| {
            let first = &row.keys[0];
            (first.to_lowercase(), first.chars().any(char::is_uppercase))
        })
        .collect();
    let mut sorted = first_keys.clone();
    sorted.sort();
    assert_eq!(first_keys, sorted);
    let x = bound
        .iter()
        .position(|row| row.name == "select-line")
        .unwrap();
    let big_x = bound
        .iter()
        .position(|row| row.name == "select-line-backward")
        .unwrap();
    assert!(
        bound[x].keys.contains(&"x".to_owned()) && x < big_x,
        "x before X"
    );

    let names: Vec<&str> = unbound.iter().map(|row| row.name.as_str()).collect();
    let mut by_name = names.clone();
    by_name.sort_unstable();
    assert_eq!(names, by_name);
}

#[test]
fn every_sequence_is_resolved_once() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_here(
        &mut ed,
        BindMode::Normal,
        &[key('g'), key('q')],
        "move-left",
    );
    bind_global(
        &mut ed,
        BindMode::Extend,
        &[key('M'), key('M')],
        "move-left",
    );
    ed.feed_key(key('e'));

    RESOLVED.with_borrow_mut(Vec::clear);
    let rows = listing(&ed);
    let resolved = RESOLVED.with_borrow_mut(std::mem::take);

    let distinct: std::collections::HashSet<_> = resolved.iter().collect();
    assert_eq!(distinct.len(), resolved.len(), "a sequence resolved twice");
    let listed: usize = rows.iter().map(|row| row.keys.len()).sum();
    assert!(
        resolved.len() > listed,
        "every listed sequence and every prefix resolves: {} resolved, {listed} listed",
        resolved.len()
    );
}

#[test]
fn the_key_hint_box_lists_what_the_listing_lists_under_its_prefix() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key('m'), key('q')],
        "move-left",
    );
    let rows = listing(&ed);
    ed.feed_key(key('m'));
    let hints = ed.key_hints();
    assert!(!hints.is_empty());
    for hint in hints {
        let sequence = format!("m {}", hint.name);
        match hint.target {
            HintTarget::Command(name) => {
                let row = rows.iter().find(|row| *row.name == *name).unwrap();
                assert!(row.keys.contains(&sequence), "{sequence} runs {name}");
            }
            HintTarget::Group => assert!(
                rows.iter()
                    .flat_map(|row| &row.keys)
                    .any(|keys| keys.starts_with(&format!("{sequence} "))),
                "{sequence} opens a group"
            ),
        }
    }
}

#[test]
fn opening_the_palette_with_the_example_config_resolves_each_sequence_once() {
    let root = tempfile::tempdir().unwrap();
    let mut bench = CommandPaletteBench::new(root.path());
    RESOLVED.with_borrow_mut(Vec::clear);
    bench.open();
    let resolved = RESOLVED.with_borrow_mut(std::mem::take);

    let mut seen = std::collections::HashSet::new();
    let repeated: Vec<&(BindMode, Vec<CanonicalKey>)> =
        resolved.iter().filter(|keys| !seen.insert(*keys)).collect();
    assert_eq!(
        repeated,
        [&(BindMode::Extend, vec![CanonicalKey::from(key('H'))])],
        "only the H press's own lookup repeats, among {} resolved",
        resolved.len()
    );
}

#[test]
fn a_local_keymap_hides_the_global_sequence_it_rebinds() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_here(
        &mut ed,
        BindMode::Normal,
        &[key('g'), key('g')],
        "move-right",
    );
    assert_eq!(
        keys_of(&ed, "move-right"),
        Some(strings(&["g g", "l", "right"]))
    );
    assert_eq!(keys_of(&ed, "goto-first-line"), Some(Vec::new()));

    open_other_buffer(&mut ed, "xyz\n");
    assert_eq!(keys_of(&ed, "move-right"), Some(strings(&["l", "right"])));
    assert_eq!(keys_of(&ed, "goto-first-line"), Some(strings(&["g g"])));
}
