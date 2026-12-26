//! The one form a key takes in the editor, however a terminal, a key spec or a
//! macro spells it.
//!
//! [`CanonicalKey`]'s field is private to this file and every constructor goes
//! through `From<KeyEvent>`, which always converts, so code that takes a
//! `CanonicalKey` cannot be handed a key as the terminal reported it.

use std::hash::{Hash, Hasher};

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

/// A key in canonical form (`canonical`), and what a binding is looked up by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// By hand because termina's key types have no `Hash`. The fields left out are
/// the ones `canonical` fixes.
impl Hash for CanonicalKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let code = self.0.code;
        std::mem::discriminant(&code).hash(state);
        match code {
            KeyCode::Char(c) => c.hash(state),
            KeyCode::Function(n) => n.hash(state),
            KeyCode::Media(media) => std::mem::discriminant(&media).hash(state),
            KeyCode::Modifier(modifier) => std::mem::discriminant(&modifier).hash(state),
            _ => {}
        }
        self.0.modifiers.bits().hash(state);
    }
}

impl From<KeyEvent> for CanonicalKey {
    fn from(key: KeyEvent) -> Self {
        Self(canonical(key))
    }
}

/// The key pressed with no modifier held.
impl From<KeyCode> for CanonicalKey {
    fn from(code: KeyCode) -> Self {
        Self::from(KeyEvent::from(code))
    }
}

#[cfg(test)]
mod tests;
