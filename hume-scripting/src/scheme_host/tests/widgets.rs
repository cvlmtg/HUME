use std::time::Duration;

use hume_core::{HostToken, PopupLayout, TruncateEnd};
use hume_rope::spanned::SpannedText;

use super::editor::editor_host;
use super::*;
use crate::host::{PickerStep, PopupKind, RowDisplay, RowSpanScopes, WorkspaceReads};
use crate::testing::recording_host::{Call, DrawerShown, PickerShown, RecordingHost};

/// A keymap of one binding for the key `esc`, as a script writes it.
const KEYMAP: &str = r#"(hashmap (make-default-comparator) "esc" (lambda (item token) item))"#;

/// A host that imports `(hume editor)` and the editor the widgets open on.
fn opened() -> (SchemeHost, RecordingHost) {
    (editor_host(), RecordingHost::new())
}

fn plain(text: &str) -> RowDisplay {
    RowDisplay {
        content: SpannedText::plain(text.to_owned()),
        scope: None,
        selected_scope: None,
    }
}

/// The token the script variable `name` holds.
fn token_of(host: &mut SchemeHost, name: &str) -> HostToken {
    HostToken::from_script(u64::try_from(fixnum(host, name)).expect("a token is not negative"))
}

/// Calls the procedure the host was handed as its `index`th, with `args`.
fn call_handed(
    host: &mut SchemeHost,
    editor: &mut RecordingHost,
    index: usize,
    args: Vec<ScriptValue>,
) -> Result<Rooted, Halted> {
    let callback = editor.handed.callbacks[index].clone();
    host.call(ScriptCall::new(callback, args), 1000, editor)
        .outcome
}

/// The picker options of a call that gave none.
fn default_picker() -> PickerShown {
    PickerShown {
        prompt: String::new(),
        query: String::new(),
        truncate: TruncateEnd::Head,
        render: false,
        on_close: false,
    }
}

#[test]
fn prompt_opens_over_the_focused_pane_and_hands_the_host_its_procedure() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(define got #f)
           (prompt-show! (open-pane) "Name" (lambda (text) (set! got text)))
           (prompt-show! (open-pane) "Other" (lambda (text) text) #:prefill "pre")"#,
    );
    let pane = editor.pane();
    assert_eq!(
        editor.calls,
        [
            Call::PromptShow {
                pane,
                label: "Name".to_owned(),
                prefill: String::new(),
            },
            Call::PromptShow {
                pane,
                label: "Other".to_owned(),
                prefill: "pre".to_owned(),
            },
        ]
    );
    call_handed(
        &mut host,
        &mut editor,
        0,
        vec![ScriptValue::String("typed".to_owned())],
    )
    .expect("the procedure returns");
    holds_on(&mut host, &mut editor, r#"(equal? got "typed")"#);
}

#[test]
fn on_next_char_hands_the_host_its_procedure() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        "(define got #f) (on-next-char! (lambda (c) (set! got c)))",
    );
    assert_eq!(editor.calls, [Call::OnNextChar]);
    call_handed(&mut host, &mut editor, 0, vec![ScriptValue::Char('x')])
        .expect("the procedure returns");
    holds_on(&mut host, &mut editor, r"(eqv? got #\x)");
}

#[test]
fn popup_show_opens_with_the_defaults_of_its_keywords_and_popup_close_names_the_token() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(define a (popup-show! (open-pane) "plain"))
           (define b (popup-show! (open-pane) "styled" #:anchor 'bottom
                                  #:kind 'scrollable #:lang "rust"))
           (popup-close! a)
           (popup-close! #f)"#,
    );
    let pane = editor.pane();
    let a = token_of(&mut host, "a");
    assert_ne!(a, token_of(&mut host, "b"));
    assert_eq!(
        editor.calls,
        [
            Call::PopupShow {
                pane,
                text: "plain".to_owned(),
                kind: PopupKind::Sticky,
                layout: PopupLayout::Cursor,
                lang: None,
            },
            Call::PopupShow {
                pane,
                text: "styled".to_owned(),
                kind: PopupKind::Scrollable,
                layout: PopupLayout::Docked,
                lang: Some("rust".to_owned()),
            },
            Call::PopupClose(a),
            Call::PopupClose(HostToken::NONE),
        ]
    );
}

#[test]
fn popup_show_refuses_a_keyword_outside_its_names() {
    let (mut host, mut editor) = opened();
    for (call, expected) in [
        (
            "(popup-show! (open-pane) \"x\" #:anchor 'left)",
            "#:anchor: expected 'cursor, 'bottom, or 'fit left",
        ),
        (
            "(popup-show! (open-pane) \"x\" #:kind 'loud)",
            "#:kind: expected 'sticky or 'scrollable loud",
        ),
        (
            "(popup-show! (open-pane) \"x\" #:lang 5)",
            "#:lang: expected a string 5",
        ),
        ("(popup-show! (open-pane) 5)", "text: expected a string 5"),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), expected);
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn menu_show_hands_the_host_its_rows_payloads_and_procedure() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(define chosen #f)
           (define t (menu-show! (open-pane)
                       (list (cons "a" 'x)
                             (cons (hashmap (make-default-comparator)
                                            'text "bc"
                                            'spans (list (hashmap (make-default-comparator)
                                                                  'start-char 0 'end-char 1
                                                                  'scope "s" 'selected-scope "t"))
                                            'scope "r" 'selected-scope "u")
                                   'y))
                       (lambda (item token) (set! chosen item))))
           (menu-close! t)"#,
    );
    let token = token_of(&mut host, "t");
    let styled = RowDisplay {
        content: SpannedText::new(
            "bc".to_owned(),
            vec![(
                0,
                1,
                RowSpanScopes {
                    scope: "s".to_owned(),
                    selected: Some("t".to_owned()),
                },
            )],
        )
        .expect("the span fits"),
        scope: Some("r".to_owned()),
        selected_scope: Some("u".to_owned()),
    };
    assert_eq!(
        editor.calls,
        [
            Call::MenuShow {
                pane: editor.pane(),
                items: vec![plain("a"), styled],
            },
            Call::MenuClose(token),
        ]
    );
    let second = editor.handed.payloads[1].clone();
    call_handed(
        &mut host,
        &mut editor,
        0,
        vec![ScriptValue::Held(second), ScriptValue::Token(token)],
    )
    .expect("the procedure returns");
    holds_on(&mut host, &mut editor, "(eq? chosen 'y)");
}

/// R7RS §6.4: a list is a chain of pairs, so a row written as a list is
/// the pair of its first element and the list of the rest.
#[test]
fn a_row_written_as_a_proper_list_is_the_pair_of_its_display_and_its_tail() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(define chosen #f)
           (menu-show! (open-pane) (list (list "a" "b")) (lambda (item token) (set! chosen item)))"#,
    );
    assert_eq!(
        editor.calls,
        [Call::MenuShow {
            pane: editor.pane(),
            items: vec![plain("a")],
        }]
    );
    let payload = editor.handed.payloads[0].clone();
    call_handed(
        &mut host,
        &mut editor,
        0,
        vec![ScriptValue::Held(payload), ScriptValue::ABSENT],
    )
    .expect("the procedure returns");
    holds_on(&mut host, &mut editor, r#"(equal? chosen '("b"))"#);
}

#[test]
fn a_menu_row_and_its_text_and_scopes_may_be_symbols_read_as_their_names() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(menu-show! (open-pane)
             (list (cons 'plain 'x)
                   (cons (hashmap (make-default-comparator)
                                  'text 'bc
                                  'spans (list (hashmap (make-default-comparator)
                                                        'start-char 0 'end-char 1 'scope 's))
                                  'scope 'r 'selected-scope 'u)
                         'y))
             (lambda (item token) item))"#,
    );
    let styled = RowDisplay {
        content: SpannedText::new(
            "bc".to_owned(),
            vec![(
                0,
                1,
                RowSpanScopes {
                    scope: "s".to_owned(),
                    selected: None,
                },
            )],
        )
        .expect("the span fits"),
        scope: Some("r".to_owned()),
        selected_scope: Some("u".to_owned()),
    };
    assert_eq!(
        editor.calls,
        [Call::MenuShow {
            pane: editor.pane(),
            items: vec![plain("plain"), styled],
        }]
    );
}

#[test]
fn a_row_display_without_spans_keeps_its_scopes() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(menu-show! (open-pane)
             (list (cons (hashmap (make-default-comparator) 'text "a" 'scope "r"
                                  'selected-scope "u")
                         'x))
             (lambda (item token) item))"#,
    );
    assert_eq!(
        editor.calls,
        [Call::MenuShow {
            pane: editor.pane(),
            items: vec![RowDisplay {
                content: SpannedText::plain("a".to_owned()),
                scope: Some("r".to_owned()),
                selected_scope: Some("u".to_owned()),
            }],
        }]
    );
}

#[test]
fn a_menu_row_is_refused_for_each_way_it_can_be_wrong() {
    let (mut host, mut editor) = opened();
    let menu = |items: &str| format!("(menu-show! (open-pane) {items} (lambda (item token) item))");
    for (items, expected) in [
        ("'()", "items: must not be empty"),
        ("5", "items: expected a proper list 5"),
        ("(list 5)", "items 0: expected (display . payload) 5"),
        (
            r#"(list (cons "a" #f))"#,
            "items 0: item payload must not be #f (#f is reserved for no item)",
        ),
        (
            "(list (cons 5 'x))",
            "items 0: expected a string or a hashmap with keys from 'text 'spans 'scope 'selected-scope 5",
        ),
        (
            r#"(list (cons (hashmap (make-default-comparator) 'text "a" 'bogus 1) 'x))"#,
            "items 0: unknown key 'bogus, expected one of 'text 'spans 'scope 'selected-scope",
        ),
        (
            r#"(list (cons (hashmap (make-default-comparator) 'text "abc"
                                    'spans (list (hashmap (make-default-comparator)
                                                          'start-char 0 'end-char 9 'scope "s")))
                          'x))"#,
            "items 0 'spans 0: end 9 is past the text's char length 3",
        ),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, &menu(items)),
            expected,
            "{items}"
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn drawer_show_list_opens_with_the_defaults_of_its_keywords() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(define chosen #f)
           (define a (drawer-show-list! (open-pane)
                       (list (cons "a" 'x) (cons "b" 'y))
                       (lambda (item index) (set! chosen item))))
           (define b (drawer-show-list! (open-pane) (list 'k1 'k2 'k3)
                       (lambda (item index) item)
                       #:selected 1 #:truncate 'head
                       #:render (lambda (keys budget) keys)))"#,
    );
    let pane = editor.pane();
    assert_eq!(
        editor.calls,
        [
            Call::DrawerShowList {
                pane,
                items: DrawerShown::Rows(vec![plain("a"), plain("b")]),
                selected: 0,
                truncate: TruncateEnd::Tail,
            },
            Call::DrawerShowList {
                pane,
                items: DrawerShown::Keys(3),
                selected: 1,
                truncate: TruncateEnd::Head,
            },
        ]
    );
    assert_eq!(editor.handed.callbacks.len(), 3, "two selects and a render");
    let first = editor.handed.payloads[0].clone();
    call_handed(
        &mut host,
        &mut editor,
        0,
        vec![ScriptValue::Held(first), ScriptValue::Int(0)],
    )
    .expect("the procedure returns");
    holds_on(&mut host, &mut editor, "(eq? chosen 'x)");
}

#[test]
fn a_drawer_is_updated_read_and_closed_by_the_token_its_opener_returned() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(define t (drawer-show-list! (open-pane)
                       (list (cons "a" 'x) (cons "b" 'y))
                       (lambda (item index) item)
                       #:selected 1))
           (define picked (drawer-selection t))
           (define updated (drawer-update-list! t (list (cons "c" 'z)) (lambda (item index) item) #:selected 0))
           (define stale (drawer-update-list! 12345 (list (cons "c" 'z)) (lambda (item index) item) #:selected 0))
           (define rendered (drawer-update-list! t (list 'k1) (lambda (item index) item) #:selected 0
                              #:render (lambda (keys budget) keys)))
           (define after-update (drawer-selection t))
           (drawer-close! t)
           (define after-close (drawer-selection t))"#,
    );
    holds_on(
        &mut host,
        &mut editor,
        r"(and (equal? picked '(y . 1))
               (eq? updated #t)
               (eq? stale #f)
               (eq? rendered #t)
               (equal? after-update '(k1 . 0))
               (eq? after-close #f))",
    );
    let token = token_of(&mut host, "t");
    let [
        _,
        Call::DrawerUpdateList {
            token: first,
            items: DrawerShown::Rows(rows),
            selected: Some(0),
        },
        Call::DrawerUpdateList { token: second, .. },
        Call::DrawerUpdateList {
            token: third,
            items: DrawerShown::Keys(1),
            selected: Some(0),
        },
        Call::DrawerClose(closed),
    ] = editor.calls.as_slice()
    else {
        panic!("the calls the script made: {:?}", editor.calls);
    };
    assert_eq!(
        (*first, *second, *third, *closed),
        (token, HostToken::from_script(12345), token, token)
    );
    assert_eq!(*rows, [plain("c")]);
}

#[test]
fn drawer_rows_and_selection_are_refused_for_each_way_they_can_be_wrong() {
    let (mut host, mut editor) = opened();
    for (call, expected) in [
        (
            "(drawer-show-list! (open-pane) '() (lambda (i x) i))",
            "items: must not be empty",
        ),
        (
            "(drawer-show-list! (open-pane) '() (lambda (i x) i) #:render (lambda (k b) k))",
            "items: must not be empty",
        ),
        (
            "(drawer-show-list! (open-pane) (list #f) (lambda (i x) i) #:render (lambda (k b) k))",
            "items: item payload must not be #f (#f is reserved for no item)",
        ),
        (
            "(drawer-show-list! (open-pane) (list (cons \"a\" 1)) (lambda (i x) i) #:selected -1)",
            "#:selected: expected a non-negative exact integer -1",
        ),
        (
            "(drawer-update-list! 1 (list (cons \"a\" 1)) (lambda (i x) i) #:selected -1)",
            "#:selected: expected a non-negative exact integer -1",
        ),
        (
            "(drawer-show-list! (open-pane) (list (cons \"a\" 1)) (lambda (i x) i) #:truncate 'middle)",
            "#:truncate: expected 'head or 'tail middle",
        ),
        (
            "(drawer-selection 'x)",
            "token: expected a non-negative exact integer x",
        ),
        (
            "(drawer-close! -1)",
            "token: expected a non-negative exact integer -1",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), expected, "{call}");
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn picker_opens_with_the_defaults_of_its_keywords() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(picker-show! (open-pane) (list (cons "a" 1) (cons "b" 2)) {KEYMAP})
               (picker-show! (open-pane) '() {KEYMAP} #:prompt "P> " #:pending #t #:query "q"
                             #:truncate 'tail #:render (lambda (item score width) item)
                             #:on-close (lambda () 1))"#
        ),
    );
    let pane = editor.pane();
    assert_eq!(
        editor.calls,
        [
            Call::PickerShow {
                pane,
                items: vec!["a".to_owned(), "b".to_owned()],
                keymap: vec![("esc".to_owned(), true)],
                shown: default_picker(),
                pending: false,
            },
            Call::PickerShow {
                pane,
                items: Vec::new(),
                keymap: vec![("esc".to_owned(), true)],
                shown: PickerShown {
                    prompt: "P> ".to_owned(),
                    query: "q".to_owned(),
                    truncate: TruncateEnd::Tail,
                    render: true,
                    on_close: true,
                },
                pending: true,
            },
        ]
    );
}

#[test]
fn a_picker_keymap_hands_the_host_each_binding_with_its_spec_and_what_it_takes() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        r#"(define seen '())
           (picker-show! (open-pane) (list (cons "a" 1))
                         (hashmap (make-default-comparator)
                                  "esc" (lambda (token) (set! seen (cons (list 'esc token) seen)))
                                  "enter" (lambda (item token) (set! seen (cons (list 'enter item token) seen)))
                                  "ctrl-n" (lambda args (set! seen (cons (cons 'next args) seen)))))"#,
    );
    let Call::PickerShow { keymap, .. } = &editor.calls[0] else {
        panic!("the picker opens: {:?}", editor.calls);
    };
    let keymap = keymap.clone();
    let mut bindings = keymap.clone();
    bindings.sort();
    assert_eq!(
        bindings,
        [
            ("ctrl-n".to_owned(), true),
            ("enter".to_owned(), true),
            ("esc".to_owned(), false),
        ],
        "a binding that accepts two arguments takes the item"
    );
    let payload = editor.handed.payloads[0].clone();
    let token = ScriptValue::Token(HostToken::from_script(7));
    for (index, (_, takes_item)) in keymap.iter().enumerate() {
        let args = if *takes_item {
            vec![ScriptValue::Held(payload.clone()), token.clone()]
        } else {
            vec![token.clone()]
        };
        call_handed(&mut host, &mut editor, index, args).expect("the binding returns");
    }
    holds_on(
        &mut host,
        &mut editor,
        "(and (member '(esc 7) seen) (member '(enter 1 7) seen) (member '(next 1 7) seen) #t)",
    );
}

#[test]
fn a_picker_refuses_the_items_and_the_keymap_it_cannot_read() {
    let (mut host, mut editor) = opened();
    for (call, expected) in [
        (
            format!("(picker-show! (open-pane) (list (cons 5 1)) {KEYMAP})"),
            "items 0: expected a string 5".to_owned(),
        ),
        (
            format!("(picker-show! (open-pane) (list (cons \"a\" #f)) {KEYMAP})"),
            "items 0: item payload must not be #f (#f is reserved for no item)".to_owned(),
        ),
        (
            "(picker-show! (open-pane) '() 5)".to_owned(),
            "keymap: expected a hashmap with symbol or string keys 5".to_owned(),
        ),
        (
            r#"(picker-show! (open-pane) '() (hashmap (make-default-comparator) "z f" (lambda (i t) i)))"#
                .to_owned(),
            "keymap: key spec 'z f' must name exactly one key, not a sequence".to_owned(),
        ),
        (
            format!("(picker-show! (open-pane) '() {KEYMAP} #:pending 1)"),
            "#:pending: expected a boolean 1".to_owned(),
        ),
        (
            format!("(picker-show! (open-pane) '() {KEYMAP} #:truncate 'middle)"),
            "#:truncate: expected 'head or 'tail middle".to_owned(),
        ),
        (
            format!("(picker-show! (open-pane) '() {KEYMAP} #:prompt 5)"),
            "#:prompt: expected a string 5".to_owned(),
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, &call), expected, "{call}");
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn a_picker_is_fed_moved_and_closed_by_the_token_its_opener_returned() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(define t (picker-show! (open-pane) '() {KEYMAP}))
               (define pushed (picker-push! t (list (cons "b" 2))))
               (define replaced (picker-replace! t '()))
               (define stale (picker-push! 12345 '()))
               (define stopped (picker-source-stop! t))
               (picker-move! t -1)
               (picker-move! t 2 #:by 'page)
               (picker-close! t)
               (picker-close! #f)
               (define after-close (picker-source-stop! t))"#
        ),
    );
    holds_on(
        &mut host,
        &mut editor,
        "(and (eq? pushed #t) (eq? replaced #t) (eq? stale #f) (eq? stopped #t) (eq? after-close #f))",
    );
    let t = token_of(&mut host, "t");
    let stale = HostToken::from_script(12345);
    assert_eq!(
        editor.calls[1..],
        [
            Call::PickerFeed {
                token: t,
                items: vec!["b".to_owned()],
                replace: false,
            },
            Call::PickerFeed {
                token: t,
                items: Vec::new(),
                replace: true,
            },
            Call::PickerFeed {
                token: stale,
                items: Vec::new(),
                replace: false,
            },
            Call::PickerSourceStop(t),
            Call::PickerMove {
                token: t,
                count: -1,
                step: PickerStep::Row,
            },
            Call::PickerMove {
                token: t,
                count: 2,
                step: PickerStep::Page,
            },
            Call::PickerClose(t),
            Call::PickerClose(HostToken::NONE),
            Call::PickerSourceStop(t),
        ]
    );
}

#[test]
fn picker_move_refuses_a_count_and_a_step_it_cannot_read() {
    let (mut host, mut editor) = opened();
    for (call, expected) in [
        (
            "(picker-move! 1 1.5)",
            "count: expected an exact integer 1.5",
        ),
        (
            "(picker-move! 1 1 #:by 'fast)",
            "#:by: expected 'row, 'page, or 'half-page fast",
        ),
        (
            "(picker-move! 'x 1)",
            "token: expected a non-negative exact integer x",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), expected, "{call}");
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn picker_source_spawn_runs_in_the_editors_directory_unless_a_keyword_says_otherwise() {
    let (mut host, mut editor) = opened();
    let cwd = editor.cwd().to_path_buf();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(define t (picker-show! (open-pane) '() {KEYMAP}))
               (define ran-first (picker-source-spawn! t "rg" '("--files")))
               (define ran-second (picker-source-spawn! 12345 "rg" '() #:cwd "sub" #:nul #t
                                                    #:ok-exit-codes '(0 1)))"#
        ),
    );
    holds_on(
        &mut host,
        &mut editor,
        "(and (eq? ran-first #t) (eq? ran-second #f))",
    );
    let t = token_of(&mut host, "t");
    assert_eq!(
        editor.calls[1..],
        [
            Call::PickerSourceSpawn {
                token: t,
                cmd: "rg".to_owned(),
                args: vec!["--files".to_owned()],
                cwd: cwd.clone(),
                nul: false,
                ok_exit_codes: vec![0],
            },
            Call::PickerSourceSpawn {
                token: HostToken::from_script(12345),
                cmd: "rg".to_owned(),
                args: Vec::new(),
                cwd: cwd.join("sub"),
                nul: true,
                ok_exit_codes: vec![0, 1],
            },
        ]
    );
}

#[test]
fn picker_source_spawn_refuses_a_command_and_keywords_it_cannot_use() {
    let (mut host, mut editor) = opened();
    for (call, expected) in [
        (
            r#"(picker-source-spawn! 1 " " '())"#,
            "cmd must not be empty",
        ),
        (
            r#"(picker-source-spawn! 1 5 '())"#,
            "cmd: expected a string 5",
        ),
        (
            r#"(picker-source-spawn! 1 "rg" '(1))"#,
            "args: expected a string 1",
        ),
        (
            r#"(picker-source-spawn! 1 "rg" '() #:cwd 5)"#,
            "#:cwd: expected a string path 5",
        ),
        (
            r#"(picker-source-spawn! 1 "rg" '() #:nul 'yes)"#,
            "#:nul: expected a boolean yes",
        ),
        (
            r#"(picker-source-spawn! 1 "rg" '() #:ok-exit-codes '(1 9999999999))"#,
            "#:ok-exit-codes: expected a list of exact integers within 32 bits (1 9999999999)",
        ),
        (
            r#"(picker-source-spawn! 1 "rg" '() #:ok-exit-codes '(a))"#,
            "#:ok-exit-codes: expected a list of exact integers (a)",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), expected, "{call}");
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn a_procedure_with_the_wrong_count_of_arguments_is_refused_where_a_widget_keeps_it() {
    let (mut host, mut editor) = opened();
    let items = r#"(list (cons "a" 1))"#;
    let two = "(lambda (item index) item)";
    for (call, expected) in [
        (
            r#"(prompt-show! (open-pane) "l" (lambda () 1))"#.to_owned(),
            "on-confirm: expected a procedure that accepts 1 argument ",
        ),
        (
            "(on-next-char! (lambda () 1))".to_owned(),
            "callback: expected a procedure that accepts 1 argument ",
        ),
        (
            format!("(menu-show! (open-pane) {items} (lambda () 1))"),
            "on-select: expected a procedure that accepts 2 arguments ",
        ),
        (
            format!("(drawer-show-list! (open-pane) {items} (lambda (item) item))"),
            "on-select: expected a procedure that accepts 2 arguments ",
        ),
        (
            format!("(drawer-show-list! (open-pane) {items} {two} #:render (lambda (keys) keys))"),
            "#:render: expected a procedure that accepts 2 arguments ",
        ),
        (
            format!("(drawer-update-list! 1 {items} (lambda (item) item) #:selected 0)"),
            "on-select: expected a procedure that accepts 2 arguments ",
        ),
        (
            format!("(drawer-update-list! 1 {items} {two} #:selected 0 #:render (lambda (keys) keys))"),
            "#:render: expected a procedure that accepts 2 arguments ",
        ),
        (
            r#"(picker-show! (open-pane) '() (hashmap (make-default-comparator) "esc" (lambda () 1)))"#
                .to_owned(),
            "keymap 'esc': expected a procedure that accepts 1 or 2 arguments ",
        ),
        (
            r#"(picker-show! (open-pane) '() (hashmap (make-default-comparator) "esc" 5))"#
                .to_owned(),
            "keymap 'esc': expected a procedure 5",
        ),
        (
            format!("(picker-show! (open-pane) '() {KEYMAP} #:render (lambda (item score) item))"),
            "#:render: expected a procedure that accepts 3 arguments ",
        ),
        (
            format!("(picker-show! (open-pane) '() {KEYMAP} #:on-close (lambda (x) x))"),
            "#:on-close: expected a procedure that accepts 0 arguments ",
        ),
        (
            format!(
                "(picker-show-live! (open-pane) {KEYMAP} #:source (lambda (t q) q) #:render (lambda (a) a))"
            ),
            "#:render: expected a procedure that accepts 3 arguments ",
        ),
        (
            format!(
                "(picker-show-live! (open-pane) {KEYMAP} #:source (lambda (t q) q) #:on-close (lambda (a) a))"
            ),
            "#:on-close: expected a procedure that accepts 0 arguments ",
        ),
        (
            r#"(picker-show-live! (open-pane) (hashmap (make-default-comparator) "esc" (lambda (a b c) a))
                            #:source (lambda (t q) q))"#
                .to_owned(),
            "keymap 'esc': expected a procedure that accepts 1 or 2 arguments ",
        ),
    ] {
        let refused = refusal_on(&mut host, &mut editor, &call);
        assert!(refused.starts_with(expected), "{call}: {refused}");
    }
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(prompt-show! (open-pane) "l" 5)"#
        ),
        "on-confirm: expected a procedure 5"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn a_keyword_a_widget_does_not_declare_is_refused_by_the_binder() {
    let (mut host, mut editor) = opened();
    let rows = r#"(list (cons "a" 1))"#;
    let one = "(lambda (item) item)";
    let two = "(lambda (item index) item)";
    for call in [
        format!(r#"(prompt-show! (open-pane) "l" {one} #:nope 1)"#),
        r#"(popup-show! (open-pane) "x" #:nope 1)"#.to_owned(),
        format!("(drawer-show-list! (open-pane) {rows} {two} #:nope 1)"),
        format!("(drawer-update-list! 1 {rows} {two} #:selected 0 #:nope 1)"),
        format!("(picker-show! (open-pane) {rows} {KEYMAP} #:nope 1)"),
        r#"(picker-source-spawn! 1 "rg" '() #:nope 1)"#.to_owned(),
        "(picker-move! 1 1 #:nope 1)".to_owned(),
        format!("(picker-show-live! (open-pane) {KEYMAP} #:source (lambda (t q) q) #:nope 1)"),
        "(picker-command-source (lambda (q) #f) #:nope 1)".to_owned(),
    ] {
        let refused = refusal_on(&mut host, &mut editor, &call);
        assert!(refused.contains("unknown keyword"), "{call}: {refused}");
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn live_picker_opens_with_the_defaults_of_its_keywords_and_does_not_query_an_empty_one() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(define seen '())
               (define t (picker-show-live! (open-pane) {KEYMAP}
                           #:source (lambda (token query) (set! seen (cons query seen)))))"#
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::PickerShowLive {
            pane: editor.pane(),
            keymap: vec![("esc".to_owned(), true)],
            shown: default_picker(),
        }]
    );
    holds_on(&mut host, &mut editor, "(null? seen)");
    assert!(editor.live_timers().is_empty());
}

#[test]
fn live_picker_passes_each_keyword_it_is_given_and_queries_a_non_empty_query_at_once() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(define seen '())
               (define t (picker-show-live! (open-pane) {KEYMAP}
                           #:source (lambda (token query) (set! seen (cons (list token query) seen)))
                           #:prompt "rg> " #:query "abc" #:truncate 'tail
                           #:render (lambda (item score width) item)
                           #:on-close (lambda () 1)))"#
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::PickerShowLive {
            pane: editor.pane(),
            keymap: vec![("esc".to_owned(), true)],
            shown: PickerShown {
                prompt: "rg> ".to_owned(),
                query: "abc".to_owned(),
                truncate: TruncateEnd::Tail,
                render: true,
                on_close: true,
            },
        }]
    );
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal? seen (list (list t "abc")))"#,
    );
    assert!(editor.live_timers().is_empty());
}

/// The query change a live picker's procedure is told of, then the callbacks
/// that came due `by` later.
fn change_query(
    host: &mut SchemeHost,
    editor: &mut RecordingHost,
    token: HostToken,
    query: &str,
    by: Duration,
) -> Vec<Result<Rooted, Halted>> {
    let on_query_change = editor
        .handed
        .callbacks
        .last()
        .expect("a live picker hands its query procedure last")
        .clone();
    host.call(
        ScriptCall::new(
            on_query_change,
            vec![
                ScriptValue::Token(token),
                ScriptValue::String(query.to_owned()),
            ],
        ),
        1000,
        editor,
    )
    .outcome
    .expect("the query procedure returns");
    editor
        .advance(by)
        .into_iter()
        .map(|(_, callback)| {
            host.call(ScriptCall::new(callback, Vec::new()), 1000, editor)
                .outcome
        })
        .collect()
}

#[test]
fn a_query_change_stops_the_running_source_and_calls_the_source_after_the_delay() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(define seen '())
               (define t (picker-show-live! (open-pane) {KEYMAP}
                           #:source (lambda (token query) (set! seen (cons query seen)))))"#
        ),
    );
    let token = token_of(&mut host, "t");
    editor.calls.clear();
    let ran = change_query(
        &mut host,
        &mut editor,
        token,
        "a",
        Duration::from_millis(149),
    );
    assert!(ran.is_empty());
    assert_eq!(
        editor.calls[0],
        Call::PickerSourceStop(token),
        "the running source stops at the keystroke"
    );
    holds_on(&mut host, &mut editor, "(null? seen)");
    change_query(&mut host, &mut editor, token, "ab", Duration::ZERO);
    let ran = editor.advance(Duration::from_millis(150));
    assert_eq!(ran.len(), 1, "one timer is left, the last change's");
    for (_, callback) in ran {
        host.call(ScriptCall::new(callback, Vec::new()), 1000, &mut editor)
            .outcome
            .expect("the debounced call returns");
    }
    holds_on(&mut host, &mut editor, r#"(equal? seen '("ab"))"#);
}

#[test]
fn the_debounce_delay_of_a_live_picker_is_150_ms_unless_a_keyword_says_otherwise() {
    for (keyword, delay) in [("", 150), ("#:debounce-ms 40", 40), ("#:debounce-ms 0", 0)] {
        let (mut host, mut editor) = opened();
        run_on(
            &mut host,
            &mut editor,
            &format!(
                r#"(define t (picker-show-live! (open-pane) {KEYMAP}
                               #:source (lambda (token query) query) {keyword}))"#
            ),
        );
        let token = token_of(&mut host, "t");
        editor.calls.clear();
        change_query(&mut host, &mut editor, token, "a", Duration::ZERO);
        let [Call::PickerSourceStop(_), Call::ScheduleTimer { ms, .. }] = editor.calls.as_slice()
        else {
            panic!("a stop and a timer: {:?}", editor.calls);
        };
        assert_eq!(*ms, delay, "{keyword}");
    }
}

#[test]
fn a_source_that_raises_empties_the_rows_and_raises() {
    let (mut host, mut editor) = opened();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(define t (picker-show-live! (open-pane) {KEYMAP}
                           #:source (lambda (token query) (error "source failed" query))))"#
        ),
    );
    let token = token_of(&mut host, "t");
    editor.calls.clear();
    let ran = change_query(
        &mut host,
        &mut editor,
        token,
        "q",
        Duration::from_millis(150),
    );
    let [Err(Halted::Error(report))] = ran.as_slice() else {
        panic!("the source raises: {ran:?}");
    };
    assert_eq!(report.lines().next(), Some(r#"source failed "q""#));
    assert_eq!(
        editor.calls[2..],
        [Call::PickerFeed {
            token,
            items: Vec::new(),
            replace: true,
        }]
    );
}

#[test]
fn a_live_picker_without_a_source_or_with_one_it_cannot_call_is_refused() {
    let (mut host, mut editor) = opened();
    let missing = refusal_on(
        &mut host,
        &mut editor,
        &format!("(picker-show-live! (open-pane) {KEYMAP})"),
    );
    assert!(missing.starts_with("missing keyword argument"), "{missing}");
    assert!(missing.contains("#:source"), "{missing}");
    for (keywords, expected) in [
        (
            "#:source (lambda (token) token)",
            "picker-show-live!: #:source must be a procedure of two arguments (the picker token and the query)",
        ),
        (
            "#:source 5",
            "picker-show-live!: #:source must be a procedure of two arguments (the picker token and the query)",
        ),
        (
            "#:source (lambda (t q) q) #:debounce-ms -1",
            "picker-show-live!: #:debounce-ms must be a non-negative integer",
        ),
        (
            "#:source (lambda (t q) q) #:debounce-ms 1.5",
            "picker-show-live!: #:debounce-ms must be a non-negative integer",
        ),
        (
            "#:source (lambda (t q) q) #:debounce-ms 'soon",
            "picker-show-live!: #:debounce-ms must be a non-negative integer",
        ),
    ] {
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("(picker-show-live! (open-pane) {KEYMAP} {keywords})")
            ),
            expected,
            "{keywords}"
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn a_command_source_spawns_the_argv_or_clears_the_rows_for_none() {
    let (mut host, mut editor) = opened();
    let cwd = editor.cwd().to_path_buf();
    run_on(
        &mut host,
        &mut editor,
        r#"(define plain (picker-command-source
                           (lambda (q) (if (equal? q "") #f (list "rg" "--files" q)))))
           (define styled (picker-command-source (lambda (q) (list "fd" q))
                                                 #:cwd "sub" #:nul #t #:ok-exit-codes '(0 1)))
           (plain 7 "")
           (plain 7 "x")
           (styled 8 "y")"#,
    );
    assert_eq!(
        editor.calls[..2],
        [
            Call::PickerFeed {
                token: HostToken::from_script(7),
                items: Vec::new(),
                replace: true,
            },
            Call::PickerSourceSpawn {
                token: HostToken::from_script(7),
                cmd: "rg".to_owned(),
                args: vec!["--files".to_owned(), "x".to_owned()],
                cwd: cwd.clone(),
                nul: false,
                ok_exit_codes: vec![0],
            },
        ]
    );
    assert_eq!(
        editor.calls[2],
        Call::PickerSourceSpawn {
            token: HostToken::from_script(8),
            cmd: "fd".to_owned(),
            args: vec!["y".to_owned()],
            cwd: cwd.join("sub"),
            nul: true,
            ok_exit_codes: vec![0, 1],
        }
    );
}

#[test]
fn a_command_source_refuses_an_argv_function_and_an_argv_it_cannot_call() {
    let (mut host, mut editor) = opened();
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(picker-command-source (lambda (a b) a))"
        ),
        "picker-command-source: argv-for must be a procedure of one argument (the query)"
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(picker-command-source 5)"),
        "picker-command-source: argv-for must be a procedure of one argument (the query)"
    );
    for argv in ["5", "'()", "'(1 2)", "\"rg\""] {
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("((picker-command-source (lambda (q) {argv})) 1 \"x\")")
            ),
            "picker-command-source: argv-for must return #f or a non-empty list of strings (argv)",
            "{argv}"
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn an_opener_refuses_a_pane_that_is_not_the_focused_one() {
    let (mut host, mut editor) = opened();
    let other = editor.first_buffer();
    editor.open_pane(other);
    run_on(&mut host, &mut editor, "(define other (cadr (panes)))");
    for call in [
        r#"(prompt-show! other "l" (lambda (text) text))"#,
        r#"(popup-show! other "x")"#,
        r#"(menu-show! other (list (cons "a" 1)) (lambda (item token) item))"#,
        r#"(drawer-show-list! other (list (cons "a" 1)) (lambda (item index) item))"#,
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, call),
            "the pane is not focused",
            "{call}"
        );
    }
    assert!(editor.calls.is_empty());
}
