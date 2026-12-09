use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::*;
use crate::types::{DocSpan, Params};
use serde_json::json;

fn hash_of(handle: &JsonHandle) -> u64 {
    let mut hasher = DefaultHasher::new();
    handle.hash(&mut hasher);
    hasher.finish()
}

/// Object key order affects neither equality nor hashing of two handles.
#[test]
fn handles_are_equal_and_hash_alike_whatever_the_key_order() {
    let a = JsonHandle::new(json!({"x": 1, "y": 2}));
    let b = JsonHandle::new(json!({"y": 2, "x": 1}));
    assert_eq!(a, b);
    assert_eq!(hash_of(&a), hash_of(&b));
}

/// `-0.0` and `0.0` compare equal under `serde_json::Number`'s `PartialEq`
/// but print as different strings, so a handle hashes a number by its
/// value.
#[test]
fn negative_zero_and_zero_handles_share_a_hash_key() {
    let a = JsonHandle::new(json!({"x": -0.0}));
    let b = JsonHandle::new(json!({"x": 0.0}));
    assert_eq!(a, b);
    assert_eq!(hash_of(&a), hash_of(&b));
}

/// A sub-handle produced by navigating a container must share its parent's
/// root `Arc` rather than cloning the subtree, the whole point of rooting
/// a handle instead of wrapping each navigation result independently.
#[test]
fn navigating_a_container_shares_the_root_arc() {
    let root = std::sync::Arc::new(json!({"a": {"b": 1}}));
    let Crossing::Handle(handle) = cross_root(&root, WireOrigin::Local) else {
        panic!("an object roots as a handle");
    };
    let Crossing::Handle(sub_handle) = handle
        .resolve(&[Seg::Key("a".into())])
        .expect("path resolves")
    else {
        panic!("expected a sub-handle for a container field");
    };
    assert!(
        std::sync::Arc::ptr_eq(&sub_handle.root, &root),
        "sub-handle must share the parent's root Arc, not clone the subtree"
    );
}

/// `resolve` on a scalar field crosses as the scalar, not as a handle.
#[test]
fn resolving_a_scalar_field_crosses_as_the_scalar() {
    let handle = JsonHandle::new(json!({"a": 5}));
    let result = handle
        .resolve(&[Seg::Key("a".into())])
        .expect("path resolves");
    assert!(matches!(result, Crossing::Scalar(value) if *value == json!(5)));
}

/// `resolve` names the failing path in its error.
#[test]
fn resolve_error_names_the_path() {
    let handle = JsonHandle::new(json!({"a": {}}));
    let err = handle
        .resolve(&[Seg::Key("a".into()), Seg::Key("missing".into())])
        .err()
        .expect("the path does not resolve");
    assert!(err.contains("$.a"), "got: {err}");
    assert!(err.contains("missing"), "got: {err}");
}

#[test]
fn contains_true_for_null_present_field() {
    let handle = JsonHandle::new(json!({"a": null}));
    assert!(handle.contains(&[Seg::Key("a".into())]));
}

#[test]
fn contains_false_for_absent_field() {
    let handle = JsonHandle::new(json!({"a": 1}));
    assert!(!handle.contains(&[Seg::Key("z".into())]));
}

// ── WireOrigin propagation ──────────────────────────────────────────────────

/// `JsonHandle::new`: every hand-built handle (a `json-parse` result, a
/// plugin's own hashmap) is untagged: `position_encoding` refuses.
#[test]
fn new_is_untagged() {
    let handle = JsonHandle::new(json!({"a": 1}));
    assert!(handle.position_encoding("test").is_err());
}

/// A server-tagged handle reports the encoding it was tagged with.
#[test]
fn server_for_test_reports_its_tagged_encoding() {
    let handle = JsonHandle::server_for_test(json!({"a": 1}), PositionEncoding::Utf8);
    assert_eq!(handle.position_encoding("test"), Ok(PositionEncoding::Utf8));
}

/// A child produced by `resolve` (`json-ref`'s implementation) inherits its
/// parent's tag.
#[test]
fn resolve_inherits_the_parent_tag() {
    let handle = JsonHandle::server_for_test(json!({"a": {"b": 1}}), PositionEncoding::Utf16);
    let Crossing::Handle(child) = handle
        .resolve(&[Seg::Key("a".into())])
        .expect("path resolves")
    else {
        panic!("a container field resolves to a handle");
    };
    assert_eq!(child.position_encoding("test"), Ok(PositionEncoding::Utf16));
}

/// A child produced by `lookup` (`json-ref-or`'s implementation) inherits
/// its parent's tag.
#[test]
fn lookup_inherits_the_parent_tag() {
    let handle = JsonHandle::server_for_test(json!({"a": {"b": 1}}), PositionEncoding::Utf8);
    let Some(Crossing::Handle(child)) = handle.lookup(&[Seg::Key("a".into())]) else {
        panic!("a container field looks up as a handle");
    };
    assert_eq!(child.position_encoding("test"), Ok(PositionEncoding::Utf8));
}

/// Every element `list_items` (`json-list`'s implementation) pulls out of an
/// array inherits the parent's tag.
#[test]
fn list_items_inherit_the_parent_tag() {
    let handle = JsonHandle::server_for_test(json!([{"a": 1}, {"b": 2}]), PositionEncoding::Utf16);
    for item in handle.list_items().expect("array") {
        let Crossing::Handle(child) = item else {
            panic!("an object element crosses as a handle");
        };
        assert_eq!(child.position_encoding("test"), Ok(PositionEncoding::Utf16));
    }
}

/// `indexed_child` (the Rust-side slice a `textDocument/completion` response
/// hands off) inherits the parent's tag.
#[test]
fn indexed_child_inherits_the_parent_tag() {
    let handle = JsonHandle::server_for_test(json!({"items": [{"a": 1}]}), PositionEncoding::Utf8);
    let child = handle
        .indexed_child(Some("items"), 0)
        .expect("path resolves");
    assert_eq!(child.position_encoding("test"), Ok(PositionEncoding::Utf8));
}

/// A buffer and its text, for `DocPos` values to name.
fn doc_buffer() -> (hume_core::BufferId, hume_editing::text::BufferText) {
    let buffer = slotmap::SlotMap::<hume_core::BufferId, ()>::with_key().insert(());
    (buffer, hume_editing::text::BufferText::from("0123456789\n"))
}

#[test]
fn render_encodes_each_position_in_place() {
    let (buffer, text) = doc_buffer();
    let pos = |offset| {
        DocSpan::Pos(crate::DocPos::new(
            buffer,
            &text,
            hume_rope::offset::CharOffset::new(offset),
        ))
    };
    let (first, second) = (pos(3), pos(9));
    let params = Params::Array(vec![
        Params::Json(serde_json::json!("x")),
        Params::Doc(first),
        Params::Object(vec![("at".to_string(), Params::Doc(second))]),
    ]);
    let mut seen = Vec::new();
    let json = params
        .render(&mut |span| {
            let DocSpan::Pos(pos) = span else {
                unreachable!("the test holds positions only")
            };
            let offset = pos.offset_in(buffer, &text)?.index();
            seen.push(offset);
            Ok(serde_json::json!({ "offset": offset }))
        })
        .unwrap();
    assert_eq!(
        json,
        serde_json::json!(["x", { "offset": 3 }, { "at": { "offset": 9 } }])
    );
    assert_eq!(seen, [3, 9]);
}

#[test]
fn render_fails_with_the_encoders_error() {
    let (buffer, text) = doc_buffer();
    let span = DocSpan::Pos(crate::DocPos::new(
        buffer,
        &text,
        hume_rope::offset::CharOffset::new(0),
    ));
    let params = Params::Array(vec![Params::Doc(span)]);
    let err = params
        .render(&mut |_| Err("position belongs to another buffer".to_string()))
        .unwrap_err();
    assert_eq!(err, "position belongs to another buffer");
}

/// A path builder that counts its calls and builds the root path.
fn counting_path(calls: &std::cell::Cell<usize>) -> impl FnOnce() -> Arc<[Seg]> + '_ {
    move || {
        calls.set(calls.get() + 1);
        Arc::from(Vec::new())
    }
}

#[test]
fn a_scalar_builds_no_path_and_a_container_builds_one_that_shares_the_root() {
    let root = Arc::new(json!({"container": {"b": 1}, "scalar": 5, "none": null}));
    let calls = std::cell::Cell::new(0);

    for scalar in [&root["scalar"], &root["none"]] {
        assert!(matches!(
            cross(scalar, &root, WireOrigin::Local, counting_path(&calls)),
            Crossing::Scalar(_)
        ));
    }
    assert_eq!(calls.get(), 0, "a scalar builds no path");

    let container = &root["container"];
    let Crossing::Handle(handle) =
        cross(container, &root, WireOrigin::Local, counting_path(&calls))
    else {
        panic!("a container crosses as a handle");
    };
    assert_eq!(calls.get(), 1);
    assert!(Arc::ptr_eq(&handle.root, &root));
}

#[test]
fn a_root_crosses_by_the_same_decision() {
    let object = Arc::new(json!({"a": 1}));
    let Crossing::Handle(handle) = cross_root(&object, WireOrigin::Local) else {
        panic!("an object crosses as a handle");
    };
    assert!(Arc::ptr_eq(&handle.root, &object));

    let scalar = Arc::new(json!(5));
    assert!(matches!(
        cross_root(&scalar, WireOrigin::Local),
        Crossing::Scalar(value) if *value == json!(5)
    ));
}
