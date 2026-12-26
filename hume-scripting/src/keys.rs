//! Parse human-readable key-sequence strings into `Vec<CanonicalKey>`, for
//! `bind-key!` and the `:bind` typed command, and spell a key back
//! ([`key_name`]) for the editor to show.
//!
//! A key string is whitespace-separated tokens of the form
//! `[modifier-]* key_name`:
//! - Modifiers: `ctrl-`/`c-`, `shift-`/`s-`, `alt-`/`a-`, `super-`,
//!   `hyper-`, `meta-` (case-insensitive, any order).
//! - Named keys: [`NAMED_KEYS`], and `f0`–`f255`.
//! - Otherwise any single Unicode character (`f`, `G`, `<`).
//!
//! Every key a terminal can send has a name, so [`key_name`] spells any key
//! as a token that parses back to it.
//!
//! ```text
//! "ctrl-x"    -> [Char('x') | CONTROL]
//! "shift-tab" -> [BackTab | SHIFT]
//! "g h"       -> [Char('g'), Char('h')]
//! ```

use termina::event::{KeyCode, KeyEvent, MediaKeyCode, ModifierKeyCode, Modifiers};

pub use canonical::CanonicalKey;

mod canonical;

/// Parse a key-sequence string into a `Vec<CanonicalKey>`.
///
/// The string is a whitespace-separated list of key tokens, each
/// `[modifier-]* key_name` as the module doc describes.
///
/// Returns an error string if the sequence is empty or any token is
/// unrecognised.
pub(crate) fn parse_key_sequence(s: &str) -> Result<Vec<CanonicalKey>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("key sequence must not be empty".to_string());
    }
    s.split_whitespace().map(parse_single_key).collect()
}

/// Whether Ctrl is ignored on a key that follows `prefix` in a sequence, so
/// it can stay held after a prefix such as `Ctrl-p`. Each key of `prefix`
/// opens a group; one of them bound under Ctrl is enough.
pub fn ctrl_ignored_after(prefix: &[CanonicalKey]) -> bool {
    prefix
        .iter()
        .any(|key| key.modifiers().contains(Modifiers::CONTROL))
}

/// A key spec (`bind-key!`'s own syntax, decoded via [`parse_key_sequence`])
/// that must name exactly one chord, not a sequence. `ctx_name` names the
/// argument in the error. Shared by `insert-key!` (one key, no destination
/// for a sequence) and `picker-show!`/`picker-show-live!`'s keymap (one chord
/// dispatched at a time).
pub(crate) fn single_key(spec: &str, ctx_name: &str) -> Result<CanonicalKey, String> {
    let mut keys = parse_key_sequence(spec)
        .map_err(|e| format!("{ctx_name}: invalid key spec '{spec}': {e}"))?;
    if keys.len() != 1 {
        return Err(format!(
            "{ctx_name}: key spec '{spec}' must name exactly one key, not a sequence"
        ));
    }
    Ok(keys.remove(0))
}

/// Each modifier's spellings, matched case-insensitively. The first is the
/// one [`key_name`] shows, in the order [`key_name`] writes them; a short
/// golf form follows where one exists. No spelling starts with another
/// (`"ctrl-"` does not begin `"c-"`, nor `"super-"` `"s-"`), so match order
/// carries no meaning.
const MODIFIER_PREFIXES: &[(Modifiers, &[&str])] = &[
    (Modifiers::CONTROL, &["ctrl-", "c-"]),
    (Modifiers::ALT, &["alt-", "a-"]),
    (Modifiers::SHIFT, &["shift-", "s-"]),
    (Modifiers::SUPER, &["super-"]),
    (Modifiers::HYPER, &["hyper-"]),
    (Modifiers::META, &["meta-"]),
];

/// Each named key's spellings, matched case-insensitively. A key's first
/// spelling is the one [`key_name`] shows; `lt` names `<` for the golf form,
/// and [`key_name`] shows a character other than space as itself. A key
/// past the common ones is named after its termina variant, lowercased, with
/// `media` before a media key's name unless it is a volume key. Every
/// [`KeyCode`] but `Char`, `Function` and `BackTab` is here.
const NAMED_KEYS: &[(&str, KeyCode)] = &[
    ("space", KeyCode::Char(' ')),
    ("tab", KeyCode::Tab),
    ("ret", KeyCode::Enter),
    ("enter", KeyCode::Enter),
    ("return", KeyCode::Enter),
    ("cr", KeyCode::Enter),
    ("esc", KeyCode::Escape),
    ("escape", KeyCode::Escape),
    ("lt", KeyCode::Char('<')),
    ("backspace", KeyCode::Backspace),
    ("bs", KeyCode::Backspace),
    ("del", KeyCode::Delete),
    ("delete", KeyCode::Delete),
    ("ins", KeyCode::Insert),
    ("insert", KeyCode::Insert),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
    ("keypadbegin", KeyCode::KeypadBegin),
    ("capslock", KeyCode::CapsLock),
    ("scrolllock", KeyCode::ScrollLock),
    ("numlock", KeyCode::NumLock),
    ("printscreen", KeyCode::PrintScreen),
    ("pause", KeyCode::Pause),
    ("menu", KeyCode::Menu),
    ("null", KeyCode::Null),
    ("mediaplay", KeyCode::Media(MediaKeyCode::Play)),
    ("mediapause", KeyCode::Media(MediaKeyCode::Pause)),
    ("mediaplaypause", KeyCode::Media(MediaKeyCode::PlayPause)),
    ("mediareverse", KeyCode::Media(MediaKeyCode::Reverse)),
    ("mediastop", KeyCode::Media(MediaKeyCode::Stop)),
    (
        "mediafastforward",
        KeyCode::Media(MediaKeyCode::FastForward),
    ),
    ("mediarewind", KeyCode::Media(MediaKeyCode::Rewind)),
    ("mediatracknext", KeyCode::Media(MediaKeyCode::TrackNext)),
    (
        "mediatrackprevious",
        KeyCode::Media(MediaKeyCode::TrackPrevious),
    ),
    ("mediarecord", KeyCode::Media(MediaKeyCode::Record)),
    ("lowervolume", KeyCode::Media(MediaKeyCode::LowerVolume)),
    ("raisevolume", KeyCode::Media(MediaKeyCode::RaiseVolume)),
    ("mutevolume", KeyCode::Media(MediaKeyCode::MuteVolume)),
    ("leftshift", KeyCode::Modifier(ModifierKeyCode::LeftShift)),
    (
        "leftcontrol",
        KeyCode::Modifier(ModifierKeyCode::LeftControl),
    ),
    ("leftalt", KeyCode::Modifier(ModifierKeyCode::LeftAlt)),
    ("leftsuper", KeyCode::Modifier(ModifierKeyCode::LeftSuper)),
    ("lefthyper", KeyCode::Modifier(ModifierKeyCode::LeftHyper)),
    ("leftmeta", KeyCode::Modifier(ModifierKeyCode::LeftMeta)),
    ("rightshift", KeyCode::Modifier(ModifierKeyCode::RightShift)),
    (
        "rightcontrol",
        KeyCode::Modifier(ModifierKeyCode::RightControl),
    ),
    ("rightalt", KeyCode::Modifier(ModifierKeyCode::RightAlt)),
    ("rightsuper", KeyCode::Modifier(ModifierKeyCode::RightSuper)),
    ("righthyper", KeyCode::Modifier(ModifierKeyCode::RightHyper)),
    ("rightmeta", KeyCode::Modifier(ModifierKeyCode::RightMeta)),
    (
        "isolevel3shift",
        KeyCode::Modifier(ModifierKeyCode::IsoLevel3Shift),
    ),
    (
        "isolevel5shift",
        KeyCode::Modifier(ModifierKeyCode::IsoLevel5Shift),
    ),
];

/// Every spelling of a modifier, for a test of another reader of key specs.
#[cfg(test)]
pub(crate) fn modifier_spellings() -> Vec<&'static str> {
    MODIFIER_PREFIXES
        .iter()
        .flat_map(|(_, spellings)| spellings.iter().copied())
        .collect()
}

/// Every spelling of a named key, for a test of another reader of key specs.
#[cfg(test)]
pub(crate) fn named_key_spellings() -> Vec<&'static str> {
    NAMED_KEYS.iter().map(|&(name, _)| name).collect()
}

/// Split a key token into its modifier set and the key name that follows.
///
/// The name is returned as a slice of the *original* `token` so single-char
/// case survives (`"G"` stays `'G'`, not `'g'`).
fn split_modifiers(token: &str) -> (Modifiers, &str) {
    let lower = token.to_ascii_lowercase();
    let mut rest = lower.as_str();
    let mut modifiers = Modifiers::NONE;

    while let Some((modifier, tail)) =
        MODIFIER_PREFIXES.iter().find_map(|&(modifier, spellings)| {
            spellings
                .iter()
                .find_map(|spelling| rest.strip_prefix(spelling))
                .map(|tail| (modifier, tail))
        })
    {
        modifiers |= modifier;
        rest = tail;
    }

    // `to_ascii_lowercase` preserves byte length, so bytes consumed from
    // `lower` index the same point in `token`.
    (modifiers, &token[token.len() - rest.len()..])
}

/// Parse a single key token (no spaces) into a [`CanonicalKey`].
fn parse_single_key(token: &str) -> Result<CanonicalKey, String> {
    let (modifiers, key_name) = split_modifiers(token);
    parse_split_key(token, modifiers, key_name)
}

/// The key `token` names, already split into its `modifiers` and the
/// `key_name` after them.
fn parse_split_key(
    token: &str,
    modifiers: Modifiers,
    key_name: &str,
) -> Result<CanonicalKey, String> {
    if key_name.is_empty() {
        return Err(format!(
            "key token '{token}' has no key name after modifiers"
        ));
    }

    let code = parse_key_code(key_name)?;
    let key = CanonicalKey::from(KeyEvent::new(code, modifiers));
    // The canonical form lost the Shift and kept the character: what Shift
    // makes of it depends on the keyboard layout. An uppercase letter already
    // is what Shift types.
    if let KeyCode::Char(c) = code
        && modifiers == Modifiers::SHIFT
        && key.modifiers().is_empty()
        && key.code() == code
        && !c.is_uppercase()
    {
        return Err(format!(
            "key token '{token}': write the character Shift types instead, without the modifier"
        ));
    }
    Ok(key)
}

/// Map a bare key name to a [`KeyCode`].
///
/// Named keys match case-insensitively. Single-character keys keep their
/// case, so `"G"` → `Char('G')` and `"g"` → `Char('g')` stay distinct.
fn parse_key_code(key_name: &str) -> Result<KeyCode, String> {
    let lower = key_name.to_ascii_lowercase();
    if let Some(&(_, code)) = NAMED_KEYS.iter().find(|(name, _)| *name == lower) {
        return Ok(code);
    }

    // `u8::from_str` takes a leading `+`, which no key name has.
    if let Some(n) = lower
        .strip_prefix('f')
        .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|digits| digits.parse::<u8>().ok())
    {
        return Ok(KeyCode::Function(n));
    }

    let mut chars = key_name.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Ok(KeyCode::Char(ch)),
        _ => Err(format!("unrecognised key name '{key_name}'")),
    }
}

/// Parse a continuous golf-style key stream into a `Vec<CanonicalKey>`.
///
/// Unlike `parse_key_sequence` (whitespace-separated tokens where space is a
/// separator), this format is a raw stream where every character is a
/// keystroke.  Space is a literal `Char(' ')`.
///
/// ## Format
///
/// - Bare printable characters → `Char(c)` each.
/// - A literal newline → Enter, a literal tab → Tab. Any other control
///   character is an error: no key types it.
/// - `<name>` → named or modified key, one token of `parse_key_sequence`,
///   so `<lt>` is a literal `<`. A modified `>` closes its brackets with a
///   second `>`: `<c->>`.
///
/// ## Examples
///
/// ```text
/// "i"           → [Char('i')]
/// "wbc<esc>"    → [Char('w'), Char('b'), Char('c'), Escape]
/// "<c-a>"       → [Char('a') | CONTROL]
/// "a b"         → [Char('a'), Char(' '), Char('b')]   (space is literal)
/// "<lt>"        → [Char('<')]
/// "<ret>"       → [Enter]
/// ```
pub fn parse_key_stream(s: &str) -> Result<Vec<CanonicalKey>, String> {
    // An error names a character counted from 1, as a person editing the
    // text counts; `i` is a byte index.
    let at = |i: usize| s[..i].chars().count() + 1;
    let mut keys = Vec::new();
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < s.len() {
        if bytes[i] == b'<' {
            // Scan forward for the closing '>'.  Both '<' and '>' are ASCII
            // (one byte), so byte indexing into the str slice is safe here.
            let start = i + 1;
            let close = start
                + bytes[start..]
                    .iter()
                    .position(|&b| b == b'>')
                    .ok_or_else(|| format!("unclosed '<' at character {}", at(i)))?;
            let token = &s[start..close];
            let (modifiers, name) = split_modifiers(token);
            let (key, end) = if !modifiers.is_empty()
                && name.is_empty()
                && bytes.get(close + 1) == Some(&b'>')
            {
                let token = &s[start..=close];
                (parse_split_key(token, modifiers, ">")?, close + 1)
            } else {
                (parse_split_key(token, modifiers, name)?, close)
            };
            keys.push(key);
            i = end + 1;
        } else {
            // Literal character: may be multi-byte UTF-8.
            let ch = s[i..]
                .chars()
                .next()
                .expect("i is on a char boundary: advanced by len_utf8 each iteration");
            let code = match ch {
                '\n' => KeyCode::Enter,
                '\t' => KeyCode::Tab,
                ch if ch.is_control() => {
                    return Err(format!(
                        "control character U+{:04X} at character {}",
                        u32::from(ch),
                        at(i)
                    ));
                }
                ch => KeyCode::Char(ch),
            };
            keys.push(KeyEvent::from(code).into());
            i += ch.len_utf8();
        }
    }
    Ok(keys)
}

/// The spelling `bind-key!` takes for `key`, the inverse of
/// `parse_key_sequence` on one token: modifiers in `MODIFIER_PREFIXES`
/// order, one name per key where the parser takes aliases.
pub fn key_name(key: CanonicalKey) -> String {
    let mut name = String::new();
    push_key_name(&mut name, key);
    name
}

/// The key-stream text [`parse_key_stream`] reads back as `keys`: a
/// character whose [`key_name`] spells no modifier as itself, `<` as
/// `<lt>`, and any other key as its [`key_name`] in brackets. Enter and Tab
/// are named keys, so the text never holds a line break or a tab.
pub fn key_stream_text(keys: &[CanonicalKey]) -> String {
    let mut text = String::new();
    for &key in keys {
        let plain = key.modifiers().is_empty();
        match key.code() {
            KeyCode::Char('<') if plain => text.push_str("<lt>"),
            KeyCode::Char(c) if plain => text.push(c),
            _ => {
                text.push('<');
                push_key_name(&mut text, key);
                text.push('>');
            }
        }
    }
    text
}

/// Append [`key_name`] of `key` to `out`.
fn push_key_name(out: &mut String, key: CanonicalKey) {
    let modifiers = key.modifiers();
    for (modifier, spellings) in MODIFIER_PREFIXES {
        if modifiers.contains(*modifier) {
            out.push_str(spellings[0]);
        }
    }
    match key.code() {
        KeyCode::Char(c) if c != ' ' => out.push(c),
        KeyCode::BackTab => out.push_str("tab"),
        KeyCode::Function(n) => {
            out.push('f');
            out.push_str(&n.to_string());
        }
        code => out.push_str(
            NAMED_KEYS
                .iter()
                .find(|&&(_, named)| named == code)
                .map(|&(name, _)| name)
                .expect("NAMED_KEYS names every key code but Char, Function and BackTab"),
        ),
    }
}

/// The spelling `bind-key!` takes for the sequence `keys`: each key's
/// [`key_name`], separated by a space.
pub fn key_sequence_name(keys: impl IntoIterator<Item = CanonicalKey>) -> String {
    let mut name = String::new();
    for key in keys {
        if !name.is_empty() {
            name.push(' ');
        }
        push_key_name(&mut name, key);
    }
    name
}

#[cfg(test)]
mod tests;
