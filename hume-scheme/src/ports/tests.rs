use std::iter;
use std::rc::Rc;

use super::*;
use crate::error::Halt;
use crate::heap::{Heap, HeapRef};
use crate::interpreter::Interpreter;
use crate::symbol::SymbolTable;
use crate::testing::{InputLog, StreamLog, assert_bound, assert_values, detached, eval_error};
use crate::value::Value;

/// Each port procedure of the report, with the fewest and the most
/// arguments a call of it accepts.
const ARITIES: &[(&str, usize, usize)] = &[
    ("port?", 1, 1),
    ("input-port?", 1, 1),
    ("output-port?", 1, 1),
    ("textual-port?", 1, 1),
    ("binary-port?", 1, 1),
    ("input-port-open?", 1, 1),
    ("output-port-open?", 1, 1),
    ("close-port", 1, 1),
    ("close-input-port", 1, 1),
    ("close-output-port", 1, 1),
    ("open-output-string", 0, 0),
    ("get-output-string", 1, 1),
    ("open-output-bytevector", 0, 0),
    ("get-output-bytevector", 1, 1),
    ("newline", 0, 1),
    ("flush-output-port", 0, 1),
    ("write", 1, 2),
    ("write-shared", 1, 2),
    ("write-simple", 1, 2),
    ("display", 1, 2),
    ("write-char", 1, 2),
    ("write-u8", 1, 2),
    ("write-string", 1, 4),
    ("write-bytevector", 1, 4),
    ("open-input-string", 1, 1),
    ("open-input-bytevector", 1, 1),
    ("eof-object", 0, 0),
    ("eof-object?", 1, 1),
    ("read", 0, 1),
    ("read-char", 0, 1),
    ("peek-char", 0, 1),
    ("read-line", 0, 1),
    ("char-ready?", 0, 1),
    ("read-u8", 0, 1),
    ("peek-u8", 0, 1),
    ("u8-ready?", 0, 1),
    ("read-string", 1, 2),
    ("read-bytevector", 1, 2),
    ("read-bytevector!", 1, 4),
    ("open-input-file", 1, 1),
    ("open-binary-input-file", 1, 1),
    ("open-output-file", 1, 1),
    ("open-binary-output-file", 1, 1),
    ("file-exists?", 1, 1),
    ("delete-file", 1, 1),
];

/// The source of a call of `name` with `count` arguments of `1`.
fn call_with(name: &str, count: usize) -> String {
    format!("({name}{})", " 1".repeat(count))
}

#[test]
fn the_port_procedures_are_bound_with_the_arities_of_the_report() {
    let names: Vec<&str> = ARITIES.iter().map(|&(name, ..)| name).collect();
    assert_bound(&names);
    let mut interpreter = Interpreter::new();
    for &(name, fewest, most) in ARITIES {
        let too_many = call_with(name, most + 1);
        let error = eval_error(&mut interpreter, &too_many);
        assert_eq!(error.message(), "wrong number of arguments", "{too_many}");
        if let Some(too_few) = fewest.checked_sub(1) {
            let source = call_with(name, too_few);
            let error = eval_error(&mut interpreter, &source);
            assert_eq!(error.message(), "wrong number of arguments", "{source}");
        }
        for count in fewest..=most {
            let source = call_with(name, count);
            if let Err(Halt::Error(error)) = detached(interpreter.eval("test", &source)) {
                assert_ne!(error.message(), "wrong number of arguments", "{source}");
            }
        }
    }
}

#[test]
fn port_text_counts_in_live_bytes() {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let before = heap.census();
    let Value::Port(port) = open_output_string(&mut heap, &mut symbols, &[]).expect("opens") else {
        panic!("open-output-string returns a port");
    };
    let empty = heap.live_bytes();
    let empty_capacity = heap.port(port).capacity_bytes();

    let text = Value::String(heap.alloc_string("x".repeat(1000)));
    let unwritten = heap.live_bytes();
    write_string(&mut heap, &mut symbols, &[text, Value::Port(port)]).expect("writes");
    let capacity = heap.port(port).capacity_bytes();
    assert!(capacity >= 1000, "{capacity}");
    assert_eq!(heap.live_bytes() - unwritten, capacity - empty_capacity);

    heap.collect([HeapRef::from(port)]);
    assert_eq!(heap.live_bytes(), empty + capacity - empty_capacity);
    let kept = heap.census().since(&before);
    assert_eq!((kept.ports.live, kept.strings.live), (1, 0));

    heap.collect(iter::empty());
    assert_eq!(heap.live_bytes(), 0);
    // The port's slot was the arena's last, so the collection released it.
    let swept = heap.census().since(&before);
    assert_eq!((swept.ports.live, swept.ports.slots), (0, 0));
}

#[test]
fn a_written_through_port_writes_once_per_call_and_keeps_its_capacity() {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let log = Rc::new(StreamLog::default());
    let port = heap.alloc_port(Port::written_through(log.stream()));
    let text = Value::String(heap.alloc_string("x".repeat(1000)));

    write_string(&mut heap, &mut symbols, &[text, Value::Port(port)]).expect("writes");
    assert_eq!((log.writes(), log.bytes().len()), (1, 1000));
    let capacity = heap.port(port).capacity_bytes();
    assert!(capacity >= 1000, "{capacity}");

    write_string(&mut heap, &mut symbols, &[text, Value::Port(port)]).expect("writes");
    assert_eq!((log.writes(), log.bytes().len()), (2, 2000));
    assert_eq!(heap.port(port).capacity_bytes(), capacity);
}

#[test]
fn a_refill_makes_one_read_of_one_chunk_and_carries_a_split_character() {
    let log = Rc::new(InputLog::default());
    let mut bytes = vec![b'x'; BUFFER_SIZE - 1];
    bytes.extend("\u{3bb}".as_bytes());
    log.provide(&bytes, usize::MAX);
    let mut port = Input::<String>::reading(log.stream(), true);

    assert!(matches!(port.peek_char(), Ok(Some('x'))));
    assert_eq!(log.reads(), 1);
    assert_eq!(port.buffered(), BUFFER_SIZE);

    let skipped = port.consume(|port| port.take_text(BUFFER_SIZE - 1));
    assert!(matches!(skipped, Ok(Some(text)) if text.len() == BUFFER_SIZE - 1));
    assert_eq!(log.reads(), 1);
    assert!(matches!(port.peek_char(), Ok(Some('\u{3bb}'))));
    assert_eq!(log.reads(), 2);
    assert_eq!(port.buffered(), '\u{3bb}'.len_utf8());
}

#[test]
fn text_before_invalid_bytes_in_one_read_is_delivered_first() {
    let log = Rc::new(InputLog::default());
    log.provide(b"ab\xffcd", usize::MAX);
    let mut port = Input::<String>::reading(log.stream(), true);

    assert!(matches!(port.consume(|port| port.take_text(2)), Ok(Some(text)) if text == "ab"));
    for _ in 0..2 {
        assert!(matches!(
            port.consume(|port| port.take_text(1)),
            Err(Fault::InvalidUtf8)
        ));
    }
    assert_eq!(log.reads(), 1);
}

#[test]
fn file_output_is_batched() {
    const N: usize = 3 * BUFFER_SIZE + 5;
    let writes_at_most = N.div_ceil(BUFFER_SIZE) + 1;
    for close in [false, true] {
        let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
        let log = Rc::new(StreamLog::default());
        let port = Value::Port(heap.alloc_port(Port::buffering(log.stream(), Content::Textual)));
        for _ in 0..N {
            write_char(&mut heap, &mut symbols, &[Value::Char('x'), port]).expect("writes");
        }
        assert!(log.writes() <= writes_at_most, "{}", log.writes());
        assert!(log.bytes().len() < N, "the last bytes are still buffered");

        if close {
            close_port(&mut heap, &mut symbols, port)
        } else {
            flush_output_port(&mut heap, &mut symbols, &[port])
        }
        .expect("delivers the bytes");
        assert_eq!(log.bytes(), vec![b'x'; N]);
        assert!(log.writes() <= writes_at_most, "{}", log.writes());
        assert_eq!(log.is_dropped(), close);
    }
}

#[test]
fn a_buffered_port_reports_a_failing_stream_at_flush_and_close() {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let log = Rc::new(StreamLog::default());
    let handle = heap.alloc_port(Port::buffering(log.stream(), Content::Textual));
    let port = Value::Port(handle);
    log.set_failing(true);
    for _ in 0..3 {
        write_char(&mut heap, &mut symbols, &[Value::Char('x'), port]).expect("buffers");
    }

    let stream_failed = |result: Result<Value, Error>| {
        let error = result.expect_err("the buffered bytes cannot reach the stream");
        assert_eq!(error.message(), "stream failed");
        assert!(matches!(
            error.irritants(),
            [Value::Port(failed), Value::String(_)] if *failed == handle
        ));
    };
    stream_failed(flush_output_port(&mut heap, &mut symbols, &[port]));
    assert!(!log.is_dropped());
    stream_failed(close_port(&mut heap, &mut symbols, port));
    assert!(log.is_dropped());
    assert!(log.bytes().is_empty());
    close_port(&mut heap, &mut symbols, port).expect("closing a closed port does nothing");
}

#[test]
fn a_buffered_port_counts_its_buffer_in_live_bytes() {
    let mut heap = Heap::default();
    let log = Rc::new(StreamLog::default());
    let port = heap.alloc_port(Port::buffering(log.stream(), Content::Binary));
    assert!(heap.port(port).capacity_bytes() >= BUFFER_SIZE);
    let mut bare = Heap::default();
    bare.alloc_port(Port::accumulating(Content::Binary));
    assert_eq!(
        heap.live_bytes() - bare.live_bytes(),
        heap.port(port).capacity_bytes()
    );
}

#[test]
fn a_stream_input_port_counts_its_read_chunk_in_live_bytes() {
    let mut heap = Heap::default();
    let log = Rc::new(InputLog::default());
    let port = heap.alloc_port(Port::reading(log.stream(), Content::Binary, true));
    assert!(heap.port(port).capacity_bytes() >= BUFFER_SIZE);
    let mut bare = Heap::default();
    bare.alloc_port(Port::accumulating(Content::Binary));
    assert_eq!(
        heap.live_bytes() - bare.live_bytes(),
        heap.port(port).capacity_bytes()
    );
}

#[test]
fn a_binary_stream_port_refills_until_the_count_is_read() {
    let log = Rc::new(InputLog::default());
    log.provide(&(0..10).collect::<Vec<u8>>(), 3);
    let mut port = Input::<Vec<u8>>::reading(log.stream(), true);

    assert!(matches!(port.peek_u8(), Ok(Some(0))));
    assert_eq!(log.reads(), 1);
    assert!(
        matches!(port.consume(|port| port.take_bytes(8)), Ok(Some(bytes)) if bytes == (0..8).collect::<Vec<u8>>())
    );
    assert_eq!(log.reads(), 3);
    assert!(matches!(port.consume(|port| port.take_bytes(8)), Ok(Some(bytes)) if bytes == [8, 9]));
    assert!(matches!(port.consume(|port| port.take_bytes(8)), Ok(None)));
    assert!(matches!(port.peek_u8(), Ok(None)));
}

/// Asserts that a stream input port over a buffer of `T`, whose next
/// character or byte `peek` returns as a code, is ready when it holds input,
/// when its stream has ended and when its stream cannot wait.
fn assert_ready_when_input_is_there<T: Buffer>(
    peek: fn(&mut Input<T>) -> Result<Option<u32>, Fault>,
) {
    let log = Rc::new(InputLog::default());
    log.provide(b"ab", usize::MAX);
    let mut waits = Input::<T>::reading(log.stream(), true);
    assert!(matches!(waits.ready(), Ok(false)));
    assert!(matches!(peek(&mut waits), Ok(Some(97))));
    assert!(matches!(waits.ready(), Ok(true)));

    let log = Rc::new(InputLog::default());
    let mut ended = Input::<T>::reading(log.stream(), true);
    assert!(matches!(ended.ready(), Ok(false)));
    assert!(matches!(peek(&mut ended), Ok(None)));
    assert!(matches!(ended.ready(), Ok(true)));

    let log = Rc::new(InputLog::default());
    let never_waits = Input::<T>::reading(log.stream(), false);
    assert!(matches!(never_waits.ready(), Ok(true)));
    assert_eq!(log.reads(), 0);
}

#[test]
fn a_stream_port_is_ready_when_it_holds_input_has_ended_or_cannot_wait() {
    assert_ready_when_input_is_there::<String>(|port| port.peek_char().map(|c| c.map(u32::from)));
    assert_ready_when_input_is_there::<Vec<u8>>(|port| {
        port.peek_u8().map(|byte| byte.map(u32::from))
    });
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn a_port_over_a_file_that_is_not_regular_may_wait() {
        let mut interpreter = Interpreter::new();
        assert_values(
            &mut interpreter,
            &[
                (
                    "(let ((p (open-input-file \"/dev/null\"))) \
                       (list (char-ready? p) (eof-object? (read-char p)) (char-ready? p)))",
                    "(#f #t #t)",
                ),
                (
                    "(let ((p (open-binary-input-file \"/dev/null\"))) \
                       (list (u8-ready? p) (eof-object? (read-u8 p)) (u8-ready? p)))",
                    "(#f #t #t)",
                ),
            ],
        );
    }
}
