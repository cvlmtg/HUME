//! Opaque script types for buffer/pane identity.
//!
//! [`ScriptPane`] is the crossing-boundary value: every command, hook,
//! completion source, and builtin argument or return that names a buffer
//! carries a `PaneHandle` wrapped in `ScriptPane`. Plugins receive and pass
//! these between builtins but cannot construct or inspect them
//! arithmetically; they are purely opaque handles. [`ScriptBufferKey`] is
//! `(buffer-key pane)`'s own return type: a per-buffer hash/comparison key,
//! undecodable by every pane argument type ([`super::args::pane`])
//! so a key can't be passed back into a builtin expecting a pane. A pane
//! value and a plain per-buffer key must stay two distinct kinds of thing,
//! not the same value with its pane field cleared. Collapsing them would
//! let a key masquerade as a pane-less handle anywhere a pane is expected,
//! bringing back the implicit-pane guessing [`hume_core::PaneHandle`] exists
//! to remove.
//!
//! Display uses the slotmap `as_ffi` u64 so that `(log! "info" pane)` prints
//! something readable without revealing internal structure.

use hume_core::{BufferId, HostToken, PaneHandle};
use hume_editing::text::{BufferText, TextVersion};
use slotmap::Key as _;
use steel::{gc::ShareableMut as _, rvals::SteelVal};

use hume_lsp::backend::ServerId;
use hume_rope::cluster::ClusterRange;
use hume_rope::offset::{CharOffset, ExclusiveRange};

use super::args::ABSENT;
use crate::host::{JobHandle, SupersedeKey, TimerHandle};
use hume_core::ServerName;

// ── Wrapper types ─────────────────────────────────────────────────────────────

/// The script surface of a value that compares by its `Eq`, hashes by its
/// `Hash` and prints as `$fmt`, with `$v` bound to the value: its Steel
/// custom value and its hume-scheme opaque value, which print the one text.
/// `$kind` is what an argument decoder expects when it is refused another
/// value, such as `"a pane"`.
/// The `fn into_steel_val` form also gives the type an `into_steel_val` that
/// returns a `SteelVal` without a `Result`: `IntoSteelVal` for a custom type
/// is infallible, so call sites wrapping one for a hook arg or builtin return
/// need no `.expect()` of their own.
macro_rules! script_value {
    ($vis:vis fn into_steel_val for $ty:ident as $kind:literal => |$v:ident| $fmt:expr) => {
        impl $ty {
            $vis fn into_steel_val(self) -> steel::rvals::SteelVal {
                <Self as steel::rvals::IntoSteelVal>::into_steelval(self)
                    .expect(concat!(stringify!($ty), " into_steelval"))
            }
        }

        script_value!($ty as $kind => |$v| $fmt);
    };
    ($ty:ident as $kind:literal => |$v:ident| $fmt:expr) => {
        impl steel::rvals::Custom for $ty {
            fn fmt(&self) -> Option<Result<String, std::fmt::Error>> {
                let $v = self;
                Some(Ok($fmt))
            }

            fn equality_hint(&self, other: &dyn steel::rvals::CustomType) -> bool {
                steel::rvals::as_underlying_type::<Self>(other).is_some_and(|o| o == self)
            }

            fn try_as_dyn_hash(&self) -> Option<&dyn steel::rvals::DynHash> {
                Some(self)
            }
        }

        impl hume_scheme::Opaque for $ty {
            fn write(&self, out: &mut String) {
                let $v = self;
                out.push_str(&$fmt);
            }
        }

        impl $crate::scheme_host::decode::OpaqueKind for $ty {
            const KIND: &'static str = $kind;
        }
    };
}

pub(crate) use script_value;

/// Opaque script handle for a [`PaneHandle`]; see this module's own doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ScriptPane(pub(crate) PaneHandle);

/// A pane, or `#f` when there is none.
pub(crate) fn pane_or_false(pane: Option<PaneHandle>) -> SteelVal {
    pane.map_or(ABSENT, |pane| ScriptPane(pane).into_steel_val())
}

/// `(buffer-key pane)`'s return: `pane`'s buffer, with no pane component.
/// See this module's own doc for why this is a distinct type rather than a
/// [`ScriptPane`] with its pane field cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ScriptBufferKey(pub(crate) BufferId);

script_value!(pub(crate) fn into_steel_val for ScriptPane as "a pane" => |p| match p.0.pane() {
    Some(pid) => format!(
        "#<pane buffer={} pane={}>",
        p.0.buffer().data().as_ffi(),
        pid.data().as_ffi()
    ),
    None => format!("#<pane buffer={}>", p.0.buffer().data().as_ffi()),
});

script_value!(ScriptBufferKey as "a buffer key" => |k| format!("#<buffer-key {}>", k.0.data().as_ffi()));

/// Opaque script value for one running language-server process. Equality
/// and hashing use `id` alone: a server that stops or restarts is a
/// different process with a different id, so a value kept across a restart
/// never names its successor.
#[derive(Debug, Clone)]
pub struct ServerRef {
    pub id: ServerId,
    pub name: ServerName,
}

impl ServerRef {
    /// The server `val` holds, or `None` if it is some other value.
    pub(crate) fn from_steel_val(val: &SteelVal) -> Option<Self> {
        downcast(val)
    }
}

impl PartialEq for ServerRef {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for ServerRef {}

impl std::hash::Hash for ServerRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

script_value!(pub(crate) fn into_steel_val for ServerRef as "a language server" => |s| format!("#<lsp-server {}>", s.name));

script_value!(pub(crate) fn into_steel_val for TimerHandle as "a timer" => |h| format!("#<timer {}>", h.raw()));
script_value!(pub(crate) fn into_steel_val for JobHandle as "a job" => |h| format!("#<job {}>", h.raw()));
script_value!(
    pub(crate) fn into_steel_val for SupersedeKey as "a supersede key" => |k| format!("#<supersede-key {}>", k.raw())
);

/// A `format-text/<lang>` call's parsed text: the editor lends that call
/// the tree it parsed the text into, and this value names the loan. Once the
/// call returns it names nothing, so a value a plugin keeps reads no tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ParsedText(pub(crate) HostToken);

script_value!(pub(crate) fn into_steel_val for ParsedText as "a parsed text" => |p| format!(
    "#<parsed-text {}>",
    p.0.raw()
));

/// `(buffer-generation pane)`'s value: the generation of `buffer`'s text
/// when it was read. It names its buffer because generations are counted
/// per buffer, so the same number from two buffers names two unrelated
/// texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BufferGeneration {
    pub(crate) buffer: BufferId,
    pub(crate) generation: u64,
}

impl BufferGeneration {
    /// The generation `val` holds. `arg` names the argument in the error for
    /// any other value.
    pub(crate) fn decode(val: &SteelVal, arg: &str) -> Result<Self, String> {
        downcast(val).ok_or_else(|| format!("{arg}: expected a value from buffer-generation"))
    }

    /// The generation number, or `Err` naming `arg` for a generation of a
    /// buffer other than `buffer`.
    pub(crate) fn for_buffer(self, buffer: BufferId, arg: &str) -> Result<u64, String> {
        if self.buffer == buffer {
            Ok(self.generation)
        } else {
            Err(format!("{arg}: a generation of another buffer"))
        }
    }

    /// The generation `val` holds for `buffer`. `arg` names the argument in
    /// the error for any other value, a generation of another buffer
    /// included.
    pub(crate) fn of(val: &SteelVal, buffer: BufferId, arg: &str) -> Result<u64, String> {
        Self::decode(val, arg)?.for_buffer(buffer, arg)
    }
}

script_value!(pub(crate) fn into_steel_val for BufferGeneration as "a buffer generation" => |g| format!(
    "#<buffer-generation buffer={} {}>",
    g.buffer.data().as_ffi(),
    g.generation
));

/// A document's URI in a request's params, filled in only when the request
/// is serialized: the URI the buffer's servers opened it under. A buffer
/// with no file has one too; no server takes a request for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocUri {
    buffer: BufferId,
}

impl DocUri {
    pub fn new(bid: BufferId) -> Self {
        Self { buffer: bid }
    }

    /// `Ok` when the URI names `bid`.
    pub fn check_names(&self, bid: BufferId) -> Result<(), String> {
        if self.buffer == bid {
            Ok(())
        } else {
            Err("document belongs to another buffer".to_string())
        }
    }

    pub(crate) fn from_steel_val(val: &SteelVal) -> Option<Self> {
        downcast(val)
    }
}

script_value!(pub(crate) fn into_steel_val for DocUri as "a document URI" => |d| format!(
    "#<doc-uri buffer={}>",
    d.buffer.data().as_ffi()
));

/// A buffer position in a request's params, encoded as a wire `Position`
/// only when the request is serialized for a server, in that server's
/// position encoding. The offset is read only through [`Self::offset_in`],
/// against the buffer and text it was taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocPos {
    buffer: BufferId,
    version: TextVersion,
    offset: CharOffset,
}

/// The [`DocPos`] counterpart for a wire `Range`: half-open `start..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocRange {
    buffer: BufferId,
    version: TextVersion,
    start: CharOffset,
    end: CharOffset,
}

/// `Ok` when a value taken from `buffer` at `version` addresses `bid`'s
/// `text`.
fn check_taken_from(
    buffer: BufferId,
    version: TextVersion,
    bid: BufferId,
    text: &BufferText,
) -> Result<(), String> {
    if buffer != bid {
        Err("position belongs to another buffer".to_string())
    } else if version != text.version() {
        Err("position is from an earlier version of the buffer".to_string())
    } else {
        Ok(())
    }
}

impl DocPos {
    /// `offset` in `text`, the live text of `bid`.
    pub fn new(bid: BufferId, text: &BufferText, offset: CharOffset) -> Self {
        Self {
            buffer: bid,
            version: text.version(),
            offset,
        }
    }

    /// The offset, or `Err` unless `text`, the live text of `bid`, is the
    /// text it was taken from.
    pub fn offset_in(&self, bid: BufferId, text: &BufferText) -> Result<CharOffset, String> {
        check_taken_from(self.buffer, self.version, bid, text).map(|()| self.offset)
    }

    pub(crate) fn from_steel_val(val: &SteelVal) -> Option<Self> {
        downcast(val)
    }
}

impl DocRange {
    /// `range` in `text`, the live text of `bid`.
    pub fn new(bid: BufferId, text: &BufferText, range: ClusterRange) -> Self {
        let chars = range.chars();
        Self {
            buffer: bid,
            version: text.version(),
            start: chars.start,
            end: chars.end,
        }
    }

    /// The char range, or `Err` unless `text`, the live text of `bid`, is
    /// the text it was taken from.
    pub fn chars_in(
        &self,
        bid: BufferId,
        text: &BufferText,
    ) -> Result<ExclusiveRange<CharOffset>, String> {
        check_taken_from(self.buffer, self.version, bid, text)
            .map(|()| ExclusiveRange::new(self.start, self.end))
    }

    pub(crate) fn from_steel_val(val: &SteelVal) -> Option<Self> {
        downcast(val)
    }
}

script_value!(pub(crate) fn into_steel_val for DocPos as "a document position" => |p| format!(
    "#<doc-pos buffer={} offset={}>",
    p.buffer.data().as_ffi(),
    p.offset.index()
));

script_value!(pub(crate) fn into_steel_val for DocRange as "a document range" => |r| format!(
    "#<doc-range buffer={} {}..{}>",
    r.buffer.data().as_ffi(),
    r.start.index(),
    r.end.index()
));

/// The `T` a Steel custom value holds, cloned out, or `None` for any other
/// value.
pub(crate) fn downcast<T: Clone + 'static>(val: &SteelVal) -> Option<T> {
    if let SteelVal::Custom(v) = val {
        v.read().as_any_ref().downcast_ref::<T>().cloned()
    } else {
        None
    }
}

// ── Predicate builtins ────────────────────────────────────────────────────────

/// `(pane? v)`: return `#t` if `v` is an opaque pane handle.
pub(crate) fn is_pane(val: SteelVal) -> bool {
    downcast_pane(&val).is_some()
}

// ── Decode ────────────────────────────────────────────────────────────────────

pub(crate) fn downcast_pane(val: &SteelVal) -> Option<PaneHandle> {
    downcast::<ScriptPane>(val).map(|p| p.0)
}

#[cfg(test)]
mod tests;
