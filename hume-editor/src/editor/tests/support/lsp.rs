//! Messages and failures of a language server.

/// Extracts and parses the `params` payload back out of a scripted
/// `publishDiagnostics` notification `Message`, for tests that call
/// `ingest_publish_diagnostics`/`dispatch_lsp_action` directly rather than
/// through `drain_lsp`'s batch loop (needed to exercise two separate ingest
/// calls in sequence (batch coalescing would otherwise collapse two
/// same-drain publishes into one before ingest ever saw the first), or to
/// republish outside the initial drain).
pub(in crate::editor::tests) fn params_of(
    msg: hume_lsp::codec::Message,
) -> lsp_types::PublishDiagnosticsParams {
    match msg {
        hume_lsp::codec::Message::Notification { params, .. } => {
            serde_json::from_value(params).unwrap()
        }
        other => panic!("expected a Notification, got {other:?}"),
    }
}

/// A worker-thread panic as `hume-lsp`'s reader thread would raise it.
pub(crate) fn lsp_reader_panic() -> hume_platform::worker_panic::WorkerPanic {
    hume_platform::worker_panic::WorkerPanic {
        thread: "hume-lsp-reader".into(),
        location: Some("hume-lsp/src/transport.rs:150:9".into()),
        message: "bad frame".into(),
        backtrace: None,
    }
}
