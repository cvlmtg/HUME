//! Scripting-crate integration tests, split by builtin area. A sibling
//! crate root of `tests/unix/main.rs`'s own split. This file plays the
//! `main.rs` role: Cargo auto-discovers `tests/*.rs` and `tests/*/main.rs`
//! as integration-test targets, so the split keeps the binary name
//! `scripting` by living at `tests/scripting/main.rs` instead of renaming.

// Alias so this file can use `hume::` paths, matching the lib's own
// `extern crate self as hume`.
extern crate hume_editor as hume;

use hume::testing::MockHost;
use hume_core::{BindMode, BufferId};
use hume_platform::dirs::Dirs;
use hume_scripting::*;

fn host() -> SchemeHost {
    hume::testing::script_host(&Dirs::none())
}

/// The key that types `ch`, no modifier held.
fn key(ch: char) -> CanonicalKey {
    termina::event::KeyCode::Char(ch).into()
}

/// A host with the repo's real `(hume prelude)` loaded from `runtime/`, as
/// HUME loads it at startup, so these tests exercise the file plugin authors
/// get.
fn prelude_host(mock: &mut MockHost) -> SchemeHost {
    let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("hume-editor manifest dir has a parent")
        .join("runtime");
    let mut h = hume::testing::script_host(&Dirs {
        runtime: Some(runtime),
        ..Dirs::none()
    });
    h.eval_runtime(RuntimeFile::Library("prelude"), 10_000, mock)
        .expect("the prelude loads");
    h
}

/// The pane value a test hands a command when no editor is behind it: the
/// default pane on the default buffer.
fn default_pane_value() -> ScriptValue {
    ScriptValue::Pane(hume_core::PaneRef::new(
        BufferId::default(),
        hume_core::PaneId::default(),
    ))
}

mod call_and_hooks;
mod commands;
mod crash_course;
mod doc_examples;
mod keymap;
mod misc;
mod options;
mod registers_and_guards;
mod typed_commands_and_watchdog;
