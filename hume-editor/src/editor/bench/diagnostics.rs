//! `core:lsp`'s diagnostics reads, for `benches/lsp_diagnostics.rs`.

use std::path::Path;
use std::sync::Arc;

use hume_core::DiagSeverity;
use hume_lsp::backend::ServerId;
use hume_rope::line::ContentLine;
use hume_rope::position_encoding::PositionEncoding;

use super::{assert_setup_clean, plugin_editor};
use crate::editor::Editor;
use crate::editor::event::EditorEvent;
use crate::editor::lsp::diagnostics::StoredDiag;

/// The severities of a [`DiagnosticsBench`]'s diagnostics, one per line.
#[derive(Clone, Copy)]
pub enum DiagnosticsMix {
    /// An error on every line.
    Errors,
    /// Error, warning, info and hint on consecutive lines, in turn.
    AllSeverities,
}

/// An editor with `core:lsp` loaded on a buffer whose diagnostics store
/// holds one diagnostic per line, stored as a server's publish leaves them.
pub struct DiagnosticsBench {
    editor: Editor,
    bid: hume_core::BufferId,
}

/// The source `core:lsp` sets its diagnostic signs under.
const LSP_DIAGNOSTICS: &str = "lsp-diagnostics";

/// The command a [`DiagnosticsBench`]'s `init.scm` defines to read the
/// focused buffer's diagnostics and drop them.
const READ_DIAGNOSTICS: &str = "bench/read-diagnostics";

impl DiagnosticsBench {
    /// Opens a Rust file of `count` lines, which loads `core:lsp`, stores a
    /// diagnostic of the severity `mix` gives on each line, and runs
    /// `on-diagnostics-changed` and the read command once.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the hook sets no sign, or the
    /// setup logs an error.
    pub fn new(root: &Path, count: usize, mix: DiagnosticsMix) -> Self {
        let text: String = (0..count)
            .map(|n| format!("let value_{n} = {n};\n"))
            .collect();
        let init = format!(
            "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:lsp\")\n\
             (define-command! \"{READ_DIAGNOSTICS}\" \"Read the buffer's diagnostics.\"\n  \
             (lambda (pane) (buffer-diagnostics pane) #t))\n"
        );
        let mut editor = plugin_editor(root, &init, "diagnostics.rs", &text);
        editor.settle();
        let bid = editor.focused_buffer_id();
        let server = hume_scripting::ServerRef {
            id: ServerId(0),
            name: hume_core::ServerName::parse("bench").expect("a valid server name"),
        };
        let lines = editor.state.buffers.get(bid).text().lines();
        let diags = (0..count)
            .map(|n| {
                let start = lines.start(ContentLine::new(n)).offset();
                let message = format!("value_{n} is never read");
                let severity = match mix {
                    DiagnosticsMix::Errors => DiagSeverity::Error,
                    DiagnosticsMix::AllSeverities => DiagSeverity::ALL[n % DiagSeverity::ALL.len()],
                };
                StoredDiag {
                    start,
                    end: start.shift(3),
                    severity,
                    raw: Arc::new(serde_json::json!({
                        "range": {
                            "start": {"line": n, "character": 0},
                            "end": {"line": n, "character": 3},
                        },
                        "severity": severity.rank() + 1,
                        "message": message,
                    })),
                    message,
                    code: None,
                    source: None,
                    server: server.clone(),
                    encoding: PositionEncoding::Utf16,
                }
            })
            .collect();
        editor
            .state
            .buffer_positions
            .diagnostics
            .replace(server.id, bid, diags);
        let mut bench = Self { editor, bid };
        bench.publish();
        let signs = bench
            .editor
            .state
            .config
            .decorations
            .signs_for(LSP_DIAGNOSTICS, bid);
        assert!(!signs.is_empty(), "the hook set no sign");
        bench.read();
        assert_setup_clean(&bench.editor);
        bench
    }

    /// `on-diagnostics-changed` for the buffer, settled: `core:lsp` reads its
    /// diagnostics and sets its end-of-line summary and gutter signs.
    pub fn publish(&mut self) {
        self.editor
            .state
            .queue_event(EditorEvent::OnDiagnosticsChanged { buffer: self.bid });
        self.editor.settle();
    }

    /// One `buffer-diagnostics` call from a script, its result dropped.
    pub fn read(&mut self) {
        self.editor
            .execute_keymap_command(READ_DIAGNOSTICS, hume_core::Count::UNTYPED, false);
    }
}
