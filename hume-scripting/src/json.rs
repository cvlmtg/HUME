//! [`JsonHandle`], the opaque handle for external JSON, and the crossing
//! decision ([`cross_root`]) a script's read of it makes.

use std::sync::Arc;

use crate::ids::script_value;

use hume_lsp::backend::ServerId;
use hume_rope::position_encoding::PositionEncoding;

/// Why a value holding a [`DocSpan`](crate::types::DocSpan) has no plain JSON
/// form.
pub(crate) const DOC_SPAN_NOT_JSON: &str = "a document or position value can only be sent through lsp-request!, lsp-request-all! or lsp-notify!";

// ── JsonHandle ──────────────────────────────────────────────────────────────

/// One step of a [`JsonHandle`]'s path from its root: an object key or an
/// array index. Only ever appended to a handle's path after a navigation
/// step has already proven it resolves (see [`JsonHandle::resolve`]), so a
/// handle's path is always valid against its own root.
/// `Arc<str>` (not `Box<str>`) so extending a path by one `Seg` is a
/// refcount bump per existing segment, not a string copy.
#[derive(Debug, Clone)]
pub(crate) enum Seg {
    Key(Arc<str>),
    Index(usize),
}

/// Opaque handle onto a JSON value shared from a common root: what every
/// external JSON crossing (LSP responses, `lsp-capabilities`, `json-parse`,
/// ...) hands Scheme instead of a deep decode. `json-ref`/`json-list` navigate
/// it by extending `path`, sharing the `Arc` root, so drilling into one field
/// of a large capabilities blob copies nothing.
///
/// `origin` records where the root came from, and every child handle inherits
/// it, so a position found several `json-ref`s deep still knows which
/// server's encoding it uses. Equality and hashing ignore `origin` and
/// compare [`JsonHandle::value`] only.
#[derive(Debug, Clone)]
pub struct JsonHandle {
    root: Arc<serde_json::Value>,
    path: Arc<[Seg]>,
    origin: WireOrigin,
}

/// Where a [`JsonHandle`]'s root value came from (see the field's own doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireOrigin {
    /// A message from server `id`, negotiated at `encoding`: every wire
    /// position anywhere in the tree is counted in it.
    Server {
        id: ServerId,
        encoding: PositionEncoding,
    },
    /// Not a server response: `json-parse`, `lsp-capabilities`, or a
    /// hashmap/handle a plugin built by hand. No encoding to decode a wire
    /// position with (see [`JsonHandle::position_encoding`]).
    Local,
}

/// Resolves one path step against `v`, or `None` if `v` isn't the matching
/// container kind or the key/index doesn't exist.
fn step<'v>(v: &'v serde_json::Value, seg: &Seg) -> Option<&'v serde_json::Value> {
    match (v, seg) {
        (serde_json::Value::Object(map), Seg::Key(k)) => map.get(k.as_ref()),
        (serde_json::Value::Array(arr), Seg::Index(i)) => arr.get(*i),
        _ => None,
    }
}

/// Walks `path` from `start` one [`step`] at a time: the one navigation
/// loop [`JsonHandle::value`], [`JsonHandle::lookup`], [`JsonHandle::contains`],
/// and [`JsonHandle::resolve`] all go through, so a path is only ever walked
/// once per call. `Ok` is the resolved value; `Err` is the value the failing
/// step started from, the segment that failed, and the segments consumed so
/// far (relative to `start`): everything [`miss_reason`] needs to classify
/// *why*, without a second walk to find the failure point again.
fn walk<'v, 's>(
    start: &'v serde_json::Value,
    path: &'s [Seg],
) -> Result<&'v serde_json::Value, (&'v serde_json::Value, &'s Seg, &'s [Seg])> {
    let mut current = start;
    for (i, seg) in path.iter().enumerate() {
        match step(current, seg) {
            Some(next) => current = next,
            None => return Err((current, seg, &path[..i])),
        }
    }
    Ok(current)
}

/// The wrong-kind/missing-key/out-of-range text `resolve` raises, given the
/// value a failed step started from, the segment that failed, and the path
/// so far. Re-matches `(current, seg)` to classify *why* [`step`] returned
/// `None`, using the same four shapes `step` itself distinguishes.
fn miss_reason(current: &serde_json::Value, seg: &Seg, so_far: &[Seg]) -> String {
    match (current, seg) {
        (serde_json::Value::Object(_), Seg::Key(k)) => {
            format!("no key {k:?} at {}", path_repr(so_far))
        }
        (serde_json::Value::Array(arr), Seg::Index(i)) => format!(
            "index {i} out of range (length {}) at {}",
            arr.len(),
            path_repr(so_far)
        ),
        (serde_json::Value::Object(_), Seg::Index(i)) => format!(
            "expected an array to index {i} at {}, found an object",
            path_repr(so_far)
        ),
        (serde_json::Value::Array(_), Seg::Key(k)) => format!(
            "expected an object to look up {k:?} at {}, found an array",
            path_repr(so_far)
        ),
        (_, seg) => format!(
            "cannot look up {} at {}: not an object or array",
            seg_repr(seg),
            path_repr(so_far)
        ),
    }
}

/// Renders a path the way `json-ref`'s error text names it: `$` for the
/// root, then `.key` / `[index]` per step, e.g. `$.items[2].label`.
fn path_repr(segs: &[Seg]) -> String {
    use std::fmt::Write;

    let mut s = String::from("$");
    for seg in segs {
        match seg {
            Seg::Key(k) => write!(s, ".{k}"),
            Seg::Index(i) => write!(s, "[{i}]"),
        }
        .expect("writing to a String cannot fail");
    }
    s
}

fn seg_repr(seg: &Seg) -> String {
    match seg {
        Seg::Key(k) => format!("key {k:?}"),
        Seg::Index(i) => format!("index {i}"),
    }
}

/// How an external JSON value crosses to a script: a container as a
/// handle, a scalar as itself.
pub(crate) enum Crossing<'v> {
    Handle(JsonHandle),
    Scalar(&'v serde_json::Value),
}

/// The one decision every external JSON crossing makes: a container
/// (object/array) becomes a [`JsonHandle`] at `path()`, tagged with `origin`
/// (inherited from the parent handle a navigation method calls this from),
/// and a scalar crosses as itself, so `(string=? s "x")`/`(= n 5)` just work
/// with no accessor. A container is never walked into script structures.
/// `path` is a closure rather than an already-built `Arc<[Seg]>` so a scalar
/// result (most `json-list` elements, most object fields) costs no path
/// allocation at all. Only a container result ever calls it.
fn cross<'v>(
    v: &'v serde_json::Value,
    root: &Arc<serde_json::Value>,
    origin: WireOrigin,
    path: impl FnOnce() -> Arc<[Seg]>,
) -> Crossing<'v> {
    match v {
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            Crossing::Handle(JsonHandle {
                root: Arc::clone(root),
                path: path(),
                origin,
            })
        }
        scalar => Crossing::Scalar(scalar),
    }
}

/// How the freshly-received external JSON value `value` crosses to a script,
/// rooted at `value` itself.
pub(crate) fn cross_root(value: &Arc<serde_json::Value>, origin: WireOrigin) -> Crossing<'_> {
    cross(value, value, origin, || Arc::from(Vec::new()))
}

impl JsonHandle {
    /// Wraps a value as a handle unconditionally, even when it happens to be
    /// a scalar, for a caller that already knows it wants a handle
    /// regardless. Always [`WireOrigin::Local`]: every caller builds `value`
    /// itself (a plugin's own hashmap, `json-parse`'s decode) rather than
    /// receiving it from a server. A server response reaches a script
    /// through [`cross_root`], which takes the origin explicitly.
    pub fn new(value: serde_json::Value) -> Self {
        Self {
            root: Arc::new(value),
            path: Arc::from(Vec::new()),
            origin: WireOrigin::Local,
        }
    }

    /// Test-only: builds a handle already tagged as a server response, for a
    /// unit test that decodes wire positions directly against a hand-built
    /// JSON tree rather than going through a real request/response round
    /// trip (`bridge.rs`'s `slot_values` is the production tagging
    /// site).
    #[cfg(test)]
    pub(crate) fn server_for_test(value: serde_json::Value, encoding: PositionEncoding) -> Self {
        Self {
            root: Arc::new(value),
            path: Arc::from(Vec::new()),
            origin: WireOrigin::Server {
                id: ServerId(0),
                encoding,
            },
        }
    }

    /// Where this handle's tree came from.
    pub fn origin(&self) -> WireOrigin {
        self.origin
    }

    /// This handle's tree's negotiated encoding, or `Err` if it didn't come
    /// from a server ([`WireOrigin::Local`]), naming `ctx_name` (the
    /// builtin asking) so the error identifies which call needs a real
    /// response. The funnel every wire-position decode reads its encoding
    /// through. The encoding travels with the response because a `bid`'s
    /// *currently* attached server may have restarted or detached since.
    pub fn position_encoding(&self, ctx_name: &str) -> Result<PositionEncoding, String> {
        match self.origin {
            WireOrigin::Server { encoding, .. } => Ok(encoding),
            WireOrigin::Local => Err(format!(
                "{ctx_name}: not a value from an LSP server response: no encoding to decode a \
                 wire position with"
            )),
        }
    }

    /// The value this handle points at, resolved by walking its `path` from
    /// `root`. `expect`s the walk succeeds, which is sound because a handle's path
    /// is only ever extended by `JsonHandle::resolve` after that exact
    /// step already proved it resolves.
    pub fn value(&self) -> &serde_json::Value {
        walk(&self.root, &self.path)
            .expect("JsonHandle path only grows through a successful navigation step")
    }

    /// Walks `path` from this handle's own position, `None` if any step
    /// doesn't resolve or the value there is `null`. Wraps a container
    /// result in a handle (unlike [`JsonHandle::contains`], which only needs
    /// a yes/no and so calls [`walk`] directly rather than paying for a
    /// child handle nobody wants).
    pub(crate) fn lookup(&self, path: &[Seg]) -> Option<Crossing<'_>> {
        let current = walk(self.value(), path)
            .ok()
            .filter(|value| !value.is_null())?;
        Some(cross(current, &self.root, self.origin, || {
            self.path.iter().chain(path).cloned().collect()
        }))
    }

    /// `(json-ref j seg ...)`'s implementation. `Err` names the full path
    /// and the reason: a missing key, an out-of-range index, or indexing
    /// into the wrong container kind (or a scalar). [`walk`]'s `Err` arm
    /// already carries everything [`miss_reason`] needs, no second walk.
    pub(crate) fn resolve(&self, path: &[Seg]) -> Result<Crossing<'_>, String> {
        match walk(self.value(), path) {
            Ok(current) => Ok(cross(current, &self.root, self.origin, || {
                self.path.iter().chain(path).cloned().collect()
            })),
            Err((current, seg, so_far)) => {
                let so_far: Vec<Seg> = self.path.iter().chain(so_far).cloned().collect();
                Err(miss_reason(current, seg, &so_far))
            }
        }
    }

    /// `(json-contains? j seg ...)`'s implementation. `#t` iff `path`
    /// resolves. A `null` value at the end still counts as present, same
    /// as `hashmap-contains?` on a decoded hashmap. Doesn't route through
    /// [`JsonHandle::lookup`]: a container match there still pays for a
    /// child handle nobody wants, where this only needs a yes/no.
    pub(crate) fn contains(&self, path: &[Seg]) -> bool {
        walk(self.value(), path).is_ok()
    }

    /// `(json-list j)`'s implementation. `Err` if this handle isn't an
    /// array.
    pub(crate) fn list_items(&self) -> Result<Vec<Crossing<'_>>, String> {
        match self.value() {
            serde_json::Value::Array(arr) => Ok(arr
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    cross(item, &self.root, self.origin, || {
                        self.path
                            .iter()
                            .cloned()
                            .chain(std::iter::once(Seg::Index(i)))
                            .collect()
                    })
                })
                .collect()),
            _ => Err("expected a JSON array".to_owned()),
        }
    }

    /// A child handle onto `key`'s array (or this handle's own value, if
    /// `key` is `None`) at `index`: the one shape a `textDocument/completion`
    /// response's per-item slice needs (a bare `CompletionItem[]` array, or
    /// a `CompletionList`'s `"items"` array), so a Rust caller that already
    /// holds a slice reference into `self.value()` (e.g.
    /// `hume_lsp::completion_item::completion_response_items`'s result) can
    /// hand Scheme a live pointer into the original response (sharing this
    /// handle's root `Arc`) instead of cloning the item out. `None` if
    /// either step doesn't resolve, same contract as `JsonHandle::lookup`,
    /// just returning the handle unconditionally rather than routing a
    /// container result through `cross`, since the caller already
    /// knows it wants a handle regardless of whether the target is a
    /// container or a scalar (see [`JsonHandle::new`]'s own reasoning).
    pub fn indexed_child(&self, key: Option<&str>, index: usize) -> Option<JsonHandle> {
        let path: Vec<Seg> = key
            .map(|k| Seg::Key(Arc::from(k)))
            .into_iter()
            .chain(std::iter::once(Seg::Index(index)))
            .collect();
        walk(self.value(), &path).ok()?;
        Some(JsonHandle {
            root: Arc::clone(&self.root),
            path: self.path.iter().chain(path.iter()).cloned().collect(),
            origin: self.origin,
        })
    }
}

/// Equal when the resolved values are, whatever the root or `origin`.
impl PartialEq for JsonHandle {
    fn eq(&self, other: &Self) -> bool {
        self.value() == other.value()
    }
}

impl Eq for JsonHandle {}

script_value!(JsonHandle as "a JSON handle" => |h| format!("#<json {}>", h.value()));

/// Hashes the resolved JSON value, not the handle's identity, so
/// hash agrees with `PartialEq`'s value comparison (two handles onto equal
/// JSON must hash the same to be usable as hashmap keys, which hash through
/// `Opaque: Eq + Hash`).
/// Object hashing is order-insensitive (XOR-combine each entry's own
/// hash) to agree with `serde_json::Value`'s own `PartialEq` on `Map`, which
/// (backed by `indexmap` under this workspace's `preserve_order` feature)
/// already compares as a set of pairs, not a sequence. Array hashing stays
/// order-sensitive, matching array equality.
impl std::hash::Hash for JsonHandle {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        hash_json_value(self.value(), state);
    }
}

fn hash_json_value<H: std::hash::Hasher>(v: &serde_json::Value, state: &mut H) {
    use std::hash::Hash as _;
    use std::hash::Hasher as _;
    match v {
        serde_json::Value::Null => 0u8.hash(state),
        serde_json::Value::Bool(b) => {
            1u8.hash(state);
            b.hash(state);
        }
        serde_json::Value::Number(n) => {
            2u8.hash(state);
            // Number derives Hash directly (this workspace doesn't enable
            // its arbitrary_precision feature), so this stays consistent
            // with equality, including its float arm,
            // which hashes +0.0 and -0.0 alike to agree with their PartialEq.
            n.hash(state);
        }
        serde_json::Value::String(s) => {
            3u8.hash(state);
            s.hash(state);
        }
        serde_json::Value::Array(items) => {
            4u8.hash(state);
            items.len().hash(state);
            for item in items {
                hash_json_value(item, state);
            }
        }
        serde_json::Value::Object(map) => {
            5u8.hash(state);
            let mut acc: u64 = 0;
            for (k, v) in map {
                let mut entry_hasher = std::collections::hash_map::DefaultHasher::new();
                k.hash(&mut entry_hasher);
                hash_json_value(v, &mut entry_hasher);
                acc ^= entry_hasher.finish();
            }
            acc.hash(state);
        }
    }
}

#[cfg(test)]
mod tests;
