//! The one form a key takes in the editor, however a terminal, a key spec or a
//! macro spells it.
//!
//! [`CanonicalKey`]'s field is private to this file, so `From<KeyEvent>`,
//! which always converts, is the only way to build one, and code that takes a
//! `CanonicalKey` cannot be handed a key as the terminal reported it.

use termina::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, Modifiers};

/// Caps Lock and Num Lock: states a terminal may report on a key, not
/// modifiers held with it.
const LOCK_MODIFIERS: Modifiers = Modifiers::CAPS_LOCK.union(Modifiers::NUM_LOCK);

/// Puts `key` in canonical form.
///
/// A character says by itself whether Shift made it, so an uppercase letter
/// carries no SHIFT, and neither does a character with no other modifier.
/// WezTerm reports the `é` an Italian keyboard types with Shift-è as
/// `é | SHIFT`: only the layout knows what Shift does to a key, so the
/// character is taken as it came. An ASCII letter is the exception, for a
/// terminal that sends the unshifted key: `a | SHIFT` is `A` on every layout.
/// Caps Lock is ignored, so `a | SHIFT` is `A` with it on too.
/// Shift-Space keeps its SHIFT, which nothing else tells.
///
/// With another modifier held, a character that is not a letter keeps SHIFT:
/// it may be the key's unshifted one, and `ctrl-shift-1` is not `ctrl-1`.
///
/// Shift-Tab is `BackTab | SHIFT`, as terminals send it. `kind` (a held key
/// is a `Repeat`), `state` and [`LOCK_MODIFIERS`] are cleared.
fn canonical(key: KeyEvent) -> KeyEvent {
    let mut modifiers = key.modifiers - LOCK_MODIFIERS;
    let shift = modifiers.contains(Modifiers::SHIFT);
    let code = match key.code {
        KeyCode::Tab if shift => KeyCode::BackTab,
        KeyCode::Char(c) if shift => KeyCode::Char(c.to_ascii_uppercase()),
        code => code,
    };
    match code {
        KeyCode::BackTab => modifiers |= Modifiers::SHIFT,
        KeyCode::Char(c) if c.is_uppercase() || (modifiers == Modifiers::SHIFT && c != ' ') => {
            modifiers -= Modifiers::SHIFT;
        }
        _ => {}
    }
    KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

/// Tags each [`KeyCode`] variant with a small integer plus payload so
/// [`encode`] can pack it into a `u64`. `Media`/`Modifier` are fieldless enums,
/// so casting to `u32` is a plain discriminant read.
fn encode_key_code(code: KeyCode) -> (u8, u32) {
    match code {
        KeyCode::Char(c) => (0, c as u32),
        KeyCode::Function(n) => (1, n as u32),
        KeyCode::Media(m) => (2, m as u32),
        KeyCode::Modifier(m) => (3, m as u32),
        KeyCode::Enter => (4, 0),
        KeyCode::Backspace => (5, 0),
        KeyCode::Tab => (6, 0),
        KeyCode::Escape => (7, 0),
        KeyCode::Left => (8, 0),
        KeyCode::Right => (9, 0),
        KeyCode::Up => (10, 0),
        KeyCode::Down => (11, 0),
        KeyCode::Home => (12, 0),
        KeyCode::End => (13, 0),
        KeyCode::BackTab => (14, 0),
        KeyCode::PageUp => (15, 0),
        KeyCode::PageDown => (16, 0),
        KeyCode::Insert => (17, 0),
        KeyCode::Delete => (18, 0),
        KeyCode::KeypadBegin => (19, 0),
        KeyCode::CapsLock => (20, 0),
        KeyCode::ScrollLock => (21, 0),
        KeyCode::NumLock => (22, 0),
        KeyCode::PrintScreen => (23, 0),
        KeyCode::Pause => (24, 0),
        KeyCode::Menu => (25, 0),
        KeyCode::Null => (26, 0),
    }
}

/// Injective encoding of a canonical key event's `(code, modifiers)` pair
/// into a `u64`. `kind`/`state` are excluded because [`canonical`] already
/// collapses them to fixed values. Injectivity rests on two facts checked
/// below rather than asserted here: [`encode_key_code`]'s 27 tags are
/// pairwise distinct (checked by the
/// `encoding_is_injective_across_key_code_variants` test, since nothing about
/// a hand-numbered match arm list is compiler-checked), and `modifiers.bits()`
/// fits in the low 8 bits the tag/payload shift leaves for it (checked by the
/// `const` assertion below). Termina 0.4.0's `Modifiers` is a `u8` bitflags
/// using every bit, so this is exact, not a margin.
fn encode(key: &KeyEvent) -> u64 {
    let (tag, payload) = encode_key_code(key.code);
    ((tag as u64) << 40) | ((payload as u64) << 8) | key.modifiers.bits() as u64
}

// A version bump widening `Modifiers` for a new modifier bit would spill
// `bits()` past the 8 bits `encode` reserves for it into the payload shift,
// silently making `Ctrl-Alt-<char>` (say) collide with some other key,
// caught here at compile time instead of via a runtime collision.
const _: () = assert!(Modifiers::all().bits() as u64 <= 0xFF);

/// A key in canonical form (`canonical`), and what a binding is looked up
/// by. termina's `KeyEvent` has no `Hash`, so equality and hashing both read
/// the `encode`d form and cannot disagree.
#[derive(Debug, Clone, Copy)]
pub struct CanonicalKey(KeyEvent);

impl CanonicalKey {
    /// The key as an event, for code that hands it back to the editor as
    /// terminal input.
    pub fn key(self) -> KeyEvent {
        self.0
    }

    pub fn code(self) -> KeyCode {
        self.0.code
    }

    pub fn modifiers(self) -> Modifiers {
        self.0.modifiers
    }

    /// Whether the key stands for its own character: no modifier but Shift is
    /// held. An unbound key types its character in Insert mode, a prompt or a
    /// picker only when this holds.
    pub fn is_plain(self) -> bool {
        (self.0.modifiers - Modifiers::SHIFT).is_empty()
    }

    /// The key with `modifiers` held too.
    pub fn with(self, modifiers: Modifiers) -> Self {
        Self::from(KeyEvent::new(self.0.code, self.0.modifiers | modifiers))
    }

    /// The key without `modifiers` held.
    pub fn without(self, modifiers: Modifiers) -> Self {
        Self::from(KeyEvent::new(self.0.code, self.0.modifiers - modifiers))
    }
}

impl PartialEq for CanonicalKey {
    fn eq(&self, other: &Self) -> bool {
        encode(&self.0) == encode(&other.0)
    }
}

impl Eq for CanonicalKey {}

impl std::hash::Hash for CanonicalKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        encode(&self.0).hash(state);
    }
}

impl From<KeyEvent> for CanonicalKey {
    fn from(key: KeyEvent) -> Self {
        Self(canonical(key))
    }
}

#[cfg(test)]
mod tests;
