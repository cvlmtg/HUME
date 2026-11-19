use std::sync::atomic::{AtomicU32, Ordering};

/// The heap or symbol table a handle or symbol belongs to, so that using one
/// with another heap or table can panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Owner(u32);

/// The id the next [`Owner::fresh`] takes.
static NEXT: AtomicU32 = AtomicU32::new(1);

impl Owner {
    /// The owner of the symbols every table holds. No heap or table has it.
    pub(crate) const SHARED: Self = Self(0);

    /// An owner no other heap or table in this process has.
    pub(crate) fn fresh() -> Self {
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("a process makes fewer than u32::MAX heaps and symbol tables");
        Self(id)
    }
}
