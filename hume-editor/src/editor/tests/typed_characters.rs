//! A key that types a character stands for that character wherever a key is
//! read, on every keyboard layout and however the terminal reports it.
//!
//! The reports are the bytes terminals send, decoded by the parser the
//! editor reads them with. A terminal sends the character as text, or, as
//! WezTerm does with Shift held, the key's code, the character Shift makes of
//! it when the terminal knows it, and the modifiers.

use pretty_assertions::assert_eq;
use termina::Parser;

use super::*;

/// Each character with the reports of the key press that types it.
const TYPED: &[(char, &[&str])] = &[
    // Shift-a. A terminal with no alternate keys sends the last one.
    ('A', &["A", "\x1b[97:65;2u", "\x1b[65;2u", "\x1b[97;2u"]),
    ('a', &["a", "\x1b[97u", "\x1b[97;129u"]),
    // A key of its own on a French or Spanish keyboard; Shift-è on an
    // Italian one, where the character is not the uppercase of the key's.
    ('é', &["é", "\x1b[233u", "\x1b[232:233;2u", "\x1b[233;2u"]),
    ('ç', &["ç", "\x1b[242:231;2u", "\x1b[231;2u"]),
    ('°', &["°", "\x1b[224:176;2u", "\x1b[176;2u"]),
    // Shift-ö on a German keyboard, and letters of other scripts.
    ('Ö', &["Ö", "\x1b[246:214;2u", "\x1b[214;2u"]),
    ('È', &["È", "\x1b[232:200;2u", "\x1b[200;2u"]),
    ('Д', &["Д", "\x1b[1076:1044;2u", "\x1b[1044;2u"]),
    ('д', &["д", "\x1b[1076u"]),
    ('ß', &["ß", "\x1b[223u"]),
    // Punctuation, shifted on some layouts and not on others.
    (':', &[":", "\x1b[59:58;2u", "\x1b[46:58;2u", "\x1b[58;2u"]),
    ('?', &["?", "\x1b[47:63;2u", "\x1b[223:63;2u", "\x1b[63;2u"]),
    ('$', &["$", "\x1b[52:36;2u", "\x1b[36;2u"]),
    // AltGr characters arrive as text.
    ('@', &["@", "\x1b[64;2u"]),
    ('€', &["€", "\x1b[8364;2u"]),
    ('中', &["中"]),
    // Digits are shifted on a French keyboard.
    ('4', &["4", "\x1b[39:52;2u", "\x1b[52;2u"]),
];

/// Feeds `bytes` as the terminal's input.
fn receive(ed: &mut Editor, bytes: &str) {
    let mut parser = Parser::default();
    parser.parse(bytes.as_bytes(), false);
    while let Some(event) = parser.pop() {
        ed.dispatch_terminal_event(event);
    }
    ed.settle();
}

/// Runs `check` with each character of [`TYPED`], a report of it, and a name
/// for the pair.
fn each_report(check: impl Fn(char, &str, &str)) {
    for &(ch, reports) in TYPED {
        for report in reports {
            check(ch, report, &format!("{ch} as {report:?}"));
        }
    }
}

#[test]
fn insert_mode_types_it_and_repeats_it() {
    each_report(|ch, report, name| {
        let mut ed = editor_from("-[x]>\n");
        for bytes in ["i", report, "\x1b", "."] {
            receive(&mut ed, bytes);
        }
        let text = ed.doc().text().to_string();
        assert_eq!(text, format!("{ch}{ch}x\n"), "{name}");
    });
}

#[test]
fn insert_mode_pairs_a_shifted_bracket() {
    for report in ["{", "\x1b[91:123;2u", "\x1b[123;2u"] {
        let mut ed = editor_from("-[\n]>");
        receive(&mut ed, "i");
        receive(&mut ed, report);
        assert_eq!(ed.doc().text().to_string(), "{}\n", "{report:?}");
    }
}

#[test]
fn replace_and_find_take_it() {
    each_report(|ch, report, name| {
        let mut ed = editor_from("-[x]>\n");
        receive(&mut ed, "r");
        receive(&mut ed, report);
        assert_eq!(ed.doc().text().to_string(), format!("{ch}\n"), "{name}");

        let mut ed = editor_from(&format!("-[x]>xx{ch}x\n"));
        receive(&mut ed, "f");
        receive(&mut ed, report);
        let found = editor_from(&format!("-[x]>xx{ch}x\n"))
            .doc()
            .text()
            .to_string();
        assert_eq!(
            state(&ed),
            found.replacen(&format!("{ch}"), &format!("-[{ch}]>"), 1),
            "{name}"
        );
    });
}

#[test]
fn every_prompt_types_it() {
    each_report(|ch, report, name| {
        for prompt in [":", "/", "?", "s"] {
            let mut ed = editor_from("-[x]>\n");
            receive(&mut ed, prompt);
            receive(&mut ed, report);
            let minibuf = ed.state.minibuf().expect("the prompt is open");
            assert_eq!(minibuf.line().text(), ch.to_string(), "{prompt} {name}");
        }
    });
}

#[test]
fn a_picker_query_types_it() {
    each_report(|ch, report, name| {
        let mut ed = editor_from("-[x]>\n");
        open_test_picker(&mut ed, &["one"]);
        receive(&mut ed, report);
        let picker = ed.state.input.picker().expect("the picker is open");
        assert_eq!(picker.query(), ch.to_string(), "{name}");
    });
}

#[test]
fn a_picker_binding_runs_on_it() {
    each_report(|ch, report, name| {
        let mut ed = editor_from("-[x]>\n");
        let binding = hume_scripting::host::PickerBinding {
            spec: ch.to_string(),
            key: key(ch).into(),
            binding: hume_scripting::host::PickerProc::OnItem(hume_scripting::Callback::for_test(
                marker("bound"),
            )),
        };
        open_test_session(&mut ed, &["one"], vec![binding], Default::default());
        receive(&mut ed, report);
        let picker = ed.state.input.picker().expect("the picker is open");
        assert_eq!(picker.query(), "", "{name}");
    });
}

#[test]
fn a_binding_of_every_mode_runs_on_it() {
    // The keys that enter the mode, and the mode `bind-key!` names.
    for (enter, mode) in [
        ("", "normal"),
        ("e", "extend"),
        ("i", "insert"),
        (":", "command"),
    ] {
        each_report(|ch, report, name| {
            // A digit in Normal and Extend mode is a count.
            if ch.is_ascii_digit() && matches!(mode, "normal" | "extend") {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let mut ed = editor_from("-[x]>\n");
            receive(&mut ed, enter);
            let source = format!(
                r#"(define-command! "probe" "" (lambda (pane) (log! 'warning "probe ran")))
                   (bind-key! '{mode} "{ch}" "probe")"#
            );
            run(&mut ed, tmp.path(), &source);
            receive(&mut ed, report);
            assert_eq!(
                log_at(&ed, Severity::Warning),
                ["probe ran"],
                "{mode} {name}"
            );
        });
    }
}

#[test]
fn a_macro_records_it_as_itself_and_replays_it() {
    each_report(|ch, report, name| {
        let mut ed = editor_from("-[x]>\n");
        for bytes in ["Q", "3", "i", report, "\x1b", "Q"] {
            receive(&mut ed, bytes);
        }
        assert_eq!(reg(&ed, '3'), [format!("i{ch}<esc>")], "{name}");
        ed.feed_keys([key('q'), key('3')]);
        let text = ed.doc().text().to_string();
        assert_eq!(text, format!("{ch}{ch}x\n"), "{name}");
    });
}

/// The digits of a French keyboard, typed with Shift, name counts and
/// registers.
#[test]
fn a_shifted_digit_counts_and_names_a_register() {
    let digits = TYPED.iter().find(|(ch, _)| *ch == '4').unwrap().1;
    for report in digits {
        let mut ed = editor_from("-[a]>bcdefg\n");
        receive(&mut ed, report);
        receive(&mut ed, "l");
        assert_eq!(state(&ed), "abcd-[e]>fg\n", "{report:?}");

        let mut ed = editor_from("-[a]>b\n");
        for bytes in ["\"", report, "y"] {
            receive(&mut ed, bytes);
        }
        assert_eq!(reg(&ed, '4'), ["a"], "{report:?}");
    }
}

/// Key releases, reported by a terminal with the kitty protocol, type
/// nothing.
#[test]
fn a_release_types_nothing() {
    let mut ed = editor_from("-[x]>\n");
    for bytes in ["i", "\x1b[232:233;2:3u", "\x1b[97;1:3u"] {
        receive(&mut ed, bytes);
    }
    assert_eq!(ed.doc().text().to_string(), "x\n");
}

/// A character typed with Ctrl, Alt or Super held is a chord, not text.
#[test]
fn a_chord_types_nothing() {
    for bytes in [
        "\x1b[233;5u",
        "\x1b[233;3u",
        "\x1b[233;9u",
        "\x1b[232:233;6u",
    ] {
        let mut ed = editor_from("-[x]>\n");
        receive(&mut ed, "i");
        receive(&mut ed, bytes);
        assert_eq!(ed.doc().text().to_string(), "x\n", "{bytes:?}");
    }
}
