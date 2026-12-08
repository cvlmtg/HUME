//! Steel's requests and notifications: routed among the buffer's servers
//! when sent, serialized for each one, and answered through a [`Delivery`]
//! whose callback runs once every server it went to has answered, failed or
//! timed out. `lsp-request!` and `lsp-request-all!` are the two ways a
//! delivery calls back ([`RequestMode`]); everything else is shared.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rustc_hash::FxHashMap;

use hume_core::{BufferId, Severity};
use hume_editing::text::BufferText;
use hume_engine::pipeline::EngineView;
use hume_lsp::backend::ServerId;
use hume_lsp::client::{Outcome, RequestMeta};
use hume_lsp::codec::RequestId;
use hume_rope::position_encoding::{PositionEncoding, char_range_to_wire_range, char_to_wire};
use hume_scripting::host::{SupersedeKey, SupersedeKeys, TrackedHold};
use hume_scripting::json::WireOrigin;
use hume_scripting::{
    DocSpan, LspErrKind, Params, PendingLspNotify, PendingLspRequest, RequestMode, RequestParams,
    RouteSpec, ScriptCall, ScriptValue, ServerRef, WhenUnavailable,
};

use super::route::{Routed, route};
use super::{ResponseAnchor, per_encoding};
use crate::editor::EditorState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::editor) struct DeliveryId(u64);

/// Why a request has no result, from one server or from all of them.
enum SlotError {
    /// The server answered with a JSON-RPC error.
    Response { code: i64, message: String },
    /// No answer came before the deadline.
    TimedOut,
    /// The server stopped or crashed before it answered.
    Stopped,
    /// No server could take the request, or the named one is not attached
    /// and running.
    Unavailable(String),
    /// The params could not be serialized for the server.
    Unsent(String),
}

impl SlotError {
    /// `(kind, message, code)`: the `'kind` a caller tells a request no
    /// server could take from one that failed, its message, and a server's
    /// own error code.
    fn parts(self) -> (LspErrKind, String, Option<i64>) {
        match self {
            SlotError::Response { code, message } => (LspErrKind::Server, message, Some(code)),
            SlotError::TimedOut => (LspErrKind::Timeout, "timed out".to_string(), None),
            SlotError::Stopped => (
                LspErrKind::Stopped,
                "server stopped before answering".to_string(),
                None,
            ),
            SlotError::Unavailable(message) => (LspErrKind::Unavailable, message, None),
            SlotError::Unsent(message) => (LspErrKind::Unsent, message, None),
        }
    }

    /// The message a Rust responder reports.
    fn describe(self) -> String {
        match self.parts() {
            (_, message, Some(code)) => format!("{message} ({code})"),
            (_, message, None) => message,
        }
    }

    /// The `err` a callback receives.
    fn into_err(self) -> ScriptValue {
        let (kind, message, code) = self.parts();
        ScriptValue::LspErr {
            kind,
            message,
            code,
        }
    }
}

/// One server's part of a delivery.
struct Slot {
    server: ServerRef,
    state: SlotState,
}

/// Where one server's part of a delivery stands. A slot is sent with the
/// encoding its server negotiated, which its answer's positions are in.
enum SlotState {
    Waiting {
        request: RequestId,
        encoding: PositionEncoding,
    },
    Answered {
        value: serde_json::Value,
        encoding: PositionEncoding,
    },
    Failed(SlotError),
}

impl Slot {
    fn failed(server: ServerRef, error: SlotError) -> Self {
        Self {
            server,
            state: SlotState::Failed(error),
        }
    }

    fn waiting(&self) -> bool {
        matches!(self.state, SlotState::Waiting { .. })
    }
}

/// What a delivery calls back once its last slot is filled.
enum Responder {
    /// A Steel callback, given `(err result)` or `(err results)` by mode,
    /// and the request's hold on its `#:tracked` position, dropped once the
    /// callback has run or will never run.
    Script {
        callback: hume_scripting::Callback,
        tracked: Option<TrackedHold>,
    },
    /// A Rust closure, given the one server's answer or why it has none.
    Rust(RustResponder),
}

/// The Rust side of a [`Responder`]: runs once, with the answer's JSON as
/// the server sent it.
pub(in crate::editor) type RustResponder =
    Box<dyn FnOnce(&mut EditorState, &EngineView, Result<serde_json::Value, String>)>;

/// How [`EditorState::lsp_request_json`] delivers its answer.
#[derive(Default)]
pub(in crate::editor) struct RustDelivery {
    /// Deliver the answer even after the buffer's text changed: for a reply
    /// that carries no buffer position.
    pub(in crate::editor) allow_stale: bool,
    /// A later request under the same key cancels this one, whose
    /// responder is then never called.
    pub(in crate::editor) supersede: Option<EditorDeliveryKey>,
}

/// A supersede key of the editor's own requests. No script can name one,
/// so a script request never cancels the editor's, nor the reverse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::editor) enum EditorDeliveryKey {
    /// The selected completion candidate's documentation request.
    CompletionDoc,
}

/// The key a delivery is filed under for supersede-cancel. A script's key
/// is scoped to the buffer its request is about, so one key minted once
/// replaces each buffer's request without touching another's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::editor) enum DeliveryKey {
    Script(SupersedeKey, BufferId),
    Editor(EditorDeliveryKey),
}

/// One request's filing under its supersede key. The request is the key's
/// latest until another request is filed under the key or `lsp-cancel!`
/// retires it, and only the latest one's callback runs, whether its answer
/// is still in flight or already queued.
#[derive(Clone, Copy, Debug)]
pub(in crate::editor) struct SupersedeTicket {
    key: DeliveryKey,
    id: u64,
}

/// What a delivery needs beyond its members, whoever asked for it.
struct DeliverySpec {
    anchor: ResponseAnchor,
    method: String,
    mode: RequestMode,
    supersede: Option<SupersedeTicket>,
    responder: Responder,
}

/// A request in flight to one or more servers, and the responder waiting
/// for all of them.
struct Delivery {
    anchor: ResponseAnchor,
    responder: Responder,
    mode: RequestMode,
    supersede: Option<SupersedeTicket>,
    slots: Vec<Slot>,
}

/// Every delivery in flight. A server's answer finds its slot by scanning:
/// a handful of deliveries are in flight at once.
#[derive(Default)]
pub(in crate::editor) struct Deliveries {
    map: FxHashMap<DeliveryId, Delivery>,
    next: u64,
    /// [`Deliveries::clear`] keeps it, so a key a script still holds after
    /// a reload never names a new key.
    supersede_keys: SupersedeKeys,
    /// The id of each supersede key's latest request.
    latest: FxHashMap<DeliveryKey, u64>,
    next_ticket: u64,
}

/// What a server's answer did to the delivery waiting for it.
enum Fill {
    /// No delivery waits for the request; the outcome is handed back.
    Unknown(Outcome),
    /// The slot is filled and others still wait.
    Waiting,
    /// The slot was the delivery's last; the delivery is ready to finish.
    Complete(DeliveryId),
}

impl Deliveries {
    fn next_id(&mut self) -> DeliveryId {
        let did = DeliveryId(self.next);
        self.next += 1;
        did
    }

    /// Records `server`'s answer to `request` in the slot waiting for it.
    fn fill(&mut self, server: ServerId, request: RequestId, outcome: Outcome) -> Fill {
        let found = self.map.iter_mut().find_map(|(&did, delivery)| {
            let hit =
                delivery
                    .slots
                    .iter()
                    .enumerate()
                    .find_map(|(index, slot)| match &slot.state {
                        SlotState::Waiting {
                            request: waiting,
                            encoding,
                        } if slot.server.id == server && *waiting == request => {
                            Some((index, *encoding))
                        }
                        _ => None,
                    });
            hit.map(|(index, encoding)| (did, delivery, index, encoding))
        });
        let Some((did, delivery, index, encoding)) = found else {
            return Fill::Unknown(outcome);
        };
        delivery.slots[index].state = match outcome {
            Outcome::Ok(value) => SlotState::Answered { value, encoding },
            Outcome::Err(e) => SlotState::Failed(SlotError::Response {
                code: e.code,
                message: e.message,
            }),
            Outcome::TimedOut => SlotState::Failed(SlotError::TimedOut),
            Outcome::Stopped => SlotState::Failed(SlotError::Stopped),
        };
        if delivery.slots.iter().any(Slot::waiting) {
            Fill::Waiting
        } else {
            Fill::Complete(did)
        }
    }

    pub(in crate::editor) fn clear(&mut self) {
        self.map.clear();
        self.latest.clear();
    }

    /// Files a new request under `key`, making it the key's latest.
    fn file_under(&mut self, key: DeliveryKey) -> SupersedeTicket {
        self.next_ticket += 1;
        self.latest.insert(key, self.next_ticket);
        SupersedeTicket {
            key,
            id: self.next_ticket,
        }
    }

    /// Whether `ticket`'s request is still its key's latest.
    pub(in crate::editor) fn is_latest(&self, ticket: SupersedeTicket) -> bool {
        self.latest.get(&ticket.key) == Some(&ticket.id)
    }

    /// Forgets the keys of a closing buffer's requests.
    pub(in crate::editor) fn forget_buffer(&mut self, bid: BufferId) {
        self.latest
            .retain(|key, _| !matches!(key, DeliveryKey::Script(_, of) if *of == bid));
    }

    /// A key no earlier call returned.
    pub(in crate::editor) fn new_supersede_key(&mut self) -> SupersedeKey {
        self.supersede_keys.mint()
    }

    /// Retires `key`'s latest request and returns the delivery still in
    /// flight under it. A new request under the same key retires it first,
    /// so at most one delivery holds a key (for a script's, one per buffer).
    fn retire(&mut self, key: DeliveryKey) -> Option<DeliveryId> {
        self.latest.remove(&key);
        self.map
            .iter()
            .find(|(_, delivery)| delivery.supersede.is_some_and(|ticket| ticket.key == key))
            .map(|(&did, _)| did)
    }

    #[cfg(test)]
    pub(in crate::editor) fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(test)]
    pub(in crate::editor) fn waiting_requests(&self) -> usize {
        self.map
            .values()
            .flat_map(|delivery| &delivery.slots)
            .filter(|slot| slot.waiting())
            .count()
    }
}

impl EditorState {
    /// Sends one queued `lsp-request!`/`lsp-request-all!`. A request no
    /// server can take calls back at once with the reason; otherwise every
    /// member server gets its own serialization of the params, and one
    /// that cannot be serialized for fills its slot with the error.
    pub(in crate::editor) fn lsp_send_request(
        &mut self,
        view: &EngineView,
        req: PendingLspRequest,
    ) {
        let supersede =
            self.start_request(req.supersede.map(|key| DeliveryKey::Script(key, req.bid)));
        let members = match self.request_members(&req) {
            Ok(members) => members,
            Err(reason) => {
                self.fail_request(req, reason, supersede);
                return;
            }
        };
        let spec = DeliverySpec {
            anchor: ResponseAnchor {
                bid: req.bid,
                version: self.buffers.get(req.bid).text().version(),
                allow_stale: req.allow_stale,
                require_focus: req.require_focus,
            },
            method: req.method,
            mode: req.mode,
            supersede,
            responder: Responder::Script {
                callback: req.callback,
                tracked: req.tracked,
            },
        };
        if let Some(did) = self.begin_delivery(spec, members) {
            self.finish_delivery(view, did);
        }
    }

    /// Sends `method` with wire-form `params` to `server` alone, and calls
    /// `responder` with its answer. A server that [`route`] would not send
    /// `method` to for `bid` (not attached, not running, its list entry
    /// excluding the feature, or lacking the capability) sends nothing and
    /// never calls back, but the request under `delivery.supersede` is still
    /// cancelled.
    pub(in crate::editor) fn lsp_request_json(
        &mut self,
        bid: BufferId,
        server: hume_lsp::backend::ServerId,
        method: &str,
        params: serde_json::Value,
        delivery: RustDelivery,
        responder: RustResponder,
    ) {
        let supersede = self.start_request(delivery.supersede.map(DeliveryKey::Editor));
        let Some(server) = self.lsp.instances.server_ref(server) else {
            return;
        };
        let spec = RouteSpec {
            to: Some(server),
            ..RouteSpec::default()
        };
        let Ok(mut routed) = route(self, bid, Some(method), &spec) else {
            return;
        };
        let spec = DeliverySpec {
            anchor: ResponseAnchor {
                bid,
                version: self.buffers.get(bid).text().version(),
                allow_stale: delivery.allow_stale,
                require_focus: None,
            },
            method: method.to_string(),
            mode: RequestMode::Single,
            supersede,
            responder: Responder::Rust(responder),
        };
        let members = vec![Member::Send(routed.remove(0), params)];
        if let Some(did) = self.begin_delivery(spec, members) {
            // Nothing is in flight, so the responder has no answer to give.
            self.cancel_delivery(did);
        }
    }

    /// Cancels the script request `bid` has under `key`, for `lsp-cancel!`:
    /// in flight, or answered with its callback still queued.
    pub(in crate::editor) fn lsp_cancel(&mut self, bid: BufferId, key: SupersedeKey) {
        self.cancel_superseded(DeliveryKey::Script(key, bid));
    }

    /// Sends pending text changes, cancels the delivery filed under
    /// `supersede` and files the new request under it: the first step of
    /// every request, so a key's previous request is retired whether or not
    /// the new one reaches a server.
    fn start_request(&mut self, supersede: Option<DeliveryKey>) -> Option<SupersedeTicket> {
        self.lsp_flush_pending();
        supersede.map(|key| {
            self.cancel_superseded(key);
            self.lsp.deliveries.file_under(key)
        })
    }

    /// Sends to every member and files the delivery. `Some` when no member
    /// is waiting, so the caller completes it now.
    fn begin_delivery(&mut self, spec: DeliverySpec, members: Vec<Member>) -> Option<DeliveryId> {
        let anchor = spec.anchor;
        let did = self.lsp.deliveries.next_id();
        let deadline =
            self.clock.now() + Duration::from_millis(self.settings.lsp_request_timeout_ms as u64);
        let slots: Vec<Slot> = members
            .into_iter()
            .map(|member| match member {
                Member::Send(routed, json) => self.send_slot(&spec.method, routed, json, deadline),
                Member::Failed(server, error) => Slot::failed(server, error),
            })
            .collect();
        let complete = !slots.iter().any(Slot::waiting);
        self.lsp.deliveries.map.insert(
            did,
            Delivery {
                anchor,
                responder: spec.responder,
                mode: spec.mode,
                supersede: spec.supersede,
                slots,
            },
        );
        complete.then_some(did)
    }

    /// The servers `req` goes to, each with its params, or why none can
    /// take it.
    fn request_members(&self, req: &PendingLspRequest) -> Result<Vec<Member>, String> {
        if self.buffers.try_get(req.bid).is_none() {
            return Err(super::route::Unavailable::Closed.to_string());
        }
        let verb = req.mode.verb();
        let method = Some(req.method.as_str());
        match &req.params {
            RequestParams::Shared(params) => {
                let mut routed =
                    route(self, req.bid, method, &req.route).map_err(|u| u.to_string())?;
                if req.mode == RequestMode::Single {
                    routed.truncate(1);
                }
                let jsons = self.serialize_for(req.bid, params, &routed);
                Ok(routed
                    .into_iter()
                    .zip(jsons)
                    .map(|(r, json)| Member::new(r, json, verb))
                    .collect())
            }
            RequestParams::PerServer(pairs) => {
                let members: Vec<Member> = pairs
                    .iter()
                    .map(|(server, params)| {
                        let spec = RouteSpec {
                            to: Some(server.clone()),
                            ..req.route.clone()
                        };
                        match route(self, req.bid, method, &spec) {
                            Ok(mut routed) => {
                                let r = routed.remove(0);
                                let json = self
                                    .serialize_for(req.bid, params, std::slice::from_ref(&r))
                                    .remove(0);
                                Member::new(r, json, verb)
                            }
                            Err(u) => Member::Failed(
                                server.clone(),
                                SlotError::Unavailable(u.to_string()),
                            ),
                        }
                    })
                    .collect();
                let reasons: Option<Vec<&str>> = members
                    .iter()
                    .map(|member| match member {
                        Member::Failed(_, SlotError::Unavailable(reason)) => Some(reason.as_str()),
                        _ => None,
                    })
                    .collect();
                match reasons {
                    Some(reasons) => Err(reasons.join("; ")),
                    None => Ok(members),
                }
            }
        }
    }

    /// `params` as each of `routed` receives it, in order: reused whole
    /// when it holds no position, otherwise converted once per position
    /// encoding.
    fn serialize_for(
        &self,
        bid: BufferId,
        params: &Params,
        routed: &[Routed],
    ) -> Vec<Result<serde_json::Value, String>> {
        let doc = BufferDoc {
            bid,
            text: self.buffers.get(bid).text(),
            uri: self.buffer_positions.lsp.opened_uri(bid),
        };
        let mut by_encoding: Vec<(PositionEncoding, Result<serde_json::Value, String>)> =
            Vec::new();
        routed
            .iter()
            .map(|r| {
                per_encoding(&mut by_encoding, r.encoding, || {
                    serialize_params(&doc, r.encoding, params)
                })
                .clone()
            })
            .collect()
    }

    /// Sends `json` to `routed`; the slot it returns waits for the answer.
    fn send_slot(
        &mut self,
        method: &str,
        routed: Routed,
        json: serde_json::Value,
        deadline: Instant,
    ) -> Slot {
        let server = routed.server;
        let meta = RequestMeta {
            method: method.to_string(),
            deadline,
        };
        let Some(id) = self
            .lsp
            .send_request(server.id, method, json, meta, self.clock.now())
        else {
            let reason = format!("{} is not running", server.name);
            return Slot::failed(server, SlotError::Unavailable(reason));
        };
        Slot {
            server,
            state: SlotState::Waiting {
                request: id,
                encoding: routed.encoding,
            },
        }
    }

    /// Calls `req`'s callback for a request that reached no server: with an
    /// `'unavailable` error saying `reason` and no result, or with no error
    /// and an empty answer when it asked for `#:unavailable 'empty`. The
    /// call carries no anchor, so a focus move or an edit before it runs
    /// cannot drop the answer.
    fn fail_request(
        &mut self,
        req: PendingLspRequest,
        reason: String,
        supersede: Option<SupersedeTicket>,
    ) {
        let args = match (req.when_unavailable, req.mode) {
            (WhenUnavailable::Error, RequestMode::Single) => {
                vec![
                    SlotError::Unavailable(reason).into_err(),
                    ScriptValue::Bool(false),
                ]
            }
            (WhenUnavailable::Error, RequestMode::All) => vec![
                SlotError::Unavailable(reason).into_err(),
                ScriptValue::List(Vec::new()),
            ],
            (WhenUnavailable::Empty, RequestMode::Single) => vec![
                ScriptValue::Bool(false),
                ScriptValue::Json {
                    value: Arc::new(serde_json::Value::Null),
                    origin: WireOrigin::Local,
                },
            ],
            (WhenUnavailable::Empty, RequestMode::All) => {
                vec![ScriptValue::Bool(false), ScriptValue::List(Vec::new())]
            }
        };
        self.queue_lsp_callback(
            ScriptCall::new(req.callback, args),
            None,
            req.tracked,
            supersede,
        );
    }

    /// Hands `server`'s answer to `request` to the delivery waiting for it,
    /// and calls the delivery back when that was its last slot. Gives the
    /// outcome back when no delivery waits for the request.
    pub(in crate::editor::lsp) fn lsp_fill_slot(
        &mut self,
        view: &EngineView,
        server: ServerId,
        request: RequestId,
        meta: &RequestMeta,
        outcome: Outcome,
    ) -> Option<Outcome> {
        let timed_out = matches!(outcome, Outcome::TimedOut);
        let complete = match self.lsp.deliveries.fill(server, request, outcome) {
            Fill::Unknown(outcome) => return Some(outcome),
            Fill::Waiting => None,
            Fill::Complete(did) => Some(did),
        };
        if timed_out {
            self.report(Severity::Trace, format!("lsp: {} timed out", meta.method));
        }
        if let Some(did) = complete {
            self.finish_delivery(view, did);
        }
        None
    }

    /// Removes a complete delivery and queues its callback, unless its
    /// anchor no longer admits it.
    fn finish_delivery(&mut self, view: &EngineView, did: DeliveryId) {
        let Some(delivery) = self.lsp.deliveries.map.remove(&did) else {
            return;
        };
        if !self.anchor_admits(view, &delivery.anchor) {
            self.drop_delivery(delivery);
            return;
        }
        let (callback, tracked) = match delivery.responder {
            Responder::Script { callback, tracked } => (callback, tracked),
            Responder::Rust(respond) => {
                let slot = delivery
                    .slots
                    .into_iter()
                    .next()
                    .expect("a Rust responder's delivery has one slot");
                let result = match slot.state {
                    SlotState::Answered { value, .. } => Ok(value),
                    SlotState::Failed(error) => Err(error.describe()),
                    SlotState::Waiting { .. } => {
                        unreachable!("a delivery finishes only once no slot is waiting")
                    }
                };
                respond(self, view, result);
                return;
            }
        };
        let args = match delivery.mode {
            RequestMode::Single => {
                let slot = delivery
                    .slots
                    .into_iter()
                    .next()
                    .expect("a single-mode delivery has one slot");
                let (err, result) = slot_values(slot);
                vec![err, result]
            }
            RequestMode::All => {
                let results = delivery.slots.into_iter().map(|slot| {
                    let server = ScriptValue::Server(slot.server.clone());
                    let (err, result) = slot_values(slot);
                    ScriptValue::Hash(vec![("server", server), ("err", err), ("result", result)])
                });
                vec![
                    ScriptValue::Bool(false),
                    ScriptValue::List(results.collect()),
                ]
            }
        };
        self.queue_lsp_callback(
            ScriptCall::new(callback, args),
            Some(delivery.anchor),
            tracked,
            delivery.supersede,
        );
    }

    /// Retires supersede `key`'s latest request: its delivery in flight, if
    /// any, drops without calling back, and a callback it already queued
    /// never runs.
    pub(in crate::editor) fn cancel_superseded(&mut self, key: DeliveryKey) {
        if let Some(did) = self.lsp.deliveries.retire(key) {
            self.cancel_delivery(did);
        }
    }

    /// Drops `did` without calling it back.
    fn cancel_delivery(&mut self, did: DeliveryId) {
        if let Some(delivery) = self.lsp.deliveries.map.remove(&did) {
            self.drop_delivery(delivery);
        }
    }

    /// Ends a delivery whose responder will never be called: every request
    /// it still has in flight is cancelled, and its hold on a tracked
    /// position drops with it.
    fn drop_delivery(&mut self, delivery: Delivery) {
        for slot in delivery.slots {
            let SlotState::Waiting { request, .. } = slot.state else {
                continue;
            };
            if let Some((client, backend)) = self.lsp.client_and_backend(slot.server.id) {
                client.cancel(backend, request);
            }
        }
    }

    /// Sends one queued `lsp-notify!` to every server its route admits.
    pub(in crate::editor) fn lsp_send_notify(&mut self, notif: PendingLspNotify) {
        self.lsp_flush_pending();
        let routed = match route(self, notif.bid, Some(&notif.method), &notif.route) {
            Ok(routed) => routed,
            Err(u) => {
                self.report(Severity::Info, format!("lsp-notify!: {u}"));
                return;
            }
        };
        let jsons = self.serialize_for(notif.bid, &notif.params, &routed);
        for (r, json) in routed.into_iter().zip(jsons) {
            match json {
                Ok(params) => self.lsp_send_doc_notification(r.server.id, &notif.method, params),
                Err(e) => self.report(Severity::Error, format!("lsp-notify! params: {e}")),
            }
        }
    }
}

/// One server a request goes to with its params, or a server whose slot
/// fails before anything is sent.
enum Member {
    Send(Routed, serde_json::Value),
    Failed(ServerRef, SlotError),
}

impl Member {
    /// `routed` with its serialized params, or the failure to serialize
    /// them.
    fn new(routed: Routed, json: Result<serde_json::Value, String>, verb: &str) -> Self {
        match json {
            Ok(json) => Member::Send(routed, json),
            Err(e) => Member::Failed(
                routed.server,
                SlotError::Unsent(format!("{verb} params: {e}")),
            ),
        }
    }
}

/// The buffer a request is sent for, as its params are serialized: its
/// live text, and the URI its servers opened it under.
struct BufferDoc<'a> {
    bid: BufferId,
    text: &'a BufferText,
    uri: Option<&'a str>,
}

/// `params` as the JSON `encoding`'s server receives: every document
/// becomes `doc`'s URI, and every position and range a wire position or
/// range in `encoding`. Each must belong to `doc`'s buffer, and a position
/// must have been taken at its current text version.
fn serialize_params(
    doc: &BufferDoc<'_>,
    encoding: PositionEncoding,
    params: &Params,
) -> Result<serde_json::Value, String> {
    let (bid, text) = (doc.bid, doc.text);
    params.render(&mut |span| match span {
        DocSpan::Uri(uri) => {
            uri.check_names(bid)?;
            doc.uri
                .map(|uri| serde_json::Value::String(uri.to_string()))
                .ok_or_else(|| "the buffer is not open on a server".to_string())
        }
        DocSpan::Pos(pos) => pos.offset_in(bid, text).map(|offset| {
            hume_lsp::position::to_json_position(char_to_wire(text.rope(), offset, encoding))
        }),
        DocSpan::Range(range) => range.chars_in(bid, text).map(|chars| {
            hume_lsp::position::to_json_range(char_range_to_wire_range(
                text.rope(),
                chars,
                encoding,
            ))
        }),
    })
}

/// A slot as the `(err result)` pair a callback receives: one of the two
/// is `#f`. A result crosses as a handle tagged with the server that wrote
/// it, so the positions inside decode in its encoding; `null` is void.
fn slot_values(slot: Slot) -> (ScriptValue, ScriptValue) {
    let error = match slot.state {
        SlotState::Answered { value, encoding } => {
            return (
                ScriptValue::Bool(false),
                ScriptValue::Json {
                    value: Arc::new(value),
                    origin: WireOrigin::Server {
                        id: slot.server.id,
                        encoding,
                    },
                },
            );
        }
        SlotState::Failed(error) => error,
        SlotState::Waiting { .. } => {
            unreachable!("a delivery finishes only once no slot is waiting")
        }
    };
    (error.into_err(), ScriptValue::Bool(false))
}
