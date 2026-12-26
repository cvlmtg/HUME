use super::*;
use termina::event::{MediaKeyCode, ModifierKeyCode};

fn parse(s: &str) -> Result<Vec<CanonicalKey>, String> {
    parse_key_sequence(s)
}

fn stream(s: &str) -> Result<Vec<CanonicalKey>, String> {
    parse_key_stream(s)
}

fn key(code: KeyCode) -> CanonicalKey {
    KeyEvent::new(code, Modifiers::NONE).into()
}
fn ctrl(code: KeyCode) -> CanonicalKey {
    KeyEvent::new(code, Modifiers::CONTROL).into()
}
fn shift(code: KeyCode) -> CanonicalKey {
    KeyEvent::new(code, Modifiers::SHIFT).into()
}
fn alt(code: KeyCode) -> CanonicalKey {
    KeyEvent::new(code, Modifiers::ALT).into()
}

#[test]
fn single_char() {
    assert_eq!(parse("f").unwrap(), vec![key(KeyCode::Char('f'))]);
    assert_eq!(parse("g").unwrap(), vec![key(KeyCode::Char('g'))]);
}

#[test]
fn uppercase_char_preserved() {
    assert_eq!(parse("G").unwrap(), vec![key(KeyCode::Char('G'))]);
}

#[test]
fn multi_key_sequence() {
    assert_eq!(
        parse("g h").unwrap(),
        vec![key(KeyCode::Char('g')), key(KeyCode::Char('h'))],
    );
}

#[test]
fn three_key_sequence() {
    assert_eq!(
        parse("m a w").unwrap(),
        vec![
            key(KeyCode::Char('m')),
            key(KeyCode::Char('a')),
            key(KeyCode::Char('w')),
        ],
    );
}

#[test]
fn named_key_esc() {
    assert_eq!(parse("esc").unwrap(), vec![key(KeyCode::Escape)]);
    assert_eq!(parse("escape").unwrap(), vec![key(KeyCode::Escape)]);
}

#[test]
fn named_key_enter() {
    assert_eq!(parse("enter").unwrap(), vec![key(KeyCode::Enter)]);
    assert_eq!(parse("cr").unwrap(), vec![key(KeyCode::Enter)]);
}

#[test]
fn named_key_space() {
    assert_eq!(parse("space").unwrap(), vec![key(KeyCode::Char(' '))]);
}

#[test]
fn named_key_backspace() {
    assert_eq!(parse("backspace").unwrap(), vec![key(KeyCode::Backspace)]);
    assert_eq!(parse("bs").unwrap(), vec![key(KeyCode::Backspace)]);
}

#[test]
fn named_key_arrows() {
    assert_eq!(parse("up").unwrap(), vec![key(KeyCode::Up)]);
    assert_eq!(parse("down").unwrap(), vec![key(KeyCode::Down)]);
    assert_eq!(parse("left").unwrap(), vec![key(KeyCode::Left)]);
    assert_eq!(parse("right").unwrap(), vec![key(KeyCode::Right)]);
}

#[test]
fn function_keys() {
    assert_eq!(parse("f1").unwrap(), vec![key(KeyCode::Function(1))]);
    assert_eq!(parse("f12").unwrap(), vec![key(KeyCode::Function(12))]);
}

#[test]
fn function_keys_take_every_number_a_terminal_can_send() {
    for n in [0, 13, 35, u8::MAX] {
        assert_eq!(
            parse(&format!("f{n}")).unwrap(),
            vec![key(KeyCode::Function(n))]
        );
    }
    for spec in ["f256", "f+5", "f-0"] {
        assert!(parse(spec).is_err(), "{spec}");
    }
}

#[test]
fn super_hyper_and_meta_are_modifiers() {
    assert_eq!(
        parse("super-hyper-meta-x").unwrap(),
        vec![
            KeyEvent::new(
                KeyCode::Char('x'),
                Modifiers::SUPER | Modifiers::HYPER | Modifiers::META
            )
            .into()
        ]
    );
}

#[test]
fn lock_media_and_modifier_keys_have_names() {
    assert_eq!(
        parse("capslock mediaplaypause raisevolume leftshift isolevel5shift").unwrap(),
        vec![
            key(KeyCode::CapsLock),
            key(KeyCode::Media(MediaKeyCode::PlayPause)),
            key(KeyCode::Media(MediaKeyCode::RaiseVolume)),
            key(KeyCode::Modifier(ModifierKeyCode::LeftShift)),
            key(KeyCode::Modifier(ModifierKeyCode::IsoLevel5Shift)),
        ]
    );
}

#[test]
fn ctrl_modifier() {
    assert_eq!(parse("ctrl-x").unwrap(), vec![ctrl(KeyCode::Char('x'))]);
    assert_eq!(parse("ctrl-d").unwrap(), vec![ctrl(KeyCode::Char('d'))]);
}

#[test]
fn shift_modifier() {
    assert_eq!(parse("shift-k").unwrap(), vec![key(KeyCode::Char('K'))]);
    assert_eq!(parse("shift-É").unwrap(), vec![key(KeyCode::Char('É'))]);
    assert_eq!(
        parse("shift-space").unwrap(),
        vec![shift(KeyCode::Char(' '))]
    );
}

/// What Shift makes of these keys depends on the keyboard layout, so the
/// spec must name the character itself. With another modifier the key is a
/// chord of its own.
#[test]
fn shift_on_a_character_only_the_layout_can_shift_is_refused() {
    for spec in ["shift-1", "shift-;", "shift-è", "s-lt", "g shift-ß"] {
        let error = parse(spec).unwrap_err();
        assert!(error.contains("write the character"), "{spec}: {error}");
    }
    let chord = KeyEvent::new(KeyCode::Char('1'), Modifiers::CONTROL | Modifiers::SHIFT);
    assert_eq!(parse("ctrl-shift-1").unwrap(), vec![chord.into()]);
}

#[test]
fn alt_modifier() {
    assert_eq!(parse("alt-b").unwrap(), vec![alt(KeyCode::Char('b'))]);
}

#[test]
fn short_modifiers_in_key_sequence() {
    assert_eq!(parse("c-x").unwrap(), vec![ctrl(KeyCode::Char('x'))]);
    assert_eq!(parse("a-b").unwrap(), vec![alt(KeyCode::Char('b'))]);
    assert_eq!(parse("s-tab").unwrap(), vec![shift(KeyCode::BackTab)]);
}

#[test]
fn mixed_long_and_short_modifiers() {
    let expected = vec![ctrl(KeyCode::Char('K'))];
    assert_eq!(parse("c-shift-k").unwrap(), expected);
}

#[test]
fn ctrl_shift_combo() {
    let expected = vec![ctrl(KeyCode::Char('K'))];
    assert_eq!(parse("ctrl-shift-k").unwrap(), expected);
}

#[test]
fn shift_tab_normalises_to_backtab() {
    assert_eq!(parse("shift-tab").unwrap(), vec![shift(KeyCode::BackTab)],);
}

#[test]
fn angle_brackets_are_plain_chars() {
    // < and > are just characters; no special quoting needed.
    assert_eq!(parse("<").unwrap(), vec![key(KeyCode::Char('<'))]);
    assert_eq!(parse(">").unwrap(), vec![key(KeyCode::Char('>'))]);
}

#[test]
fn mixed_named_and_char_sequence() {
    assert_eq!(
        parse("g esc").unwrap(),
        vec![key(KeyCode::Char('g')), key(KeyCode::Escape)],
    );
}

#[test]
fn unknown_key_errors() {
    assert!(parse("boguskey").is_err());
}

#[test]
fn bare_modifier_prefix_errors() {
    assert!(parse("ctrl-").is_err());
    assert!(parse("shift-").is_err());
}

#[test]
fn empty_sequence_errors() {
    assert!(parse("").is_err());
    assert!(parse("   ").is_err());
}

#[test]
fn ret_alias() {
    assert_eq!(parse("ret").unwrap(), vec![key(KeyCode::Enter)]);
}

#[test]
fn lt_alias() {
    assert_eq!(parse("lt").unwrap(), vec![key(KeyCode::Char('<'))]);
}

// ── parse_key_stream tests ────────────────────────────────────────────────

#[test]
fn stream_single_char() {
    assert_eq!(stream("i").unwrap(), vec![key(KeyCode::Char('i'))]);
}

#[test]
fn stream_multi_char() {
    assert_eq!(
        stream("wbc").unwrap(),
        vec![
            key(KeyCode::Char('w')),
            key(KeyCode::Char('b')),
            key(KeyCode::Char('c')),
        ],
    );
}

#[test]
fn stream_named_key_in_brackets() {
    assert_eq!(
        stream("a<esc>b").unwrap(),
        vec![
            key(KeyCode::Char('a')),
            key(KeyCode::Escape),
            key(KeyCode::Char('b')),
        ],
    );
}

#[test]
fn stream_ret_alias_in_brackets() {
    assert_eq!(stream("<ret>").unwrap(), vec![key(KeyCode::Enter)]);
    assert_eq!(stream("<enter>").unwrap(), vec![key(KeyCode::Enter)]);
}

#[test]
fn stream_lt_escape() {
    assert_eq!(stream("<lt>").unwrap(), vec![key(KeyCode::Char('<'))]);
}

#[test]
fn stream_space_is_literal() {
    // Space in a stream is Char(' '), unlike parse_key_sequence where it separates tokens.
    assert_eq!(
        stream("a b").unwrap(),
        vec![
            key(KeyCode::Char('a')),
            key(KeyCode::Char(' ')),
            key(KeyCode::Char('b')),
        ],
    );
}

#[test]
fn stream_short_ctrl_modifier() {
    assert_eq!(stream("<c-a>").unwrap(), vec![ctrl(KeyCode::Char('a'))]);
    assert_eq!(stream("<c-x>").unwrap(), vec![ctrl(KeyCode::Char('x'))]);
}

#[test]
fn stream_short_alt_modifier() {
    assert_eq!(stream("<a-b>").unwrap(), vec![alt(KeyCode::Char('b'))]);
}

#[test]
fn stream_short_shift_modifier() {
    assert_eq!(stream("<s-tab>").unwrap(), vec![shift(KeyCode::BackTab)]);
}

#[test]
fn stream_long_modifier_still_works() {
    assert_eq!(stream("<ctrl-x>").unwrap(), vec![ctrl(KeyCode::Char('x'))]);
    assert_eq!(stream("<alt-b>").unwrap(), vec![alt(KeyCode::Char('b'))]);
}

#[test]
fn stream_uppercase_literal_char() {
    assert_eq!(stream("G").unwrap(), vec![key(KeyCode::Char('G'))]);
}

#[test]
fn stream_uppercase_in_brackets() {
    // <c-X> → Ctrl-X (uppercase preserved in key name).
    assert_eq!(stream("<c-X>").unwrap(), vec![ctrl(KeyCode::Char('X'))]);
}

#[test]
fn stream_unclosed_bracket_errors() {
    assert!(stream("<esc").is_err());
    assert!(stream("a<b").is_err());
}

#[test]
fn stream_newline_and_tab_are_enter_and_tab() {
    assert_eq!(
        stream("a\nb\tc").unwrap(),
        vec![
            key(KeyCode::Char('a')),
            key(KeyCode::Enter),
            key(KeyCode::Char('b')),
            key(KeyCode::Tab),
            key(KeyCode::Char('c')),
        ],
    );
}

#[test]
fn stream_other_control_characters_are_errors() {
    for text in ["\u{1b}", "a\u{7}", "\r", "\u{7f}", "\u{85}"] {
        assert!(stream(text).is_err(), "{text:?}");
    }
}

/// `>` is the one key whose own name ends the brackets, so a modified `>`
/// is the brackets' modifiers and a second `>`.
#[test]
fn stream_modified_gt() {
    assert_eq!(stream("<ctrl->>").unwrap(), vec![ctrl(KeyCode::Char('>'))]);
    assert_eq!(
        stream("<a->>x").unwrap(),
        vec![alt(KeyCode::Char('>')), key(KeyCode::Char('x'))]
    );
    assert!(stream("<ctrl->").is_err());
    assert!(stream("<>>").is_err());
}

/// An error names the character it is at, counted from 1, not its byte.
#[test]
fn stream_errors_count_characters() {
    assert_eq!(
        stream("iéé\u{7}"),
        Err("control character U+0007 at character 4".to_owned())
    );
    assert_eq!(
        stream("éé<esc"),
        Err("unclosed '<' at character 3".to_owned())
    );
}

#[test]
fn stream_empty_is_ok() {
    assert_eq!(stream("").unwrap(), vec![]);
}

#[test]
fn a_single_key_is_the_one_chord_of_its_spec() {
    assert_eq!(single_key("ctrl-x", "key"), Ok(ctrl(KeyCode::Char('x'))));
}

#[test]
fn a_single_key_refuses_a_sequence_and_a_spec_that_does_not_parse_naming_the_argument() {
    for spec in ["g h", "ctrl-x ctrl-s"] {
        assert_eq!(
            single_key(spec, "key"),
            Err(format!(
                "key: key spec '{spec}' must name exactly one key, not a sequence"
            ))
        );
    }
    let unparsed = single_key("not-a-real-key", "key").unwrap_err();
    assert!(
        unparsed.starts_with("key: invalid key spec 'not-a-real-key': "),
        "{unparsed}"
    );
}

/// Every spelling here parses to a key whose name is that spelling, so the
/// name parses back to the same key.
const NAMED: &[&str] = &[
    "a",
    "G",
    "<",
    ">",
    "-",
    ":",
    "|",
    "é",
    "space",
    "tab",
    "shift-tab",
    "ret",
    "esc",
    "backspace",
    "del",
    "ins",
    "home",
    "end",
    "pageup",
    "pagedown",
    "up",
    "down",
    "left",
    "right",
    "f1",
    "f12",
    "f13",
    "f255",
    "keypadbegin",
    "capslock",
    "scrolllock",
    "numlock",
    "printscreen",
    "pause",
    "menu",
    "null",
    "mediaplay",
    "mediapause",
    "mediaplaypause",
    "mediareverse",
    "mediastop",
    "mediafastforward",
    "mediarewind",
    "mediatracknext",
    "mediatrackprevious",
    "mediarecord",
    "lowervolume",
    "raisevolume",
    "mutevolume",
    "leftshift",
    "leftcontrol",
    "leftalt",
    "leftsuper",
    "lefthyper",
    "leftmeta",
    "rightshift",
    "rightcontrol",
    "rightalt",
    "rightsuper",
    "righthyper",
    "rightmeta",
    "isolevel3shift",
    "isolevel5shift",
    "ctrl-a",
    "ctrl-X",
    "alt-x",
    "ctrl-alt-x",
    "shift-space",
    "ctrl-space",
    "ctrl--",
    "alt-<",
    "ctrl-ret",
    "super-x",
    "hyper-x",
    "meta-x",
    "ctrl-alt-shift-super-hyper-meta-capslock",
    "alt->",
    "shift-left",
    "ctrl-alt-shift-f5",
];

#[test]
fn key_name_parses_back_to_the_key() {
    for spelling in NAMED {
        let parsed = parse_single_key(spelling).unwrap();
        let name = key_name(parsed);
        assert_eq!(&name, spelling, "name of {parsed:?}");
        assert_eq!(
            parse_single_key(&name).unwrap(),
            parsed,
            "{name} parses back"
        );
    }
}

/// A key as the terminal reported it is named as the key a binding spells.
#[test]
fn key_name_drops_the_shift_a_character_tells_by_itself() {
    for ch in ['G', 'É', 'é', ':', '1'] {
        assert_eq!(key_name(shift(KeyCode::Char(ch))), ch.to_string());
    }
}

#[test]
fn key_name_spells_aliases_one_way() {
    let names: Vec<String> = ["enter", "cr", "escape", "lt", "delete", "c-s-k", "s-tab"]
        .iter()
        .map(|spelling| key_name(parse_single_key(spelling).unwrap()))
        .collect();
    insta::assert_snapshot!(names.join(" "), @"ret ret esc < del ctrl-K shift-tab");
}

/// A character with no modifier is itself, `<` aside; every other key is its
/// name in brackets, with the modifiers a binding reads.
#[test]
fn a_key_stream_spells_characters_as_themselves_and_other_keys_by_name() {
    let keys = [
        key(KeyCode::Char('i')),
        key(KeyCode::Char(' ')),
        key(KeyCode::Escape),
        ctrl(KeyCode::Char('a')),
        key(KeyCode::Char('<')),
        key(KeyCode::Char('>')),
        key(KeyCode::Enter),
        key(KeyCode::Tab),
        shift(KeyCode::Char('A')),
        shift(KeyCode::Char('É')),
        ctrl(KeyCode::Char('>')),
        alt(KeyCode::Char('<')),
        shift(KeyCode::BackTab),
        key(KeyCode::Function(13)),
        key(KeyCode::Char('é')),
        KeyEvent::new(KeyCode::Char('x'), Modifiers::CAPS_LOCK).into(),
        KeyEvent::new(KeyCode::Char('x'), Modifiers::META).into(),
    ];
    insta::assert_snapshot!(
        key_stream_text(&keys),
        @"i <esc><ctrl-a><lt>><ret><tab>AÉ<ctrl->><alt-<><shift-tab><f13>éx<meta-x>"
    );
}
