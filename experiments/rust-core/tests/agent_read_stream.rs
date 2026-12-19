use redmi_wire_core::agent_read::ReadError;
use redmi_wire_core::agent_read_stream::{ReplyFrame, ReplyStream, StreamReadError};
use std::io::{self, BufReader, Cursor, Read};

fn matched(frame: ReplyFrame) -> Box<serde_json::value::RawValue> {
    match frame {
        ReplyFrame::Matched(body) => body,
        other => panic!("expected a matched response, got {other:?}"),
    }
}

#[test]
fn split_reads_and_coalesced_frames_preserve_order_and_exact_body() {
    let input = concat!(
        "{\"t\":\"event\",\"b\":{\"volume\":7}}\n",
        "{\"t\":\"res\",\"id\":9,\"ok\":true}\n",
        "{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"name\":\"台风\",\"n\":1e500}}\r\n",
        "{\"t\":\"res\",\"id\":2,\"ok\":true}\n",
    );
    for capacity in [1, 2, 7, input.len()] {
        let mut stream = ReplyStream::new(BufReader::with_capacity(capacity, input.as_bytes()));
        assert!(matches!(stream.next_reply(1), Ok(ReplyFrame::Unmatched)));
        assert!(matches!(stream.next_reply(1), Ok(ReplyFrame::Unmatched)));
        assert_eq!(
            matched(stream.next_reply(1).unwrap()).get(),
            "{\"name\":\"台风\",\"n\":1e500}"
        );
        assert_eq!(matched(stream.next_reply(2).unwrap()).get(), "{}");
        assert!(matches!(stream.next_reply(2), Ok(ReplyFrame::End)));
        assert!(matches!(stream.next_reply(2), Ok(ReplyFrame::End)));
    }
}

#[test]
fn peer_rejection_and_not_executed_do_not_poison_the_next_frame() {
    let input = concat!(
        "{\"t\":\"res\",\"id\":1,\"ok\":false,\"e\":\"not for diagnostics\"}\n",
        "{\"t\":\"res\",\"id\":2,\"ok\":true,\"b\":{\"transact\":false}}\n",
        "{\"t\":\"res\",\"id\":3,\"ok\":true}\n",
    );
    let mut stream = ReplyStream::new(Cursor::new(input));
    assert_eq!(
        stream.next_reply(0).unwrap_err(),
        StreamReadError::InvalidExpectedId
    );
    assert_eq!(
        stream.next_reply(1).unwrap_err(),
        StreamReadError::Envelope(ReadError::Rejected)
    );
    assert_eq!(
        stream.next_reply(2).unwrap_err(),
        StreamReadError::Envelope(ReadError::NotExecuted)
    );
    assert_eq!(matched(stream.next_reply(3).unwrap()).get(), "{}");
}

#[test]
fn malformed_frames_are_terminal_even_with_a_valid_frame_buffered() {
    let next = b"{\"t\":\"res\",\"id\":1,\"ok\":true}\n";
    let bad: &[&[u8]] = &[
        b"\n",
        b"\xff\n",
        b"[]\n",
        b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"dupe\":1,\"d\\u0075pe\":2}}\n",
        b"{\"t\":\"res\",\"id\":1,\"ok\":1}\n",
    ];
    for wire in bad {
        let mut input = wire.to_vec();
        input.extend(next);
        let mut stream = ReplyStream::new(Cursor::new(input));
        assert_eq!(
            stream.next_reply(1).unwrap_err(),
            StreamReadError::Envelope(ReadError::Malformed)
        );
        assert_eq!(stream.next_reply(1).unwrap_err(), StreamReadError::Closed);
    }
}

#[test]
fn line_limit_is_measured_without_lf_or_optional_cr_at_any_split() {
    const LIMIT: usize = 1024 * 1024;
    for capacity in [257, LIMIT, LIMIT + 1, LIMIT + 100] {
        for ending in [b"\n".as_slice(), b"\r\n"] {
            for payload in [LIMIT, LIMIT + 1] {
                let mut input = b"{\"t\":\"res\",\"id\":1,\"ok\":true}".to_vec();
                input.resize(payload, b' ');
                input.extend(ending);
                input.extend(b"{\"t\":\"res\",\"id\":2,\"ok\":true}\n");
                let mut stream = ReplyStream::new(BufReader::with_capacity(capacity, &input[..]));
                if payload == LIMIT {
                    assert_eq!(matched(stream.next_reply(1).unwrap()).get(), "{}");
                    assert_eq!(matched(stream.next_reply(2).unwrap()).get(), "{}");
                } else {
                    assert_eq!(stream.next_reply(1).unwrap_err(), StreamReadError::TooLong);
                    assert_eq!(stream.next_reply(2).unwrap_err(), StreamReadError::Closed);
                }
            }
        }
    }
    let mut stream = ReplyStream::new(Cursor::new(vec![b' '; LIMIT + 100]));
    assert_eq!(stream.next_reply(1).unwrap_err(), StreamReadError::TooLong);
}

#[test]
fn eof_mid_frame_differs_from_eof_at_frame_boundary() {
    for suffix in [b"".as_slice(), b"\r"] {
        let mut input = b"{\"t\":\"res\",\"id\":1,\"ok\":true}".to_vec();
        input.extend(suffix);
        let mut stream = ReplyStream::new(BufReader::with_capacity(1, &input[..]));
        assert_eq!(stream.next_reply(1).unwrap_err(), StreamReadError::Truncated);
        assert_eq!(stream.next_reply(1).unwrap_err(), StreamReadError::Closed);
    }
    let mut stream = ReplyStream::new(Cursor::new(b""));
    assert!(matches!(stream.next_reply(1), Ok(ReplyFrame::End)));
}

struct InterruptThenFail(u8);

impl Read for InterruptThenFail {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0 += 1;
        match self.0 {
            1 => Err(io::ErrorKind::Interrupted.into()),
            2 => b"{".as_slice().read(out),
            _ => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

#[test]
fn interrupted_reads_retry_but_io_failure_is_terminal() {
    let mut stream = ReplyStream::new(BufReader::new(InterruptThenFail(0)));
    assert_eq!(
        stream.next_reply(1).unwrap_err(),
        StreamReadError::Io(io::ErrorKind::BrokenPipe)
    );
    assert_eq!(stream.next_reply(1).unwrap_err(), StreamReadError::Closed);
}
