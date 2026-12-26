use super::*;
use termina::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyEventState, MediaKeyCode, ModifierKeyCode, Modifiers,
};

// ── Canonical form ────────────────────────────────────────────────────────────

fn parts(code: KeyCode, modifiers: Modifiers) -> (KeyCode, Modifiers) {
    let key = CanonicalKey::new(code, modifiers);
    (key.code, key.modifiers)
}

fn canonical_char(c: char, modifiers: Modifiers) -> (KeyCode, Modifiers) {
    parts(KeyCode::Char(c), modifiers)
}

#[test]
fn a_character_with_shift_alone_loses_the_shift() {
    for c in ['G', 'É', 'Д', 'é', 'ß', ':', '1', '°', '中'] {
        assert_eq!(
            canonical_char(c, Modifiers::SHIFT),
            (KeyCode::Char(c), Modifiers::NONE),
            "{c}"
        );
    }
}

#[test]
fn an_ascii_letter_with_shift_is_its_uppercase() {
    for others in [Modifiers::NONE, Modifiers::CONTROL, Modifiers::ALT] {
        for c in ['g', 'G'] {
            assert_eq!(
                canonical_char(c, others | Modifiers::SHIFT),
                (KeyCode::Char('G'), others),
                "{c} {others:?}"
            );
        }
    }
}

/// Another modifier leaves a character that may be unshifted its SHIFT.
#[test]
fn a_chord_keeps_the_shift_its_character_does_not_tell() {
    let chord = Modifiers::CONTROL | Modifiers::SHIFT;
    for c in ['1', ';', 'è'] {
        assert_eq!(canonical_char(c, chord), (KeyCode::Char(c), chord), "{c}");
    }
    assert_eq!(
        canonical_char('È', chord),
        (KeyCode::Char('È'), Modifiers::CONTROL)
    );
}

#[test]
fn shift_space_keeps_its_shift() {
    assert_eq!(
        canonical_char(' ', Modifiers::SHIFT),
        (KeyCode::Char(' '), Modifiers::SHIFT)
    );
}

#[test]
fn back_tab_gains_shift() {
    assert_eq!(
        parts(KeyCode::BackTab, Modifiers::NONE),
        (KeyCode::BackTab, Modifiers::SHIFT)
    );
}

#[test]
fn shift_tab_becomes_back_tab() {
    let chord = Modifiers::SHIFT | Modifiers::CONTROL;
    assert_eq!(parts(KeyCode::Tab, chord), (KeyCode::BackTab, chord));
}

#[test]
fn lock_bits_are_cleared() {
    assert_eq!(
        canonical_char('h', Modifiers::CAPS_LOCK | Modifiers::NUM_LOCK),
        (KeyCode::Char('h'), Modifiers::NONE)
    );
}

#[test]
fn a_repeat_is_the_same_key_as_a_press() {
    let press = KeyEvent::from(KeyCode::Char('j'));
    let repeat = KeyEvent {
        kind: KeyEventKind::Repeat,
        ..press
    };
    let j = Some(CanonicalKey::from(KeyCode::Char('j')));
    assert_eq!(CanonicalKey::pressed(press), j);
    assert_eq!(CanonicalKey::pressed(repeat), j);
}

#[test]
fn the_protocol_state_tells_no_keys_apart() {
    let plain = KeyEvent::from(KeyCode::Char('h'));
    let keypad = KeyEvent {
        state: KeyEventState::KEYPAD | KeyEventState::CAPS_LOCK,
        ..plain
    };
    assert_eq!(
        CanonicalKey::pressed(keypad),
        Some(CanonicalKey::from(KeyCode::Char('h')))
    );
}

#[test]
fn canonical_form_is_idempotent() {
    let (code, modifiers) = canonical_char('g', Modifiers::SHIFT);
    assert_eq!(parts(code, modifiers), (code, modifiers));
}

// ── CanonicalKey Hash/Eq ─────────────────────────────────────────────────

#[test]
fn equal_canonical_keys_hash_equally() {
    // Two reports of one key are the same `CanonicalKey`, and hash equally.
    let a = CanonicalKey::new(KeyCode::Char('G'), Modifiers::NONE);
    let b = CanonicalKey::new(KeyCode::Char('G'), Modifiers::SHIFT);
    assert_eq!(a, b);

    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher_a = DefaultHasher::new();
    a.hash(&mut hasher_a);
    let mut hasher_b = DefaultHasher::new();
    b.hash(&mut hasher_b);
    assert_eq!(hasher_a.finish(), hasher_b.finish());
}

/// Two keys share a name in the key-hint box if and only if a binding lookup
/// takes them for the same key.
#[test]
fn key_names_tell_binding_identities_apart() {
    let codes = [
        KeyCode::Char('a'),
        KeyCode::Char('g'),
        KeyCode::Char('G'),
        KeyCode::Char('é'),
        KeyCode::Char('É'),
        KeyCode::Char('<'),
        KeyCode::Char('>'),
        KeyCode::Char(':'),
        KeyCode::Char('-'),
        KeyCode::Char(' '),
        KeyCode::Char('1'),
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::Enter,
        KeyCode::Escape,
        KeyCode::Backspace,
        KeyCode::Delete,
        KeyCode::Insert,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Function(1),
        KeyCode::Function(12),
        KeyCode::Function(13),
        KeyCode::Menu,
    ];
    let modifier_sets = [
        Modifiers::NONE,
        Modifiers::SHIFT,
        Modifiers::CONTROL,
        Modifiers::ALT,
        Modifiers::CONTROL | Modifiers::SHIFT,
        Modifiers::CONTROL | Modifiers::ALT,
        Modifiers::SUPER,
    ];
    let keys: Vec<((KeyCode, Modifiers), CanonicalKey, String)> = codes
        .iter()
        .flat_map(|&code| {
            modifier_sets.iter().map(move |&modifiers| {
                let identity = CanonicalKey::new(code, modifiers);
                ((code, modifiers), identity, crate::keys::key_name(identity))
            })
        })
        .collect();
    for (raw_a, identity_a, name_a) in &keys {
        for (raw_b, identity_b, name_b) in &keys {
            assert_eq!(
                identity_a == identity_b,
                name_a == name_b,
                "{raw_a:?} is named {name_a:?} and {raw_b:?} is named {name_b:?}"
            );
        }
    }
}

/// Which `KeyCode` variant `code` is. A variant termina adds fails to
/// compile here, so [`every_key_reads_back_from_its_stream_text`] cannot
/// skip it.
fn key_code_variant(code: KeyCode) -> usize {
    match code {
        KeyCode::Char(_) => 0,
        KeyCode::Enter => 1,
        KeyCode::Backspace => 2,
        KeyCode::Tab => 3,
        KeyCode::Escape => 4,
        KeyCode::Left => 5,
        KeyCode::Right => 6,
        KeyCode::Up => 7,
        KeyCode::Down => 8,
        KeyCode::Home => 9,
        KeyCode::End => 10,
        KeyCode::BackTab => 11,
        KeyCode::PageUp => 12,
        KeyCode::PageDown => 13,
        KeyCode::Insert => 14,
        KeyCode::Delete => 15,
        KeyCode::KeypadBegin => 16,
        KeyCode::CapsLock => 17,
        KeyCode::ScrollLock => 18,
        KeyCode::NumLock => 19,
        KeyCode::PrintScreen => 20,
        KeyCode::Pause => 21,
        KeyCode::Menu => 22,
        KeyCode::Null => 23,
        KeyCode::Function(_) => 24,
        KeyCode::Modifier(m) => 25 + modifier_key_variant(m),
        KeyCode::Media(m) => 25 + MODIFIER_KEYS + media_key_variant(m),
    }
}

const MODIFIER_KEYS: usize = 14;
const MEDIA_KEYS: usize = 13;

fn modifier_key_variant(m: ModifierKeyCode) -> usize {
    use ModifierKeyCode as M;
    match m {
        M::LeftShift => 0,
        M::LeftControl => 1,
        M::LeftAlt => 2,
        M::LeftSuper => 3,
        M::LeftHyper => 4,
        M::LeftMeta => 5,
        M::RightShift => 6,
        M::RightControl => 7,
        M::RightAlt => 8,
        M::RightSuper => 9,
        M::RightHyper => 10,
        M::RightMeta => 11,
        M::IsoLevel3Shift => 12,
        M::IsoLevel5Shift => 13,
    }
}

fn media_key_variant(m: MediaKeyCode) -> usize {
    use MediaKeyCode as M;
    match m {
        M::Play => 0,
        M::Pause => 1,
        M::PlayPause => 2,
        M::Reverse => 3,
        M::Stop => 4,
        M::FastForward => 5,
        M::Rewind => 6,
        M::TrackNext => 7,
        M::TrackPrevious => 8,
        M::Record => 9,
        M::LowerVolume => 10,
        M::RaiseVolume => 11,
        M::MuteVolume => 12,
    }
}

/// One code of every variant, every modifier and media key, and the
/// characters whose spelling needs care.
fn every_key_code() -> Vec<KeyCode> {
    use MediaKeyCode as Media;
    use ModifierKeyCode as Modifier;
    let chars = [
        'a', 'z', 'A', 'G', '<', '>', ' ', '-', ':', '|', '1', 'é', 'É', 'ß', '中', '🦀',
    ];
    let named = [
        KeyCode::Enter,
        KeyCode::Backspace,
        KeyCode::Tab,
        KeyCode::Escape,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::BackTab,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Insert,
        KeyCode::Delete,
        KeyCode::KeypadBegin,
        KeyCode::CapsLock,
        KeyCode::ScrollLock,
        KeyCode::NumLock,
        KeyCode::PrintScreen,
        KeyCode::Pause,
        KeyCode::Menu,
        KeyCode::Null,
    ];
    let modifiers = [
        Modifier::LeftShift,
        Modifier::LeftControl,
        Modifier::LeftAlt,
        Modifier::LeftSuper,
        Modifier::LeftHyper,
        Modifier::LeftMeta,
        Modifier::RightShift,
        Modifier::RightControl,
        Modifier::RightAlt,
        Modifier::RightSuper,
        Modifier::RightHyper,
        Modifier::RightMeta,
        Modifier::IsoLevel3Shift,
        Modifier::IsoLevel5Shift,
    ];
    let media = [
        Media::Play,
        Media::Pause,
        Media::PlayPause,
        Media::Reverse,
        Media::Stop,
        Media::FastForward,
        Media::Rewind,
        Media::TrackNext,
        Media::TrackPrevious,
        Media::Record,
        Media::LowerVolume,
        Media::RaiseVolume,
        Media::MuteVolume,
    ];
    chars
        .map(KeyCode::Char)
        .into_iter()
        .chain(named)
        .chain([0, 1, 12, 13, 35, u8::MAX].map(KeyCode::Function))
        .chain(modifiers.map(KeyCode::Modifier))
        .chain(media.map(KeyCode::Media))
        .collect()
}

/// Every key a terminal can deliver, with any modifiers, kind and state,
/// reads back from its stream text as a key a binding lookup takes for the
/// same key, and the text holds no control character.
#[test]
fn every_key_reads_back_from_its_stream_text() {
    let codes = every_key_code();
    let covered: std::collections::HashSet<usize> =
        codes.iter().copied().map(key_code_variant).collect();
    assert_eq!(covered.len(), 25 + MODIFIER_KEYS + MEDIA_KEYS);

    let states = [
        KeyEventState::NONE,
        KeyEventState::KEYPAD,
        KeyEventState::CAPS_LOCK | KeyEventState::NUM_LOCK,
    ];
    let mut every = Vec::new();
    for &code in &codes {
        for bits in 0..=u8::MAX {
            for kind in [
                KeyEventKind::Press,
                KeyEventKind::Release,
                KeyEventKind::Repeat,
            ] {
                for state in states {
                    let pressed = CanonicalKey::pressed(KeyEvent {
                        code,
                        kind,
                        modifiers: Modifiers::from_bits_retain(bits),
                        state,
                    });
                    assert_eq!(pressed.is_none(), kind == KeyEventKind::Release);
                    let Some(key) = pressed else { continue };
                    let text = crate::keys::key_stream_text(&[key]);
                    assert!(!text.chars().any(char::is_control), "{key:?}: {text:?}");
                    let read = crate::keys::parse_key_stream(&text)
                        .unwrap_or_else(|e| panic!("{key:?}: {text:?}: {e}"));
                    assert_eq!(read, [key], "{key:?}: {text:?}");
                    every.push(key);
                }
            }
        }
    }
    for n in 0..=u8::MAX {
        let key = CanonicalKey::from(KeyCode::Function(n));
        let read = crate::keys::parse_key_stream(&crate::keys::key_stream_text(&[key]));
        assert_eq!(read, Ok(vec![key]));
    }

    let text = crate::keys::key_stream_text(&every);
    let read = crate::keys::parse_key_stream(&text).expect("the whole sequence reads back");
    assert!(read == every);
}
