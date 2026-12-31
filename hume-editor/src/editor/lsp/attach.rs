//! The one place a buffer's server attachments change. A buffer's
//! attachments are a function of its language, its path, the registry, the
//! language's server lists, the instances a stop ended and whether the user
//! trusts its folder:
//! [`EditorState::lsp_reconcile_buffer`]
//! recomputes them from those inputs, and is called whenever one of them
//! changes. A server instance lives while some buffer is attached to it:
//! every funnel here ends by stopping the instances its detaches left
//! unreferenced, so no instance outlives its last attachment.

use std::path::PathBuf;

use rustc_hash::FxHashSet;

use hume_core::{BufferId, FeatureFilter, ListTier, LspFeature, ServerName, Severity};
use hume_engine::pipeline::EngineView;
use hume_lsp::backend::ServerId;
use hume_platform::path::AbsolutePath;
use hume_scripting::{LspServerTarget, PendingLspServerOp};

use super::LspState;
use super::ReconcilePhase;
use super::document::{Attachment, OpenedAs};
use super::registry::{RegistryWrite, RootCache};
use crate::editor::buffer::{EditorView, ViewLabel};
use crate::editor::event::EditorEvent;
use crate::editor::trust::TrustedRoot;
use crate::editor::{Editor, EditorState};

/// Whether a detach fires `OnLspDetach`/`OnDiagnosticsChanged`. A buffer
/// being closed does not: its handlers would run after the buffer is gone,
/// and `OnBufferClose` already announces it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Announce {
    Hooks,
    BufferClosing,
}

/// What one reconcile run carries from buffer to buffer: the instances its
/// detaches left to stop, the workspace roots already resolved, and the
/// `(name, root)` pairs that failed to start, so a server that cannot start
/// is reported once for the run.
#[derive(Default)]
struct Pass {
    retired: Vec<ServerId>,
    announced: Vec<(BufferId, ServerId)>,
    roots: RootCache,
    failed: FxHashSet<(ServerName, PathBuf)>,
}

/// Whether an `:lsp-stop`-style op leaves its servers stopped or starts
/// them again.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ServerOp {
    Stop,
    Restart,
}

impl ServerOp {
    fn verb(self) -> &'static str {
        match self {
            ServerOp::Stop => "stop",
            ServerOp::Restart => "restart",
        }
    }

    fn past(self) -> &'static str {
        match self {
            ServerOp::Stop => "stopped",
            ServerOp::Restart => "restarted",
        }
    }
}

/// What a buffer's language plans for it.
struct Planned {
    /// The servers, stopped ones included, in order.
    servers: Vec<(ServerName, FeatureFilter)>,
    root: AbsolutePath,
    /// What the servers are told the buffer is.
    opened: OpenedAs,
}

/// One server a buffer should be attached to, before its instance is
/// looked up or spawned.
struct Wanted {
    name: ServerName,
    root: TrustedRoot,
    filter: FeatureFilter,
}

impl EditorState {
    /// Brings `bid`'s attachments in line with what its language plans:
    /// detaches (with `didClose`) every attachment the plan no longer
    /// names, attaches (with `didOpen`) every planned server it lacks,
    /// spawning an instance for a `(name, root)` none serves yet, updates a
    /// kept attachment's filter, and orders the attachments as planned. A
    /// buffer with no path or no language plans nothing. A change to the
    /// `languageId` or URI the servers were told (a language or path
    /// change) closes the document first, so every server reopens it as
    /// the new one.
    pub(in crate::editor) fn lsp_reconcile_buffer(&mut self, view: &EngineView, bid: BufferId) {
        let mut pass = Pass::default();
        self.lsp_reconcile_one(view, bid, &mut pass);
        self.lsp_stop_unreferenced(view, pass.retired);
    }

    /// [`Self::lsp_reconcile_buffer`] for every open buffer. Returns the
    /// `(buffer, server)` attachments it announced, by a fresh attach or a
    /// filter change.
    pub(in crate::editor) fn lsp_reconcile_all(
        &mut self,
        view: &EngineView,
    ) -> Vec<(BufferId, ServerId)> {
        let bids: Vec<BufferId> = self.buffers.iter().map(|(bid, _)| bid).collect();
        let mut pass = Pass::default();
        for bid in bids {
            self.lsp_reconcile_one(view, bid, &mut pass);
        }
        self.lsp_stop_unreferenced(view, pass.retired);
        pass.announced
    }

    /// Detaches every server from `bid`, with `didClose`, for a buffer about
    /// to be closed: no per-server hook fires for it.
    pub(in crate::editor) fn lsp_buffer_closing(&mut self, view: &EngineView, bid: BufferId) {
        let mut retired = Vec::new();
        self.lsp_detach_all(view, bid, Announce::BufferClosing, &mut retired);
        self.lsp_stop_unreferenced(view, retired);
        self.lsp.deliveries.forget_buffer(bid);
    }

    /// Stops `target`'s servers: every buffer attached to one detaches from
    /// it, and the instance stops. Returns the `(name, root)` of each
    /// instance stopped, with its id.
    fn lsp_stop_targets(
        &mut self,
        view: &EngineView,
        target: &LspServerTarget,
    ) -> Vec<((ServerName, PathBuf), ServerId)> {
        let sids: Vec<ServerId> = match target {
            LspServerTarget::Server(sid) => vec![*sid],
            LspServerTarget::Buffer(bid) => self.buffer_positions.lsp.servers(*bid).collect(),
            LspServerTarget::Name(name) => self.lsp.instances.ids_named(name),
        };
        let mut stopped = Vec::new();
        for sid in sids {
            if let Some(instance) = self.lsp.instances.get(sid) {
                stopped.push((
                    (instance.name.clone(), instance.client.root().to_path_buf()),
                    sid,
                ));
            }
            for bid in self.buffer_positions.lsp.buffers_of(sid) {
                self.lsp_detach(view, bid, sid, Announce::Hooks);
            }
            self.lsp_stop_instance(view, sid);
        }
        stopped
    }

    /// Clears the stopped mark of the instances `target` names, so the next
    /// reconcile starts them: the mark a stop of a value's instance left,
    /// every root of a name, or the servers a buffer's language plans for
    /// it. Returns the marks it cleared.
    fn lsp_unstop(&mut self, target: &LspServerTarget) -> Vec<(ServerName, PathBuf)> {
        let cleared: Vec<(ServerName, PathBuf)> = match target {
            LspServerTarget::Server(sid) => self
                .lsp
                .stopped
                .iter()
                .filter(|&(_, stopped)| stopped == sid)
                .map(|(key, _)| key.clone())
                .collect(),
            LspServerTarget::Name(name) => self
                .lsp
                .stopped
                .keys()
                .filter(|(stopped, _)| stopped == name)
                .cloned()
                .collect(),
            LspServerTarget::Buffer(bid) => self
                .lsp_planned(*bid, &mut RootCache::default())
                .into_iter()
                .flat_map(|planned| {
                    let root = planned.root.to_path_buf();
                    planned
                        .servers
                        .into_iter()
                        .map(move |(name, _)| (name, root.clone()))
                })
                .filter(|key| self.lsp.stopped.contains_key(key))
                .collect(),
        };
        for key in &cleared {
            self.lsp.stopped.remove(key);
        }
        cleared
    }

    /// Every `(buffer, server)` attachment whose server is `Running`.
    pub(in crate::editor) fn lsp_running_attachments(&self) -> Vec<(BufferId, ServerId)> {
        self.buffers
            .iter()
            .flat_map(|(bid, _)| {
                self.buffer_positions
                    .lsp
                    .servers(bid)
                    .map(move |sid| (bid, sid))
            })
            .filter(|&(_, sid)| self.lsp.instances.is_running(sid))
            .collect()
    }

    /// Queues `OnLspAttach` for `bid` and `sid` once `sid` is `Running`; a
    /// server still starting fires it for every attached buffer when its
    /// handshake completes.
    pub(in crate::editor) fn queue_lsp_attach(&mut self, bid: BufferId, sid: ServerId) {
        if !self.lsp.instances.is_running(sid) {
            return;
        }
        if let Some(server) = self.lsp.instances.server_ref(sid) {
            self.queue_event(EditorEvent::OnLspAttach {
                buffer: bid,
                server,
            });
        }
    }

    /// Queues `OnInlayHintsRefresh` for every buffer `sid` gives inlay hints
    /// to: what its `workspace/inlayHint/refresh` asks for.
    pub(in crate::editor) fn lsp_refresh_inlay_hints(&mut self, sid: ServerId) {
        let Some(server) = self.lsp.instances.server_ref(sid) else {
            return;
        };
        for bid in self.buffer_positions.lsp.buffers_of(sid) {
            if self.lsp_handles(bid, sid, hume_core::LspFeature::InlayHints) {
                self.queue_event(EditorEvent::OnInlayHintsRefresh {
                    buffer: bid,
                    server: server.clone(),
                });
            }
        }
    }

    fn lsp_reconcile_one(&mut self, view: &EngineView, bid: BufferId, pass: &mut Pass) {
        if self.lsp.reconcile == ReconcilePhase::Suspended {
            return;
        }
        let Some(planned) = self.lsp_planned(bid, &mut pass.roots) else {
            self.lsp_detach_all(view, bid, Announce::Hooks, &mut pass.retired);
            return;
        };
        let opened = planned.opened;
        let mut servers = planned.servers;
        servers.retain(|(name, _)| {
            !self
                .lsp
                .stopped
                .contains_key(&(name.clone(), planned.root.to_path_buf()))
        });
        let trusted = if servers.is_empty() {
            None
        } else {
            self.trusted_root(bid, &planned.root)
        };
        let wanted: Vec<Wanted> = trusted.map_or_else(Vec::new, |root| {
            servers
                .into_iter()
                .map(|(name, filter)| Wanted {
                    name,
                    root: root.clone(),
                    filter,
                })
                .collect()
        });
        if self
            .buffer_positions
            .lsp
            .opened_as(bid)
            .is_some_and(|current| *current != opened)
        {
            self.lsp_detach_all(view, bid, Announce::Hooks, &mut pass.retired);
        }

        let attached: Vec<ServerId> = self.buffer_positions.lsp.servers(bid).collect();
        for sid in attached {
            let still_wanted = self.lsp.instances.get(sid).is_some_and(|inst| {
                wanted
                    .iter()
                    .any(|w| w.name == inst.name && w.root.path() == inst.client.root())
            });
            if !still_wanted {
                self.lsp_detach(view, bid, sid, Announce::Hooks);
                pass.retired.push(sid);
            }
        }

        let mut order = Vec::with_capacity(wanted.len());
        for w in wanted {
            let Some(sid) = self.lsp_instance_for(&w, &mut pass.failed) else {
                continue;
            };
            match self.buffer_positions.lsp.filter_of(bid, sid) {
                None => {
                    self.lsp_attach(bid, sid, w.filter, &opened);
                    pass.announced.push((bid, sid));
                }
                Some(filter) if filter != w.filter => {
                    self.lsp_set_filter(bid, sid, w.filter);
                    pass.announced.push((bid, sid));
                }
                Some(_) => {}
            }
            order.push(sid);
        }
        self.buffer_positions.lsp.reorder(bid, &order);
    }

    /// The workspace root `bid`'s servers start at, `None` when its language
    /// plans none.
    pub(in crate::editor) fn lsp_root_of(&self, bid: BufferId) -> Option<AbsolutePath> {
        self.lsp_planned(bid, &mut RootCache::default())
            .filter(|planned| !planned.servers.is_empty())
            .map(|planned| planned.root)
    }

    /// What `bid`'s language plans for it; `None` for a buffer with no
    /// language or no path that converts to a URI, which attaches to nothing.
    fn lsp_planned(&self, bid: BufferId, roots: &mut RootCache) -> Option<Planned> {
        let buf = self.buffers.try_get(bid)?;
        let path = buf.path()?;
        let lang = buf.language?;
        let uri = self.lsp_doc_uri(bid)?;
        let language = self.config.languages.name_of(lang);
        let opened = OpenedAs {
            language_id: self.config.languages.lsp_language_id_of(lang).to_owned(),
            uri: uri.as_str().to_owned(),
        };
        let home = self.home();
        let root = roots.root_for(
            self.config.languages.roots_of(lang),
            path,
            &self.cwd,
            |dir| home.takes_no_answer(dir),
        );
        let servers = self
            .lsp
            .registry
            .plan(language)
            .into_iter()
            .map(|p| (p.name.clone(), p.filter))
            .collect();
        Some(Planned {
            servers,
            root,
            opened,
        })
    }

    /// The instance serving `wanted`, spawning it if none does. `None` when
    /// it fails to start, which is reported the first time it fails in a
    /// run (`failed` holds the ones that already did).
    fn lsp_instance_for(
        &mut self,
        wanted: &Wanted,
        failed: &mut FxHashSet<(ServerName, PathBuf)>,
    ) -> Option<ServerId> {
        let LspState {
            registry,
            instances,
            backend,
            ..
        } = &mut self.lsp;
        if let Some(sid) = instances.find(&wanted.name, wanted.root.path()) {
            return Some(sid);
        }
        let key = (wanted.name.clone(), wanted.root.path().to_path_buf());
        if failed.contains(&key) {
            return None;
        }
        let config = registry.get(&wanted.name)?;
        let spawned = instances
            .spawn(
                backend.as_mut(),
                &wanted.name,
                config,
                &wanted.root,
                self.dirs.search_path.as_deref(),
                self.clock.now(),
            )
            .map_err(|e| format!("lsp: {e}"));
        match spawned {
            Ok(sid) => Some(sid),
            Err(msg) => {
                failed.insert(key);
                self.report(Severity::Error, msg);
                None
            }
        }
    }

    /// Attaches `bid` to `sid`. Flushes `bid`'s queued changes to the
    /// servers already attached first, so `sid`, which starts from the
    /// `didOpen` text, never receives a change that text already contains.
    fn lsp_attach(
        &mut self,
        bid: BufferId,
        sid: ServerId,
        filter: FeatureFilter,
        opened: &OpenedAs,
    ) {
        self.lsp_flush_buffer(bid);
        self.lsp_did_open_to(bid, sid, opened);
        self.buffer_positions
            .lsp
            .push(bid, Attachment::new(sid, filter), opened);
        self.lsp_attachment_live(bid, sid);
    }

    /// Announces `sid`'s attachment to `bid` and pulls its diagnostics, once
    /// `sid` is `Running`.
    pub(in crate::editor) fn lsp_attachment_live(&mut self, bid: BufferId, sid: ServerId) {
        self.queue_lsp_attach(bid, sid);
        self.lsp_pull_diagnostics_from(bid, sid);
    }

    /// A kept attachment's new filter. A filter that no longer admits
    /// diagnostics drops what that server published for `bid`; one that
    /// admits them again shows them from the server's next publish, or from
    /// a pull when it has not pushed. The attachment's trigger tables are
    /// emptied by the change, so `OnLspAttach` fires again for plugins to
    /// register what the new filter admits.
    fn lsp_set_filter(&mut self, bid: BufferId, sid: ServerId, filter: FeatureFilter) {
        self.buffer_positions.lsp.set_filter(bid, sid, filter);
        self.lsp_attachment_live(bid, sid);
        if !filter.admits(LspFeature::Diagnostics)
            && self
                .buffer_positions
                .diagnostics
                .remove_source_for_buffer(sid, bid)
        {
            self.queue_event(EditorEvent::OnDiagnosticsChanged { buffer: bid });
        }
    }

    /// Detaches `bid` from `sid` and leaves the instance running: the
    /// funnel calling this stops it once no buffer uses it.
    fn lsp_detach(&mut self, view: &EngineView, bid: BufferId, sid: ServerId, announce: Announce) {
        self.lsp_flush_buffer(bid);
        self.lsp_did_close_to(bid, sid);
        if !self.buffer_positions.lsp.remove(bid, sid) {
            return;
        }
        let dropped = self
            .buffer_positions
            .diagnostics
            .remove_source_for_buffer(sid, bid);
        if self
            .input
            .completion_owner()
            .is_some_and(|(_, owner)| owner == bid)
        {
            self.dismiss_completion(view);
        }
        if announce == Announce::BufferClosing {
            return;
        }
        if dropped {
            self.queue_event(EditorEvent::OnDiagnosticsChanged { buffer: bid });
        }
        if let Some(server) = self.lsp.instances.server_ref(sid) {
            self.queue_event(EditorEvent::OnLspDetach {
                buffer: bid,
                server,
            });
        }
    }

    fn lsp_detach_all(
        &mut self,
        view: &EngineView,
        bid: BufferId,
        announce: Announce,
        retired: &mut Vec<ServerId>,
    ) {
        let sids: Vec<ServerId> = self.buffer_positions.lsp.servers(bid).collect();
        for sid in sids {
            self.lsp_detach(view, bid, sid, announce);
            retired.push(sid);
        }
    }

    fn lsp_stop_unreferenced(&mut self, view: &EngineView, candidates: Vec<ServerId>) {
        for sid in candidates {
            if !self.buffer_positions.lsp.referenced(sid) {
                self.lsp_stop_instance(view, sid);
            }
        }
    }

    /// Shuts `sid` down and forgets it. Every request it still owes an
    /// answer completes first, a landed response with its own outcome and
    /// the rest as stopped, so no callback outlives its server.
    fn lsp_stop_instance(&mut self, view: &EngineView, sid: ServerId) {
        let now = self.clock.now();
        let LspState {
            instances,
            backend,
            publishes,
            ..
        } = &mut self.lsp;
        let Some(mut instance) = instances.remove(sid) else {
            return;
        };
        publishes.forget_server(sid);
        instance.client.begin_shutdown(backend.as_mut(), now);
        let (completed, _actions) = instance.client.take_completed(backend.as_mut(), now);
        let pending = instance.client.drain_pending();
        backend.shutdown(sid);
        for (id, meta, outcome) in completed {
            self.lsp_dispatch_completed(view, sid, id, meta, outcome);
        }
        for (id, meta, outcome) in pending {
            self.lsp_dispatch_completed(view, sid, id, meta, outcome);
        }
    }
}

impl Editor {
    /// `op` as a batch of one, for tests driving a single op.
    #[cfg(test)]
    pub(in crate::editor) fn apply_lsp_server_op(&mut self, op: PendingLspServerOp) {
        self.apply_lsp_server_ops(vec![op]);
    }

    /// Applies `ops` in order. Registry changes (registration, list) take
    /// effect at once, but buffers are reconciled to them once per run of
    /// them, before the next op that is not one and after the last, so a
    /// server a later op in the run drops is never started. An unregister
    /// stops the name's running servers where it falls in the run, so a
    /// register of the same name after it spawns a fresh one.
    pub(in crate::editor) fn apply_lsp_server_ops(&mut self, ops: Vec<PendingLspServerOp>) {
        let mut unreconciled = false;
        for op in ops {
            let registry_change = match &op {
                PendingLspServerOp::Register(_)
                | PendingLspServerOp::Unregister { .. }
                | PendingLspServerOp::SetLanguageServers { .. } => true,
                PendingLspServerOp::Stop { .. }
                | PendingLspServerOp::Restart { .. }
                | PendingLspServerOp::ShowStatus { .. } => false,
            };
            if !registry_change && std::mem::take(&mut unreconciled) {
                self.state.lsp_reconcile_all(&self.view);
            }
            unreconciled |= registry_change;
            self.apply_lsp_server_op_unreconciled(op);
        }
        if unreconciled {
            self.state.lsp_reconcile_all(&self.view);
        }
        self.report_config_drift();
    }

    /// Warns once for each running server whose registration differs from
    /// the process it runs: a registration reaches a server only when it
    /// next spawns.
    fn report_config_drift(&mut self) {
        let LspState {
            instances,
            registry,
            ..
        } = &mut self.state.lsp;
        for name in instances.take_new_drift(registry) {
            self.report(
                Severity::Warning,
                format!(
                    "lsp: '{name}' was registered with a different command, arguments, \
                     environment or settings; the running server keeps what it started \
                     with until :lsp-restart {name}"
                ),
            );
        }
    }

    /// `op`'s own effect, leaving buffers to be reconciled to a registry
    /// change by the caller.
    fn apply_lsp_server_op_unreconciled(&mut self, op: PendingLspServerOp) {
        match op {
            PendingLspServerOp::Register(reg) => {
                let name = reg.name.clone();
                let write = self
                    .state
                    .lsp
                    .registry
                    .register(reg.name, reg.config, reg.origin);
                match write {
                    RegistryWrite::Shadowed => {
                        self.state.report_shadowed(
                            "register-lsp-server!",
                            format_args!("'{name}' registration"),
                        );
                        return;
                    }
                    RegistryWrite::Replaced => self.report(
                        Severity::Trace,
                        format!("register-lsp-server!: replaced registration for '{name}'"),
                    ),
                    RegistryWrite::Unregistered => {}
                }
                self.state.lsp.forget_stopped(&name);
            }
            PendingLspServerOp::Unregister { name, origin } => {
                if self.state.lsp.registry.unregister(&name, origin) == RegistryWrite::Shadowed {
                    self.state.report_shadowed(
                        "unregister-lsp-server!",
                        format_args!("'{name}' registration"),
                    );
                    return;
                }
                self.state
                    .lsp_stop_targets(&self.view, &LspServerTarget::Name(name.clone()));
                self.state.lsp.forget_stopped(&name);
            }
            PendingLspServerOp::SetLanguageServers {
                language,
                tier,
                origin,
                entries,
                ..
            } => {
                let sets = entries.is_some();
                let op = match tier {
                    ListTier::Explicit => "set-language-servers!",
                    ListTier::Default => "set-default-language-servers!",
                };
                let hidden =
                    self.state
                        .lsp
                        .registry
                        .set_list(language.clone(), tier, origin, entries);
                if sets && hidden {
                    self.state
                        .report_shadowed(op, format_args!("'{language}' server list"));
                }
            }
            PendingLspServerOp::Stop { target } => {
                self.stop_servers(&target, ServerOp::Stop);
            }
            PendingLspServerOp::Restart { target, .. } => {
                self.stop_servers(&target, ServerOp::Restart);
            }
            PendingLspServerOp::ShowStatus { pane } => {
                match crate::editor::commands::FocusedPane::checked(&self.state, &self.view, pane) {
                    Ok(fp) => {
                        let content = self.lsp_status_text();
                        self.open_read_only_view(
                            fp,
                            &ViewLabel::editor(EditorView::LspStatus),
                            &content,
                            Some(hume_rope::line::ContentLine::new(0)),
                        );
                    }
                    Err(e) => self.report(Severity::Error, format!("lsp-show-status!: {e}")),
                }
            }
        }
    }

    /// Stops `target`'s servers and reports what `op` did. A restart
    /// reconciles the buffers they were attached to, which starts their
    /// servers again.
    fn stop_servers(&mut self, target: &LspServerTarget, op: ServerOp) {
        if self.report_unknown_target(target) {
            return;
        }
        let stopped = self.state.lsp_stop_targets(&self.view, target);
        let n = if op == ServerOp::Restart {
            let mut ended: Vec<(ServerName, PathBuf)> =
                stopped.into_iter().map(|(key, _)| key).collect();
            for key in self.state.lsp_unstop(target) {
                if !ended.contains(&key) {
                    ended.push(key);
                }
            }
            self.state.lsp_reconcile_all(&self.view);
            ended.len()
        } else {
            let n = stopped.len();
            self.state.lsp.stopped.extend(stopped);
            n
        };
        let text = if n == 0 {
            format!("lsp: no matching server to {}", op.verb())
        } else {
            format!("lsp: {} {n} server(s)", op.past())
        };
        self.report(Severity::Info, text);
    }

    /// Reports a name target that is neither registered nor running, and
    /// says whether it did.
    fn report_unknown_target(&mut self, target: &LspServerTarget) -> bool {
        let LspServerTarget::Name(name) = target else {
            return false;
        };
        let known = self.state.lsp.registry.contains(name)
            || !self.state.lsp.instances.ids_named(name).is_empty();
        if !known {
            self.report(Severity::Error, format!("lsp: no server named '{name}'"));
        }
        !known
    }
}
