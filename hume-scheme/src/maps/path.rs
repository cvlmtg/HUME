//! The stack of nodes a cursor is inside: held inline while it is short,
//! and on the heap once it is longer, so a cursor of a small collection
//! allocates nothing and one of a large collection allocates once, a
//! buffer sized for the deepest path its structure can have.

/// How many nodes a path holds inline.
const INLINE: usize = 4;

pub(crate) enum Path<T: Copy> {
    /// At most [`INLINE`] nodes, with how long a path can grow.
    Inline {
        len: usize,
        items: [Option<T>; INLINE],
        deepest: usize,
    },
    /// Past [`INLINE`] nodes, in a buffer of the deepest path's size.
    Spilled(Vec<T>),
}

impl<T: Copy> Path<T> {
    /// An empty path of a structure whose paths hold at most `deepest`
    /// nodes.
    pub(crate) fn new(deepest: usize) -> Self {
        Self::Inline {
            len: 0,
            items: [None; INLINE],
            deepest,
        }
    }

    /// Whether the path is held inline.
    #[cfg(test)]
    pub(crate) fn is_inline(&self) -> bool {
        matches!(self, Self::Inline { .. })
    }

    pub(crate) fn push(&mut self, item: T) {
        match self {
            Self::Inline { len, items, .. } if *len < INLINE => {
                items[*len] = Some(item);
                *len += 1;
            }
            Self::Inline { items, deepest, .. } => {
                let mut spilled = Vec::with_capacity((*deepest).max(INLINE + 1));
                spilled.extend(items.iter().flatten().copied());
                spilled.push(item);
                *self = Self::Spilled(spilled);
            }
            Self::Spilled(items) => {
                debug_assert!(
                    items.len() < items.capacity(),
                    "a path stays within its bound"
                );
                items.push(item);
            }
        }
    }

    pub(crate) fn pop(&mut self) -> Option<T> {
        match self {
            Self::Inline { len, items, .. } => {
                *len = len.checked_sub(1)?;
                items[*len].take()
            }
            Self::Spilled(items) => items.pop(),
        }
    }

    pub(crate) fn last(&self) -> Option<&T> {
        match self {
            Self::Inline { len, items, .. } => items[..*len].last()?.as_ref(),
            Self::Spilled(items) => items.last(),
        }
    }

    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Inline { len, items, .. } => items[..*len].last_mut()?.as_mut(),
            Self::Spilled(items) => items.last_mut(),
        }
    }

    /// Empties the path, keeping what it allocated.
    pub(crate) fn clear(&mut self) {
        match self {
            Self::Inline { len, items, .. } => {
                *items = [None; INLINE];
                *len = 0;
            }
            Self::Spilled(items) => items.clear(),
        }
    }
}
