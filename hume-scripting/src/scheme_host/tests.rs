use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use std::sync::atomic::{AtomicU64, Ordering};

use hume_core::{BufferId, PaneRef};
use hume_platform::dirs::Dirs;
use hume_platform::path::display_form;
use hume_scheme::{Arity, Error, LibraryNamePart, Opaque};

use super::*;
use crate::attribution::{EntryId, PluginId};
use crate::host::EditorHost;
use crate::ids::ScriptPane;
use crate::run_state::EvalMode;
use crate::testing::null_host::{NullHost, RecordingInlineOutputHost};
use crate::testing::site_host::SiteHost;
use crate::testing::test_support::default_pane;
use crate::{Callback, ScriptCall, script_path_literal};

mod buffer_text;
mod buffers;
mod calls;
mod commands;
mod completion;
mod conversions;
mod decoding;
mod decorations;
mod dispatch;
mod editor;
mod edits;
mod entry;
mod fault_order;
mod fs;
mod gates;
mod hooks;
mod keys;
mod language_scripts;
mod libraries;
mod lsp;
mod panes;
mod plugins;
mod process;
mod registers;
mod resolvers;
mod runs;
mod settings;
mod syntax;
mod timers;
mod widgets;
#[cfg(windows)]
mod windows;

/// What a run of a [`SchemeHost`] ended in, and the effects it queued.
#[derive(Debug)]
struct Ran<T> {
    /// How the run ended.
    outcome: Result<T, Halted>,
    /// The effects the run queued, in order: all of them when it returned,
    /// only those a nested plugin activation that succeeded committed when
    /// it halted.
    effects: Vec<Effect>,
}

impl SchemeHost {
    /// What `outcome`, of a run that queued `effects`, ended in.
    fn ran(
        effects: Vec<QueuedEffect>,
        outcome: Result<hume_scheme::Rooted, Halted>,
    ) -> Ran<Rooted> {
        Ran {
            effects: take_effects(effects, outcome.is_err()),
            outcome: outcome.map(Rooted::from_scheme),
        }
    }

    /// Evaluates `source`, named `source_name` in reports, in the user's
    /// environment, as an `init.scm` session credited to the user, for at
    /// most `budget_ms` milliseconds of running Scheme.
    fn eval(
        &mut self,
        source_name: &str,
        source: &str,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Ran<Rooted> {
        self.eval_as(
            source_name,
            source,
            EvalSession::Init,
            Provenance::own(Owner::User),
            budget_ms,
            host,
        )
    }

    /// Evaluates `source` as [`SchemeHost::eval`] does, in a session of the
    /// kind `session`, credited to `provenance`.
    fn eval_as(
        &mut self,
        source_name: &str,
        source: &str,
        session: EvalSession,
        provenance: Provenance,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Ran<Rooted> {
        let mut effects = Vec::new();
        let outcome = self.eval_user(
            source_name,
            source,
            session,
            provenance,
            budget_ms,
            host,
            &mut effects,
        );
        Self::ran(effects, outcome)
    }

    /// Calls the procedure of `call` with its arguments, in a runtime
    /// session, for at most `budget_ms` milliseconds of running Scheme,
    /// credited to the code that handed the procedure over.
    fn call(&mut self, call: ScriptCall, budget_ms: u64, host: &mut dyn EditorHost) -> Ran<Rooted> {
        let (callback, args) = call.into_parts();
        let mut effects = Vec::new();
        let base = callback.provenance().clone();
        let outcome = self.call_within(
            callback.proc(),
            args,
            budget_ms,
            None,
            About::View(None),
            base,
            host,
            &mut effects,
        );
        Self::ran(effects, outcome)
    }
}

/// A clock a test moves forward by hand.
#[derive(Clone)]
struct TestClock {
    start: Instant,
    elapsed: Rc<Cell<Duration>>,
}

impl TestClock {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            elapsed: Rc::default(),
        }
    }

    fn advance(&self, by: Duration) {
        self.elapsed.set(self.elapsed.get() + by);
    }
}

impl ScriptClock for TestClock {
    fn now(&self) -> Instant {
        self.start + self.elapsed.get()
    }

    fn wall_now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_000_000) + self.elapsed.get()
    }
}

/// `(owner-code)`: 1 for the run of core code, 2 for the user's, 3 for a
/// plugin's.
fn owner_code(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Fixnum(match *ctx.provenance().owner {
        Owner::Core => 1,
        Owner::User => 2,
        Owner::Plugin(_) => 3,
    }))
}

/// `(sleep-waiting ms)`: sleeps `ms` milliseconds with the budget stopped.
fn sleep_waiting(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let Value::Fixnum(ms) = arguments[0] else {
        panic!("the tests pass a fixnum");
    };
    ctx.while_waiting(|| std::thread::sleep(Duration::from_millis(ms.unsigned_abs())));
    Ok(Value::Fixnum(ms))
}

/// `(behalf-code)`: 1 for the run of bundled code, 2 for the user's, 3 for a
/// plugin's, 4 for a command the user ran by hand.
fn behalf_code(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    use hume_core::{Behalf, ConfigOrigin};
    Ok(Value::Fixnum(match ctx.provenance().behalf {
        Behalf::Own(ConfigOrigin::Bundled) => 1,
        Behalf::Own(ConfigOrigin::User) => 2,
        Behalf::Own(ConfigOrigin::Plugin) => 3,
        Behalf::Hand => 4,
    }))
}

/// A callback a test native captured. Two are equal when they are the same
/// capture.
#[derive(Clone)]
struct Captured {
    id: u64,
    callback: Callback,
}

impl PartialEq for Captured {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Captured {}

impl std::hash::Hash for Captured {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Opaque for Captured {
    fn write(&self, out: &mut String) {
        out.push_str("#<captured>");
    }
}

/// `(capture arguments procedure)`: the callback for `procedure`, which
/// takes `arguments` arguments, as an opaque value.
fn capture(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    static CAPTURES: AtomicU64 = AtomicU64::new(0);
    let Value::Fixnum(count) = arguments[0] else {
        panic!("the tests pass a fixnum");
    };
    let callback = decode::callback(
        heap,
        arguments[1],
        "proc",
        usize::try_from(count).expect("the tests pass a count"),
        ctx,
    )?;
    let id = CAPTURES.fetch_add(1, Ordering::Relaxed);
    Ok(heap.alloc_opaque(Captured { id, callback }))
}

/// `(decode-json text)`: the JSON in `text` as Scheme data.
fn decode_json(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = text_of(heap, arguments[0]);
    let value: serde_json::Value = serde_json::from_str(&text).expect("the tests pass JSON");
    Ok(convert::json_value(heap, &value))
}

/// A handle onto the JSON in the text `arguments[0]`, as a response of a
/// server that counts positions in `encoding`.
fn server_handle(
    heap: &mut Heap,
    arguments: &[Value],
    encoding: hume_rope::position_encoding::PositionEncoding,
) -> Value {
    let text = text_of(heap, arguments[0]);
    let value: serde_json::Value = serde_json::from_str(&text).expect("the tests pass JSON");
    heap.alloc_opaque(crate::json::JsonHandle::server_for_test(value, encoding))
}

/// `(server-json text)`: a handle onto the JSON in `text`, as a response of a
/// server that counts positions in UTF-16 code units.
fn server_json(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let encoding = hume_rope::position_encoding::PositionEncoding::Utf16;
    Ok(server_handle(heap, arguments, encoding))
}

/// `(utf8-server-json text)`: as `server-json`, of a server that counts
/// positions in bytes.
fn utf8_server_json(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let encoding = hume_rope::position_encoding::PositionEncoding::Utf8;
    Ok(server_handle(heap, arguments, encoding))
}

/// The entry of the plugin the body and call natives run as.
fn entry() -> EntryId {
    EntryId::main(PluginId::parse("core:test-plugin").expect("a valid plugin id"))
}

/// `(mode-code)`: 1 for `Init`, 2 for `PluginLoad`, 3 for `PluginActivation`,
/// 4 for `Command`.
fn mode_code(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Fixnum(match ctx.mode() {
        EvalMode::Init => 1,
        EvalMode::PluginLoad => 2,
        EvalMode::PluginActivation => 3,
        EvalMode::Command => 4,
    }))
}

/// `(queue-effect! name)`: queues a sweep of the grammar `name`, an effect a
/// test tells apart by its name.
fn queue_effect(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = text_of(heap, arguments[0]);
    ctx.push_effect(Effect::GrammarSweep(name))
        .map_err(super::libraries::raise)?;
    Ok(Value::Unspecified)
}

/// `(begin-activation!)`: enters the body of the test plugin, as a plugin
/// activation does.
fn begin_activation(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    ctx.begin_body(entry());
    Ok(Value::Unspecified)
}

/// `(begin-activation-of! plugin)`: enters the body of the main entry of
/// `plugin`, as its activation does, leaving its state as it is.
fn begin_activation_of(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let plugin = PluginId::parse(&text_of(heap, arguments[0])).map_err(super::libraries::raise)?;
    ctx.begin_body(EntryId::main(plugin));
    Ok(Value::Unspecified)
}

/// `(attribution-depth)`: how many frames of attributed code are open.
fn attribution_depth(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(super::convert::integer(ctx.host.attribution().len()))
}

/// `source`, whose forms are expressions, run inside the test plugin's body,
/// which succeeds once they return; their last value is the run's.
fn in_body(source: &str) -> String {
    format!("(begin-activation!) (let ((value (begin {source}))) (finish-activation! #t) value)")
}

/// `(finish-activation! succeeded?)`: leaves the body `begin-activation!`
/// entered, committing its effects when it `succeeded?`.
fn finish_activation(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    ctx.end_body(matches!(arguments[0], Value::Bool(true)));
    Ok(Value::Unspecified)
}

/// `(enter-call-as-plugin!)`: enters a `call!` frame of the test plugin's
/// command, which the run leaves when it ends.
fn enter_call_as_plugin(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    ctx.host.enter_call(Rc::new(Owner::Plugin(entry())));
    Ok(Value::Unspecified)
}

/// `(activation-procedure)`: the procedure `(hume editor)` activates a plugin
/// entry with, which takes the plugin's name and its entry file or `#f`.
fn activation_procedure(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    Ok(heap.rooted(&ctx.procedure(|procedures| &procedures.activate_plugin)))
}

/// `(enter-paste-handler!)`: enters the frame of an `on-paste` handler, in
/// which the editor cannot be changed.
fn enter_paste_handler(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    ctx.host.enter_paste_handler_call(Rc::new(Owner::User));
    Ok(Value::Unspecified)
}

/// `(open-pane)`: a pane value of the buffer the editor has focused.
fn open_pane(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let pane = ctx
        .host
        .live()
        .map_err(super::libraries::raise)?
        .buffers()
        .focused_pane();
    Ok(heap.alloc_opaque(ScriptPane(pane)))
}

/// `(closed-pane)`: a pane value of a pane and a buffer no editor has open.
fn closed_pane(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(heap.alloc_opaque(ScriptPane(default_pane())))
}

/// `(stale-pane)`: a pane value of the focused buffer and a pane no editor
/// has open.
fn stale_pane(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let buffer = ctx
        .host
        .live()
        .map_err(super::libraries::raise)?
        .buffers()
        .focused_pane()
        .buffer();
    Ok(heap.alloc_opaque(ScriptPane(PaneRef::new(
        buffer,
        hume_core::PaneId::default(),
    ))))
}

/// `(open-server)`: a value naming a language server.
fn open_server(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(heap.alloc_opaque(crate::ServerRef {
        id: hume_lsp::backend::ServerId(4),
        name: hume_core::ServerName::parse("ra-lint").expect("a valid server name"),
    }))
}

/// `(open-range)`: a request's range of chars 1 to 3 of the text of the
/// buffer the editor has focused.
fn open_range(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let buffers = ctx.host.live().map_err(super::libraries::raise)?.buffers();
    let buffer = buffers.focused_pane().buffer();
    let text = buffers
        .live_text(buffer)
        .expect("the focused buffer is open");
    Ok(heap.alloc_opaque(crate::DocRange::new(buffer, &text, chars_1_to_3(&text))))
}

/// Chars 1 to 3 of `text`, as whole clusters.
fn chars_1_to_3(text: &hume_editing::text::BufferText) -> hume_rope::cluster::ClusterRange {
    text.covering(hume_rope::offset::ExclusiveRange::new(
        hume_rope::offset::CharOffset::new(1),
        hume_rope::offset::CharOffset::new(3),
    ))
    .expect("the range holds a cluster")
}

/// `(parsed-text)`: a value naming the text a text formatter's call parsed,
/// whose token is 9.
fn parsed_text(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(heap.alloc_opaque(crate::ids::ParsedText(hume_core::HostToken::from_script(9))))
}

/// `(register-prefix)`: the register the command body armed as its prefix,
/// as a string, or `#f` for none.
fn register_prefix(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(match ctx.current_register_prefix {
        Some(register) => Value::String(heap.alloc_string(register.to_string())),
        None => Value::Bool(false),
    })
}

/// A host over a test clock, whose interaction environment imports the
/// library `(test host)` of the natives above.
fn host() -> (SchemeHost, TestClock) {
    host_in(&Dirs::none())
}

/// [`host`] with `dirs` as HUME's directories.
fn host_in(dirs: &Dirs) -> (SchemeHost, TestClock) {
    let clock = TestClock::new();
    let mut host = SchemeHost::new(clock.clone(), dirs, &hume_core::OsWait::default());
    host.interpreter.define_library(
        &[
            LibraryNamePart::Identifier("test".into()),
            LibraryNamePart::Identifier("host".into()),
        ],
        &[
            HostNative::new("owner-code", Arity::Exactly(0), owner_code),
            HostNative::new("behalf-code", Arity::Exactly(0), behalf_code),
            HostNative::new("capture", Arity::Exactly(2), capture),
            HostNative::new("decode-json", Arity::Exactly(1), decode_json),
            HostNative::new("server-json", Arity::Exactly(1), server_json),
            HostNative::new("utf8-server-json", Arity::Exactly(1), utf8_server_json),
            HostNative::new("open-pane", Arity::Exactly(0), open_pane),
            HostNative::new("closed-pane", Arity::Exactly(0), closed_pane),
            HostNative::new("stale-pane", Arity::Exactly(0), stale_pane),
            HostNative::new("open-server", Arity::Exactly(0), open_server),
            HostNative::new("open-range", Arity::Exactly(0), open_range),
            HostNative::new("parsed-text", Arity::Exactly(0), parsed_text),
            HostNative::new("register-prefix", Arity::Exactly(0), register_prefix),
            HostNative::new("sleep-waiting", Arity::Exactly(1), sleep_waiting),
            HostNative::new("mode-code", Arity::Exactly(0), mode_code),
            HostNative::new("queue-effect!", Arity::Exactly(1), queue_effect),
            HostNative::new("begin-activation!", Arity::Exactly(0), begin_activation),
            HostNative::new("finish-activation!", Arity::Exactly(1), finish_activation),
            HostNative::new("attribution-depth", Arity::Exactly(0), attribution_depth),
            HostNative::new(
                "begin-activation-of!",
                Arity::Exactly(1),
                begin_activation_of,
            ),
            HostNative::new(
                "enter-call-as-plugin!",
                Arity::Exactly(0),
                enter_call_as_plugin,
            ),
            HostNative::new(
                "enter-paste-handler!",
                Arity::Exactly(0),
                enter_paste_handler,
            ),
            HostNative::new(
                "activation-procedure",
                Arity::Exactly(0),
                activation_procedure,
            ),
        ],
    );
    host.eval(
        "import",
        "(import (test host) (srfi 146 hash))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the test library imports");
    (host, clock)
}

/// A host with HUME's libraries and none of the tests', which has loaded
/// the runtime files the repository ships, in the order startup loads them.
fn shipped_host() -> SchemeHost {
    let dirs = Dirs {
        runtime: Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime")),
        ..Dirs::none()
    };
    let mut host = SchemeHost::new(TestClock::new(), &dirs, &hume_core::OsWait::default());
    let mut editor = crate::testing::recording_host::RecordingHost::new();
    for file in runtime_files() {
        host.eval_runtime(file, 10_000, &mut editor)
            .unwrap_or_else(|error| panic!("{file:?}: {}", error.message));
    }
    host
}

/// What `read` makes of the value of `source`, run as the user's code.
fn value_of<R>(host: &mut SchemeHost, source: &str, read: impl FnOnce(&Heap, Value) -> R) -> R {
    let rooted = host
        .eval_as(
            "test",
            source,
            EvalSession::Init,
            Provenance::own(Owner::User),
            1000,
            &mut NullHost,
        )
        .outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"));
    read_rooted(host, &rooted, read)
}

/// The callback `(capture arguments procedure)` makes, run as `provenance`.
fn captured_as(
    host: &mut SchemeHost,
    provenance: Provenance,
    arguments: usize,
    procedure: &str,
) -> Callback {
    let rooted = host
        .eval_as(
            "capture",
            &format!("(capture {arguments} {procedure})"),
            EvalSession::Init,
            provenance,
            1000,
            &mut NullHost,
        )
        .outcome
        .unwrap_or_else(|halted| panic!("{procedure:?} is not captured: {halted:?}"));
    read_rooted(host, &rooted, |heap, value| {
        heap.opaque::<Captured>(value)
            .expect("capture returns a captured callback")
            .callback
            .clone()
    })
}

/// [`captured_as`] for the user's code.
fn captured(host: &mut SchemeHost, arguments: usize, procedure: &str) -> Callback {
    captured_as(host, Provenance::own(Owner::User), arguments, procedure)
}

/// What `read` makes of the value `rooted` holds.
fn read_rooted<R>(host: &SchemeHost, rooted: &Rooted, read: impl FnOnce(&Heap, Value) -> R) -> R {
    let heap = host.interpreter.heap();
    let Held::Root(root) = rooted.held() else {
        panic!("a test's stand-in has no value in the heap");
    };
    read(heap, heap.rooted(root))
}

/// Calls the procedure `procedure`, which takes `args.len()` arguments, with
/// `args`, and asserts it returns `#t`.
fn assert_holds(host: &mut SchemeHost, procedure: &str, args: Vec<ScriptValue>) {
    let shown = format!("{args:?}");
    let callback = captured(host, args.len(), procedure);
    let rooted = host
        .call(ScriptCall::new(callback, args), 1000, &mut NullHost)
        .outcome
        .unwrap_or_else(|halted| panic!("{procedure} halts: {halted:?}"));
    let holds = read_rooted(host, &rooted, |_, value| matches!(value, Value::Bool(true)));
    assert!(holds, "{procedure} does not hold for {shown}");
}

fn fixnum(host: &mut SchemeHost, source: &str) -> i64 {
    value_of(host, source, |_, value| match value {
        Value::Fixnum(n) => n,
        other => panic!("{source:?} gives {other:?}, not a fixnum"),
    })
}

fn flonum(host: &mut SchemeHost, source: &str) -> f64 {
    value_of(host, source, |_, value| match value {
        Value::Flonum(x) => x,
        other => panic!("{source:?} gives {other:?}, not a flonum"),
    })
}

fn text_of(heap: &Heap, value: Value) -> String {
    match value {
        Value::String(string) => heap.string(string).to_str().into_owned(),
        other => panic!("{other:?} is not a string"),
    }
}

/// The strings of a proper list of strings.
fn strings(heap: &Heap, mut list: Value) -> Vec<String> {
    let mut items = Vec::new();
    while let Value::Pair(pair) = list {
        items.push(text_of(heap, heap.car(pair)));
        list = heap.cdr(pair);
    }
    items
}

/// A string's text, or `None` for `#f`.
fn text_or_false(heap: &Heap, value: Value) -> Option<String> {
    match value {
        Value::Bool(false) => None,
        value => Some(text_of(heap, value)),
    }
}

fn string_or_false(host: &mut SchemeHost, source: &str) -> Option<String> {
    value_of(host, source, text_or_false)
}

/// The names sorted, for comparing an export list with a table.
fn sorted<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut names: Vec<&'a str> = names.into_iter().collect();
    names.sort_unstable();
    names
}

fn halted(host: &mut SchemeHost, source: &str) -> Halted {
    host.eval("test", source, 1000, &mut NullHost)
        .outcome
        .expect_err("the source halts")
}

/// Asserts `source` evaluates to `#t`.
fn holds(host: &mut SchemeHost, source: &str) {
    assert!(
        value_of(host, source, |_, value| matches!(value, Value::Bool(true))),
        "{source} does not hold"
    );
}

/// The first line of the report of `source`, which an error ends.
fn refusal(host: &mut SchemeHost, source: &str) -> String {
    report_line(halted(host, source), source)
}

/// The first line of the report `halted`, which must be an error, that
/// `source` ended in.
fn report_line(halted: Halted, source: &str) -> String {
    let Halted::Error(report) = halted else {
        panic!("{source} ends in an error");
    };
    report
        .lines()
        .next()
        .expect("a report has a line")
        .to_owned()
}

/// The first line of the report of `source`, run as `init.scm`'s code on
/// `editor`, which an error ends.
fn init_refusal_on(host: &mut SchemeHost, editor: &mut dyn EditorHost, source: &str) -> String {
    let halted = host
        .eval("test", source, 1000, editor)
        .outcome
        .expect_err("the source is refused");
    report_line(halted, source)
}

/// The messages the runs so far logged, each an error.
fn errors(host: &mut SchemeHost) -> Vec<String> {
    host.take_pending_messages()
        .into_iter()
        .map(|(severity, text)| {
            assert_eq!(severity, hume_core::Severity::Error, "{text}");
            text
        })
        .collect()
}

/// The editor of the tests: its working directory is `dir`.
fn site(dir: &tempfile::TempDir) -> SiteHost {
    SiteHost::at(dir.path())
}

/// `source` run as the user's code in a runtime session on `editor`.
fn run_session_on(host: &mut SchemeHost, editor: &mut dyn EditorHost, source: &str) -> Ran<Rooted> {
    host.eval_as(
        "test",
        source,
        EvalSession::Runtime,
        Provenance::own(Owner::User),
        1000,
        editor,
    )
}

fn run_on(host: &mut SchemeHost, editor: &mut dyn EditorHost, source: &str) -> Rooted {
    run_session_on(host, editor, source)
        .outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"))
}

/// `source`'s value as text, run on `editor`.
fn text_on(host: &mut SchemeHost, editor: &mut dyn EditorHost, source: &str) -> Option<String> {
    let rooted = run_on(host, editor, source);
    read_rooted(host, &rooted, text_or_false)
}

fn holds_on(host: &mut SchemeHost, editor: &mut dyn EditorHost, source: &str) {
    let rooted = run_on(host, editor, source);
    assert!(
        read_rooted(host, &rooted, |_, value| matches!(value, Value::Bool(true))),
        "{source} does not hold"
    );
}

/// The first line of the report of `source`, which an error ends.
fn refusal_on(host: &mut SchemeHost, editor: &mut dyn EditorHost, source: &str) -> String {
    let halted = run_session_on(host, editor, source)
        .outcome
        .expect_err("the source halts");
    report_line(halted, source)
}

#[test]
fn a_run_reads_its_value_and_a_later_run_sees_its_definitions() {
    let (mut host, _) = host();
    assert_eq!(fixnum(&mut host, "(+ 1 2)"), 3);
    host.eval("define", "(define (double x) (* 2 x))", 1000, &mut NullHost)
        .outcome
        .expect("a definition evaluates");
    assert_eq!(fixnum(&mut host, "(double 21)"), 42);
}

#[test]
fn a_run_is_credited_to_the_provenance_it_is_given() {
    let (mut host, _) = host();
    let owned_by = |host: &mut SchemeHost, owner: Owner| {
        let rooted = host
            .eval_as(
                "test",
                "(owner-code)",
                EvalSession::Init,
                Provenance::own(owner),
                1000,
                &mut NullHost,
            )
            .outcome
            .expect("the native returns");
        read_rooted(host, &rooted, |_, value| match value {
            Value::Fixnum(n) => n,
            other => panic!("{other:?} is not a fixnum"),
        })
    };
    assert_eq!(owned_by(&mut host, Owner::Core), 1);
    assert_eq!(owned_by(&mut host, Owner::User), 2);
    assert_eq!(fixnum(&mut host, "(owner-code)"), 2);
}

#[test]
fn a_run_past_its_budget_is_interrupted_and_the_next_run_goes() {
    let (mut host, _) = host();
    let started = Instant::now();
    let outcome = host
        .eval("loop", "(let loop () (loop))", 1000, &mut NullHost)
        .outcome;
    assert_eq!(
        outcome,
        Err(Halted::Interrupted(
            "interrupted: ran past its 1000 ms budget".into()
        ))
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the budget took {:?}",
        started.elapsed()
    );
    assert_eq!(fixnum(&mut host, "(+ 1 2)"), 3);
}

#[test]
fn a_wait_a_native_reports_does_not_spend_the_budget() {
    let (mut host, _) = host();
    assert_eq!(fixnum(&mut host, "(sleep-waiting 1500)"), 1500);
}

#[test]
fn a_report_gives_the_message_the_irritants_and_the_position() {
    let (mut host, _) = host();
    let source = "(define a 1)\n(define b 2)\n\"e\u{301}\" (error \"bad\" 'x \"y\" 42)\n";
    let Halted::Error(report) = host
        .eval("named.scm", source, 1000, &mut NullHost)
        .outcome
        .expect_err("it raises")
    else {
        panic!("an error ends the run");
    };
    insta::assert_snapshot!(report, @r#"
    bad x "y" 42
    named.scm:3:5
    "é" (error "bad" 'x "y" 42)
    "#);
    // Four clusters precede the form, five chars do: the column shown is
    // the cluster one.
    assert_eq!(report.lines().nth(1), Some("named.scm:3:5"));
}

#[test]
fn an_irritant_past_the_limit_is_cut_and_marked() {
    let (mut host, _) = host();
    let Halted::Error(report) = halted(&mut host, "(error \"big\" (make-string 5000 #\\x))") else {
        panic!("an error ends the run");
    };
    insta::assert_snapshot!("long_irritant", report);
}

#[test]
fn the_irritants_of_an_error_share_one_limit() {
    let (mut host, _) = host();
    let Halted::Error(report) = halted(
        &mut host,
        "(let ((s (make-string 3000 #\\x))) (error \"m\" s s 'unreached))",
    ) else {
        panic!("an error ends the run");
    };
    // `m`, then the first irritant whole between its quotes, then the
    // second cut where the 4096 bytes end.
    let first_line = report.lines().next().expect("a report has a first line");
    assert_eq!(
        first_line.len(),
        "m ".len()
            + (3000 + 2)
            + " ".len()
            + (4096 - (3000 + 2))
            + hume_rope::width::ELLIPSIS.len()
    );
    assert!(first_line.ends_with(hume_rope::width::ELLIPSIS));
}

#[test]
fn an_error_with_no_positioned_entry_reports_no_location() {
    let (mut host, _) = host();
    let Halted::Error(report) = halted(&mut host, "nonesuch") else {
        panic!("an unbound variable ends the run");
    };
    assert_eq!(report.lines().count(), 1, "{report}");
}

#[test]
fn an_uncaught_non_error_object_reports_as_an_uncaught_exception() {
    let (mut host, _) = host();
    let Halted::Error(report) = halted(&mut host, "(raise 'boom)") else {
        panic!("an uncaught raise ends the run");
    };
    assert_eq!(report.lines().next(), Some("uncaught exception boom"));
}

#[test]
fn an_exit_that_reports_success_ends_the_run_as_one_that_returned() {
    let (mut host, _) = host();
    for source in ["(exit)", "(exit #t)", "(exit 0)", "(emergency-exit)"] {
        let ran = host.eval(
            "test",
            &format!("(queue-effect! \"kept\") {source} (queue-effect! \"unreached\")"),
            1000,
            &mut NullHost,
        );
        let value = ran
            .outcome
            .unwrap_or_else(|halted| panic!("{source} halts: {halted:?}"));
        assert!(
            read_rooted(&host, &value, |_, value| matches!(
                value,
                Value::Unspecified
            )),
            "{source}"
        );
        assert!(
            matches!(&ran.effects[..], [Effect::GrammarSweep(name)] if name == "kept"),
            "{source}: {:?}",
            ran.effects
        );
        assert!(host.take_pending_messages().is_empty(), "{source}");
        assert_eq!(fixnum(&mut host, "(+ 1 2)"), 3);
    }
}

#[test]
fn an_exit_with_any_other_status_ends_the_run_as_an_error_naming_it() {
    let (mut host, _) = host();
    for (source, message) in [
        ("(exit 3)", "exit: the script ended with status 3"),
        ("(exit -1)", "exit: the script ended with status -1"),
        ("(exit #f)", "exit: the script ended with a failure status"),
        ("(exit 'no)", "exit: the script ended with a failure status"),
        ("(emergency-exit 2)", "exit: the script ended with status 2"),
    ] {
        let ran = host.eval(
            "test",
            &format!("(queue-effect! \"dropped\") {source}"),
            1000,
            &mut NullHost,
        );
        assert_eq!(ran.outcome.err(), Some(Halted::Error(message.to_owned())));
        assert!(ran.effects.is_empty(), "{source}: {:?}", ran.effects);
        assert_eq!(fixnum(&mut host, "(+ 1 2)"), 3);
    }
}

#[test]
fn an_exit_inside_a_called_procedure_ends_the_call_by_its_status() {
    let (mut host, _) = host();
    let succeeds = captured(
        &mut host,
        0,
        "(lambda () (queue-effect! \"kept\") (exit) 1)",
    );
    let ran = host.call(ScriptCall::new(succeeds, Vec::new()), 1000, &mut NullHost);
    assert!(ran.outcome.is_ok());
    assert_eq!(ran.effects.len(), 1);
    let fails = captured(
        &mut host,
        0,
        "(lambda () (queue-effect! \"dropped\") (exit 2))",
    );
    let ran = host.call(ScriptCall::new(fails, Vec::new()), 1000, &mut NullHost);
    assert_eq!(
        ran.outcome.err(),
        Some(Halted::Error(
            "exit: the script ended with status 2".to_owned()
        ))
    );
    assert!(ran.effects.is_empty());
}

#[test]
fn the_unfinished_line_ends_with_the_run_whatever_the_outcome() {
    for source in [
        "(display \"x\") (error \"e\")",
        "(display \"x\") (exit 1)",
        "(display \"x\") (let loop () (loop))",
    ] {
        let (mut host, _) = host();
        host.eval("test", source, 1000, &mut NullHost)
            .outcome
            .expect_err("the run halts");
        assert_eq!(
            host.take_pending_messages(),
            [(Severity::Trace, "x".to_string())],
            "{source}"
        );
        assert_eq!(fixnum(&mut host, "(+ 1 2)"), 3);
    }
}

#[test]
fn output_and_error_text_become_messages_in_the_order_written() {
    let (mut host, _) = host();
    host.eval(
        "test",
        "(write-string \"a\\nb\" (current-output-port)) \
         (write-string \"c\\n\" (current-error-port))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the writes do not raise");
    assert_eq!(
        host.take_pending_messages(),
        [
            (Severity::Trace, "a".to_string()),
            (Severity::Trace, "b".to_string()),
            (Severity::Error, "c".to_string()),
        ]
    );
    host.eval(
        "test",
        "(display \"tail\") (newline) (newline) (display \"end\")",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the writes do not raise");
    assert_eq!(
        host.take_pending_messages(),
        [
            (Severity::Trace, "tail".to_string()),
            (Severity::Trace, String::new()),
            (Severity::Trace, "end".to_string()),
        ]
    );
}

#[test]
fn the_clock_the_host_was_given_sets_the_time_scripts_read() {
    let (mut host, clock) = host();
    let jiffy = fixnum(&mut host, "(current-jiffy)");
    let second = flonum(&mut host, "(current-second)");
    clock.advance(Duration::from_secs(2));
    assert_eq!(fixnum(&mut host, "(current-jiffy)") - jiffy, 2_000_000_000);
    assert_eq!(flonum(&mut host, "(current-second)") - second, 2.0);
}

#[test]
fn the_jiffy_epoch_is_the_creation_of_the_host() {
    let clock = TestClock::new();
    clock.advance(Duration::from_secs(5));
    let mut host = SchemeHost::new(clock.clone(), &Dirs::none(), &hume_core::OsWait::default());
    assert!(fixnum(&mut host, "(current-jiffy)") < 1_000_000_000);
    assert_eq!(flonum(&mut host, "(current-second)"), 1_000_005.0);
}

#[test]
fn the_command_line_and_environment_are_the_process() {
    let (mut host, _) = host();
    let arguments: Vec<String> = std::env::args_os()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let command_line = value_of(&mut host, "(command-line)", strings);
    assert_eq!(command_line, arguments);

    // Windows stores the search path as `Path`, and the list keeps that name.
    let (path_name, path) = std::env::vars()
        .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
        .expect("the test process has a search path");
    assert_eq!(
        string_or_false(&mut host, "(get-environment-variable \"PATH\")"),
        Some(path.clone())
    );
    assert_eq!(
        string_or_false(
            &mut host,
            "(get-environment-variable \"NO_SUCH_VARIABLE_FOR_TEST\")"
        ),
        None
    );
    let listed = string_or_false(
        &mut host,
        &format!("(cond ((assoc {path_name:?} (get-environment-variables)) => cdr) (else #f))"),
    );
    assert_eq!(listed, Some(path));
}

#[test]
fn reading_the_current_input_port_raises() {
    let (mut host, _) = host();
    assert!(matches!(halted(&mut host, "(read-char)"), Halted::Error(_)));
    assert_eq!(fixnum(&mut host, "(+ 1 2)"), 3);
}
