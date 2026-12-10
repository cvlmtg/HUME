use std::iter;
use std::rc::Rc;

use super::*;
use crate::heap::{Heap, HeapRef};
use crate::interpreter::Interpreter;
use crate::testing::{InputLog, StreamLog, as_port, assert_values};
use crate::value::Value;

impl Port {
    /// The input of a textual input port, for the tests that bound what its
    /// operations do.
    fn as_text_input(&self) -> &Input<String> {
        match &self.0 {
            Kind::TextInput(port) => &port.input,
            Kind::BinaryInput(_) | Kind::TextOutput(_) | Kind::BinaryOutput(_) => {
                panic!("the port is a textual input port")
            }
        }
    }

    /// What the operations of a textual input port did.
    pub(crate) fn stats(&self) -> &PortStats {
        &self.as_text_input().stats
    }

    /// [`BUFFER_SIZE`], for the tests of other modules.
    pub(crate) const BUFFER_SIZE: usize = BUFFER_SIZE;

    /// The input bytes a textual input port holds, as [`Input::buffered`].
    pub(crate) fn buffered(&self) -> usize {
        self.as_text_input().buffered()
    }
}

impl<T: Buffer> Input<T> {
    /// The input bytes the port holds: its whole buffer, the input already
    /// read included, and the start of a character its stream is yet to
    /// finish.
    fn buffered(&self) -> usize {
        let carried = match &self.supplier {
            Supplier::Feed(feed) => feed.carried,
            Supplier::Memory | Supplier::Absent(_) | Supplier::Closed => 0,
        };
        self.buffer.as_bytes().len() + carried
    }
}

#[test]
fn port_text_counts_in_live_bytes() {
    let mut heap = Heap::default();
    let before = heap.census();
    let port = as_port(open_output_string(&mut heap).expect("opens"));
    let empty = heap.live_bytes();
    let empty_capacity = heap.port(port).capacity_bytes();

    let text = Value::String(heap.alloc_string("x".repeat(1000)));
    let unwritten = heap.live_bytes();
    write_string(&mut heap, text, Value::Port(port), Bounds::Whole).expect("writes");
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
    let mut heap = Heap::default();
    let log = Rc::new(StreamLog::default());
    let port = heap.alloc_port(Port::written_through(log.stream()));
    let text = Value::String(heap.alloc_string("x".repeat(1000)));

    write_string(&mut heap, text, Value::Port(port), Bounds::Whole).expect("writes");
    assert_eq!((log.writes(), log.bytes().len()), (1, 1000));
    let capacity = heap.port(port).capacity_bytes();
    assert!(capacity >= 1000, "{capacity}");

    write_string(&mut heap, text, Value::Port(port), Bounds::Whole).expect("writes");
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

    let skipped = port.consume(|port| port.take_text(&Spare::default(), BUFFER_SIZE - 1));
    assert!(matches!(skipped, Ok(Some(text)) if text.view().char_count() == BUFFER_SIZE - 1));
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

    assert!(matches!(
        port.consume(|port| port.take_text(&Spare::default(), 2)),
        Ok(Some(text)) if text.view().to_str() == "ab"
    ));
    for _ in 0..2 {
        assert!(matches!(
            port.consume(|port| port.take_text(&Spare::default(), 1)),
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
        let mut heap = Heap::default();
        let log = Rc::new(StreamLog::default());
        let port = Value::Port(heap.alloc_port(Port::buffering(log.stream(), Content::Textual)));
        for _ in 0..N {
            write_char(&mut heap, Value::Char('x'), port).expect("writes");
        }
        assert!(log.writes() <= writes_at_most, "{}", log.writes());
        assert!(log.bytes().len() < N, "the last bytes are still buffered");

        if close {
            close_port(&mut heap, port)
        } else {
            flush_output_port(&mut heap, port)
        }
        .expect("delivers the bytes");
        assert_eq!(log.bytes(), vec![b'x'; N]);
        assert!(log.writes() <= writes_at_most, "{}", log.writes());
        assert_eq!(log.is_dropped(), close);
    }
}

#[test]
fn a_buffered_port_reports_a_failing_stream_at_flush_and_close() {
    let mut heap = Heap::default();
    let log = Rc::new(StreamLog::default());
    let handle = heap.alloc_port(Port::buffering(log.stream(), Content::Textual));
    let port = Value::Port(handle);
    log.set_failing(true);
    for _ in 0..3 {
        write_char(&mut heap, Value::Char('x'), port).expect("buffers");
    }

    let stream_failed = |result: Result<Value, Error>| {
        let error = result.expect_err("the buffered bytes cannot reach the stream");
        assert_eq!(error.message(), "stream failed");
        assert!(matches!(
            error.irritants(),
            [Value::Port(failed), Value::String(_)] if *failed == handle
        ));
    };
    stream_failed(flush_output_port(&mut heap, port));
    assert!(!log.is_dropped());
    stream_failed(close_port(&mut heap, port));
    assert!(log.is_dropped());
    assert!(log.bytes().is_empty());
    close_port(&mut heap, port).expect("closing a closed port does nothing");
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
    assert!(!waits.ready());
    assert!(matches!(peek(&mut waits), Ok(Some(97))));
    assert!(waits.ready());

    let log = Rc::new(InputLog::default());
    let mut ended = Input::<T>::reading(log.stream(), true);
    assert!(!ended.ready());
    assert!(matches!(peek(&mut ended), Ok(None)));
    assert!(ended.ready());

    let log = Rc::new(InputLog::default());
    let never_waits = Input::<T>::reading(log.stream(), false);
    assert!(never_waits.ready());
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
