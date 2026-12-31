use hume_core::{BufferId, BufferTarget, PaneRef};
use hume_scripting::{ScriptValue, ServerRef};

use super::*;

/// One sample per variant. A `const` slice is impossible because variants
/// carry `String`/`serde_json::Value` payloads. Field values are distinctive (not defaults) so the shape tests
/// below can tell fields apart if `into_script_args` ever swaps two of them.
fn all_variants() -> Vec<EditorEvent> {
    let buffer = BufferId::default();
    let [pane] = hume_core::fresh_ids();
    let target = PaneRef::new(buffer, pane);
    vec![
        EditorEvent::OnBufferOpen { buffer },
        EditorEvent::OnBufferClose {
            buffer,
            language: None,
            folder: None,
        },
        EditorEvent::OnBufferSave { buffer },
        EditorEvent::OnBufferEnter { target },
        EditorEvent::OnFocusGained,
        EditorEvent::OnTrustChanged,
        EditorEvent::OnModeChanged {
            from: Mode::Insert,
            to: Mode::Normal,
        },
        EditorEvent::OnLanguageSet {
            buffer,
            language: Some("rust".into()),
        },
        EditorEvent::OnLspAttach {
            buffer,
            server: sample_server(),
        },
        EditorEvent::OnLspDetach {
            buffer,
            server: sample_server(),
        },
        EditorEvent::OnDiagnosticsChanged { buffer },
        EditorEvent::OnInlayHintsRefresh {
            buffer,
            server: sample_server(),
        },
        EditorEvent::OnViewportChanged {
            target,
            lines: crate::editor::geometry::ShownLines {
                visible: hume_rope::offset::ExclusiveRange::new(
                    hume_rope::line::ContentLine::new(3),
                    hume_rope::line::ContentLine::new(42),
                ),
                headers: Default::default(),
            },
        },
        EditorEvent::OnTriggerChar {
            target,
            ch: '.',
            source: "lsp".to_string(),
        },
        EditorEvent::OnCompletionAccept {
            target,
            item: hume_scripting::json::JsonHandle::new(serde_json::json!({"label": "foo"})),
        },
        EditorEvent::OnOptionChanged {
            key: "lsp-diagnostics-on-insert-line".to_string(),
            value: OptionValue::Bool(true),
        },
        EditorEvent::OnLspNotification {
            server: sample_server(),
            method: "custom/event".to_string(),
            params: std::sync::Arc::new(serde_json::json!({"x": 1})),
            origin: hume_scripting::json::WireOrigin::Local,
        },
        EditorEvent::OnTextChanged {
            buffer,
            changes: None,
        },
        EditorEvent::OnUndoHistoryChanged { buffer },
        EditorEvent::OnSyntaxChanged { buffer },
    ]
}

/// A server value, for the variants that carry one.
fn sample_server() -> ServerRef {
    ServerRef {
        id: hume_lsp::backend::ServerId(7),
        name: hume_core::ServerName::parse("rust-analyzer").expect("valid name"),
    }
}

/// Every variant, queued or held, has a name, that name is in
/// `EVENT_NAMES`, and the two lists are the same length with no duplicates.
#[test]
fn every_variant_has_a_name_and_matches_the_known_names_table() {
    let held = HeldEvent::OnBeforeBufferSave {
        target: BufferTarget::buffer_only(BufferId::default()),
    };
    let names: Vec<&str> = all_variants()
        .iter()
        .map(|e| e.name())
        .chain([held.name(), ON_PASTE])
        .collect();

    for name in &names {
        assert!(
            EVENT_NAMES.contains(name),
            "{name} is returned by name() but missing from EVENT_NAMES"
        );
    }

    assert_eq!(
        EVENT_NAMES.len(),
        names.len(),
        "EVENT_NAMES and the variant list have drifted apart in length"
    );

    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        names.len(),
        "two variants share the same script name"
    );
}

/// The `(name, args)` rows of the table under `header` in `page`, `args`
/// counted in the first form of the row's cell at `args_cell`.
fn hook_table_rows(page: &str, header: &str, args_cell: usize) -> Vec<(String, usize)> {
    page.lines()
        .skip_while(|line| *line != header)
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .map(|line| {
            let cells: Vec<&str> = line.trim_matches('|').split(" | ").collect();
            let name = cells[0].trim().trim_matches('`').to_owned();
            let form = cells[args_cell]
                .split('`')
                .nth(1)
                .unwrap_or_else(|| panic!("{name}: no code span in {:?}", cells[args_cell]));
            let args = form.trim_matches(['(', ')']).split_whitespace().count();
            (name, args)
        })
        .collect()
}

/// Each hook table of the manual lists every event once, with the arg
/// count its handlers are called with.
#[test]
fn the_manual_hook_tables_list_every_event_with_its_args() {
    let tables = [
        (
            "reference/plugin-api/hooks.md",
            include_str!("../../../../user-manual/docs/reference/plugin-api/hooks.md"),
            "| Hook | Arguments | Fires when |",
            1,
        ),
        (
            "writing-plugins/hooks.md",
            include_str!("../../../../user-manual/docs/writing-plugins/hooks.md"),
            "| Hook | Lambda args | Fires when |",
            1,
        ),
    ];
    let mut events: Vec<(String, usize)> = EVENT_SHAPES
        .iter()
        .map(|(name, shape)| ((*name).to_owned(), shape.args))
        .collect();
    events.sort();
    for (path, page, header, args_cell) in tables {
        let mut listed = hook_table_rows(page, header, args_cell);
        listed.sort();
        assert_eq!(listed, events, "{path}");
    }
}

/// Every event's declared arg count is the one its own `into_script_args`
/// produces, it is about a buffer when it names one and only then, and only
/// the held event is marked held.
#[test]
fn every_event_declares_the_args_it_passes_and_its_subject() {
    for event in all_variants() {
        let name = event.name();
        let subject = match event.handle() {
            Some(_) => EventSubject::Buffer,
            None => EventSubject::Editor,
        };
        let args = event.into_script_args().len();
        assert_eq!(
            event_shape(name),
            Some(EventShape {
                args,
                held: false,
                subject
            }),
            "{name}"
        );
    }
    let held = HeldEvent::OnBeforeBufferSave {
        target: BufferTarget::buffer_only(BufferId::default()),
    };
    let name = held.name();
    let args = held.into_script_args().len();
    assert_eq!(
        event_shape(name),
        Some(EventShape {
            args,
            held: true,
            subject: EventSubject::Buffer
        })
    );
    assert_eq!(
        event_shape(ON_PASTE),
        Some(EventShape {
            args: 3,
            held: false,
            subject: EventSubject::Buffer
        })
    );
    assert_eq!(EVENT_SHAPES.len(), EVENT_NAMES.len());
    assert_eq!(event_shape("on-no-such-event"), None);
}

// ── into_script_args shape table ─────────────────────────────────────────────────
//
// Expected values are written by hand from the documented script contract,
// never derived from `into_script_args` itself. Swapping or dropping a field in
// a `into_script_args` match arm makes the matching row fail.

#[test]
fn buffer_only_events_carry_one_buffer_value() {
    let buffer = BufferId::default();
    for event in [
        EditorEvent::OnBufferOpen { buffer },
        EditorEvent::OnBufferClose {
            buffer,
            language: None,
            folder: None,
        },
        EditorEvent::OnBufferSave { buffer },
        EditorEvent::OnDiagnosticsChanged { buffer },
        EditorEvent::OnUndoHistoryChanged { buffer },
        EditorEvent::OnSyntaxChanged { buffer },
    ] {
        let label = format!("{event:?}");
        assert_eq!(
            event.into_script_args(),
            vec![ScriptValue::Buffer(buffer)],
            "{label} carries its buffer value alone"
        );
    }
}

/// `OnTextChanged` carries its buffer, then the hunks, or `None`
/// when the buffer could not say what changed.
#[test]
fn text_changed_carries_a_buffer_value_and_its_hunks() {
    let buffer = BufferId::default();
    let hunk = hume_editing::hunk::ChangeHunk {
        old_start: hume_rope::line::ContentLine::new(0),
        new_start: hume_rope::line::ContentLine::new(0),
        old_lines: vec!["a".to_owned()],
        new_lines: vec!["b".to_owned()],
        words: None,
    };
    let args = EditorEvent::OnTextChanged {
        buffer,
        changes: Some(vec![hunk.clone()]),
    }
    .into_script_args();
    assert_eq!(
        args,
        vec![ScriptValue::Buffer(buffer), ScriptValue::Hunks(vec![hunk]),]
    );

    let args = EditorEvent::OnTextChanged {
        buffer,
        changes: None,
    }
    .into_script_args();
    assert_eq!(args, vec![ScriptValue::Buffer(buffer), ScriptValue::ABSENT]);
}

/// `OnBufferEnter` carries a pane too, always `Some`, since a buffer only
/// "enters" by way of some pane showing it (unlike the buffer-only events
/// above, which have no pane of their own to name).
#[test]
fn on_buffer_enter_carries_its_pane() {
    let buffer = BufferId::default();
    let [pane_id] = hume_core::fresh_ids();
    let target = PaneRef::new(buffer, pane_id);
    let event = EditorEvent::OnBufferEnter { target };
    assert_eq!(event.into_script_args(), vec![ScriptValue::Pane(target)]);
}

/// `OnBeforeBufferSave` passes the pane that asked for the write as a pane
/// value, or the buffer value when the write was not asked for through a
/// pane showing the buffer.
#[test]
fn on_before_buffer_save_passes_its_pane_or_else_its_buffer() {
    let buffer = BufferId::default();
    let [pane_id] = hume_core::fresh_ids();
    let pane = PaneRef::new(buffer, pane_id);
    let through_pane = HeldEvent::OnBeforeBufferSave {
        target: pane.into(),
    };
    assert_eq!(
        through_pane.into_script_args(),
        vec![ScriptValue::Pane(pane)]
    );
    let through_none = HeldEvent::OnBeforeBufferSave {
        target: BufferTarget::buffer_only(buffer),
    };
    assert_eq!(
        through_none.into_script_args(),
        vec![ScriptValue::Buffer(buffer)]
    );
}

#[test]
fn on_focus_gained_carries_no_args() {
    assert_eq!(
        EditorEvent::OnFocusGained.into_script_args().len(),
        0,
        "on-focus-gained is payload-free: it sweeps every buffer, not one"
    );
}

#[test]
fn on_mode_change_passes_the_mode_names_as_symbols() {
    let event = EditorEvent::OnModeChanged {
        from: Mode::Insert,
        to: Mode::Normal,
    };
    assert_eq!(
        event.into_script_args(),
        vec![ScriptValue::Symbol("insert"), ScriptValue::Symbol("normal")]
    );
}

#[test]
fn on_language_set_carries_buffer_and_language_name() {
    let buffer = BufferId::default();
    let event = EditorEvent::OnLanguageSet {
        buffer,
        language: Some("python".into()),
    };
    assert_eq!(
        event.into_script_args(),
        vec![
            ScriptValue::Buffer(buffer),
            ScriptValue::String("python".to_owned())
        ]
    );
}

/// No language crosses as `""`, the value `get-buffer-option` returns and
/// `set-buffer-option!` accepts for the same state.
#[test]
fn on_language_set_with_no_language_sends_empty_string() {
    let buffer = BufferId::default();
    let event = EditorEvent::OnLanguageSet {
        buffer,
        language: None,
    };
    assert_eq!(
        event.into_script_args(),
        vec![
            ScriptValue::Buffer(buffer),
            ScriptValue::String(String::new())
        ]
    );
}

#[test]
fn on_lsp_attach_and_detach_carry_buffer_and_server() {
    let buffer = BufferId::default();
    for event in [
        EditorEvent::OnLspAttach {
            buffer,
            server: sample_server(),
        },
        EditorEvent::OnLspDetach {
            buffer,
            server: sample_server(),
        },
    ] {
        assert_eq!(
            event.into_script_args(),
            vec![
                ScriptValue::Buffer(buffer),
                ScriptValue::Server(sample_server())
            ]
        );
    }
}

/// A pane with no header rows hands its handler `'()` for them.
#[test]
fn on_viewport_change_carries_pane_line_range_and_header_lines() {
    let buffer = BufferId::default();
    let [pane_id] = hume_core::fresh_ids();
    let target = PaneRef::new(buffer, pane_id);
    let visible = hume_rope::offset::ExclusiveRange::new(
        hume_rope::line::ContentLine::new(3),
        hume_rope::line::ContentLine::new(42),
    );
    let event = EditorEvent::OnViewportChanged {
        target,
        lines: crate::editor::geometry::ShownLines {
            visible,
            headers: Default::default(),
        },
    };
    assert_eq!(
        event.into_script_args(),
        vec![
            ScriptValue::Pane(target),
            ScriptValue::LineRange(visible),
            ScriptValue::List(Vec::new())
        ]
    );
}

/// `char` is a script char, the type `on-next-char!` and `call!` char
/// operands use.
#[test]
fn on_trigger_char_sends_a_char() {
    let buffer = BufferId::default();
    let [pane_id] = hume_core::fresh_ids();
    let target = PaneRef::new(buffer, pane_id);
    let event = EditorEvent::OnTriggerChar {
        target,
        ch: '.',
        source: "lsp".to_string(),
    };
    assert_eq!(
        event.into_script_args(),
        vec![
            ScriptValue::Pane(target),
            ScriptValue::Char('.'),
            ScriptValue::String("lsp".to_owned())
        ]
    );
}

/// `OnCompletionAccept`'s item crosses as an opaque `JsonHandle` onto the
/// original JSON, not a hand-rolled conversion or a decoded hashmap.
#[test]
fn on_completion_accept_item_crosses_as_a_json_handle() {
    let buffer = BufferId::default();
    let [pane_id] = hume_core::fresh_ids();
    let target = PaneRef::new(buffer, pane_id);
    let item =
        hume_scripting::json::JsonHandle::new(serde_json::json!({"label": "foo", "kind": 3}));
    let event = EditorEvent::OnCompletionAccept {
        target,
        item: item.clone(),
    };
    assert_eq!(
        event.into_script_args(),
        vec![ScriptValue::Pane(target), ScriptValue::JsonHandle(item)]
    );
}

#[test]
fn on_lsp_notification_carries_server_method_and_params_handle() {
    let params = std::sync::Arc::new(serde_json::json!({"x": 1}));
    let origin = hume_scripting::json::WireOrigin::Local;
    let event = EditorEvent::OnLspNotification {
        server: sample_server(),
        method: "custom/event".to_string(),
        params: params.clone(),
        origin,
    };
    assert_eq!(
        event.into_script_args(),
        vec![
            ScriptValue::Server(sample_server()),
            ScriptValue::String("custom/event".to_owned()),
            ScriptValue::Json {
                value: params,
                origin
            }
        ]
    );
}

#[test]
fn on_option_change_carries_key_and_value_no_buffer_id() {
    let event = EditorEvent::OnOptionChanged {
        key: "lsp-diagnostics-on-insert-line".to_string(),
        value: OptionValue::Bool(true),
    };
    assert_eq!(
        event.into_script_args(),
        vec![
            ScriptValue::String("lsp-diagnostics-on-insert-line".to_owned()),
            ScriptValue::Setting(OptionValue::Bool(true))
        ],
        "payload is (key value), no buffer id"
    );
}

#[test]
fn on_option_change_passes_an_enum_value_as_its_name() {
    let event = EditorEvent::OnOptionChanged {
        key: "indent-style".to_string(),
        value: OptionValue::Str("soft".to_string()),
    };
    assert_eq!(
        event.into_script_args()[1],
        ScriptValue::Setting(OptionValue::Str("soft".to_string()))
    );
}
