//! The one form a key takes in the editor, however a terminal, a key spec or a
//! macro spells it.
//!
//! [`CanonicalKey`]'s fields are private to this file and every constructor
//! goes through [`CanonicalKey::new`], which always converts, so code that
//! takes a `CanonicalKey` cannot be handed a key as the terminal reported it.

use std::hash::{Hash, Hasher};

use termina::event::{KeyCode, KeyEvent, KeyEventKind, Modifiers};

/// Caps Lock and Num Lock: states a terminal may report on a key, not
/// modifiers held with it.
const LOCK_MODIFIERS: Modifiers = Modifiers::CAPS_LOCK.union(Modifiers::NUM_LOCK);

/// A key in canonical form ([`Self::new`]), and what a binding is looked up
/// by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanonicalKey {
    code: KeyCode,
    modifiers: Modifiers,
}

impl CanonicalKey {
    /// The key `code` with `modifiers` held, in canonical form.
    ///
    /// A character says by itself whether Shift made it, so an uppercase
    /// letter carries no SHIFT, and neither does a character with no other
    /// modifier. WezTerm reports the `é` an Italian keyboard types with
    /// Shift-è as `é | SHIFT`: only the layout knows what Shift does to a key,
    /// so the character is taken as it came. An ASCII letter is the exception,
    /// for a terminal that sends the unshifted key: `a | SHIFT` is `A` on
    /// every layout. Caps Lock is ignored, so `a | SHIFT` is `A` with it on
    /// too. Shift-Space keeps its SHIFT, which nothing else tells.
    ///
    /// With another modifier held, a character that is not a letter keeps
    /// SHIFT: it may be the key's unshifted one, and `ctrl-shift-1` is not
    /// `ctrl-1`.
    ///
    /// Shift-Tab is `BackTab | SHIFT`, as terminals send it. The lock
    /// modifiers are cleared.
    pub fn new(code: KeyCode, modifiers: Modifiers) -> Self {
        let mut modifiers = modifiers - LOCK_MODIFIERS;
        let shift = modifiers.contains(Modifiers::SHIFT);
        let code = match code {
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
        Self { code, modifiers }
    }

    /// The key a terminal reports pressed, `None` when `event` is a release.
    /// A key held down (a `Repeat`) is pressed again.
    pub fn pressed(event: KeyEvent) -> Option<Self> {
        (event.kind != KeyEventKind::Release).then(|| Self::new(event.code, event.modifiers))
    }

    pub fn code(self) -> KeyCode {
        self.code
    }

    pub fn modifiers(self) -> Modifiers {
        self.modifiers
    }

    /// Whether the key stands for its own character: no modifier but Shift is
    /// held. An unbound key types its character in Insert mode, a prompt or a
    /// picker only when this holds.
    pub fn is_plain(self) -> bool {
        (self.modifiers - Modifiers::SHIFT).is_empty()
    }

    /// The key with `modifiers` held too.
    pub fn with(self, modifiers: Modifiers) -> Self {
        Self::new(self.code, self.modifiers | modifiers)
    }

    /// The key without `modifiers` held.
    pub fn without(self, modifiers: Modifiers) -> Self {
        Self::new(self.code, self.modifiers - modifiers)
    }
}

/// By hand because termina's key types have no `Hash`.
impl Hash for CanonicalKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(&self.code).hash(state);
        match self.code {
            KeyCode::Char(c) => c.hash(state),
            KeyCode::Function(n) => n.hash(state),
            KeyCode::Media(media) => std::mem::discriminant(&media).hash(state),
            KeyCode::Modifier(modifier) => std::mem::discriminant(&modifier).hash(state),
            _ => {}
        }
        self.modifiers.bits().hash(state);
    }
}

/// The key pressed with no modifier held.
impl From<KeyCode> for CanonicalKey {
    fn from(code: KeyCode) -> Self {
        Self::new(code, Modifiers::NONE)
    }
}

#[cfg(test)]
mod tests;
