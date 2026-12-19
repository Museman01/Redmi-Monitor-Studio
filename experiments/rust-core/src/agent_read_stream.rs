//! Bounded inbound Agent v3 response framing, not an Agent transport.
//! This codec only decodes bytes supplied by its caller. It cannot open a
//! connection, send a request, establish a session, or attest to a peer.
//!
//! Ordinary framing follows GProCopilot's MIT AgentTransport.swift at
//! 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d (copyright (c) 2026 silenceLee;
//! see third_party/gprocopilot/LICENSE) and Python gprocopilot.py at
//! 46e01939865c12c9ce733152e87494bf2f5403b5. As in the Python reader,
//! the limit excludes LF and an optional CR and is independent of read sizes.
//! Partial EOF is rejected, not treated as an implicit final newline.

use crate::agent_read::{reply_with_shape, ReadError, MAX_LINE};
use serde_json::value::RawValue;
use std::io::{self, BufRead};

/// One ordinary envelope, or the end of input at a frame boundary.
#[derive(Debug)]
pub enum ReplyFrame {
    End,
    /// An event or another request's response. Never satisfies this request.
    Unmatched,
    Matched(Box<RawValue>),
}

/// Errors never carry input bytes. I/O errors expose only the error kind.
#[derive(Debug, PartialEq, Eq)]
pub enum StreamReadError {
    InvalidExpectedId,
    TooLong,
    Truncated,
    Io(io::ErrorKind),
    Envelope(ReadError),
    Closed,
}

#[derive(PartialEq, Eq)]
enum State {
    Ready,
    Ended,
    Failed,
}

pub struct ReplyStream<R> {
    input: R,
    frame: Vec<u8>,
    state: State,
}

impl<R: BufRead> ReplyStream<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            frame: Vec::new(),
            state: State::Ready,
        }
    }

    /// Decode at most one envelope. The caller supplies a positive request
    /// ID and decides whether to keep reading after an unmatched envelope.
    /// A rejection or not-executed reply is frame-local. Oversize, truncation,
    /// malformed input and I/O failures terminally close the decoder: it
    /// never scans ahead for a newline to recover from a bad frame.
    pub fn next_reply(&mut self, expected_id: i64) -> Result<ReplyFrame, StreamReadError> {
        self.next_reply_with_shape(expected_id).map(|(frame, _)| frame)
    }

    /// The flag is meaningful only for a matched frame. It records whether
    /// the peer actually sent an object instead of the legacy empty fallback.
    pub(crate) fn next_reply_with_shape(
        &mut self, expected_id: i64,
    ) -> Result<(ReplyFrame, bool), StreamReadError> {
        match self.state {
            State::Ended => return Ok((ReplyFrame::End, false)),
            State::Failed => return Err(StreamReadError::Closed),
            State::Ready => {}
        }
        if expected_id <= 0 {
            return Err(StreamReadError::InvalidExpectedId);
        }
        let result = self.next_line().and_then(|has_line| {
            if !has_line {
                return Ok((ReplyFrame::End, false));
            }
            match reply_with_shape(&self.frame, expected_id) {
                Ok(Some((body, supplied_object))) => Ok((ReplyFrame::Matched(body), supplied_object)),
                Ok(None) => Ok((ReplyFrame::Unmatched, false)),
                Err(error) => Err(StreamReadError::Envelope(error)),
            }
        });
        self.frame.clear();
        match &result {
            Ok((ReplyFrame::End, _)) => self.state = State::Ended,
            Ok((ReplyFrame::Unmatched | ReplyFrame::Matched(_), _))
            | Err(StreamReadError::Envelope(ReadError::Rejected | ReadError::NotExecuted)) => {}
            Err(_) => self.state = State::Failed,
        }
        result
    }

    fn next_line(&mut self) -> Result<bool, StreamReadError> {
        loop {
            let bytes = match self.input.fill_buf() {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(StreamReadError::Io(error.kind())),
            };
            if bytes.is_empty() {
                return if self.frame.is_empty() {
                    Ok(false)
                } else {
                    Err(StreamReadError::Truncated)
                };
            }

            // Inspect only the bytes that could still belong to this frame,
            // even if the supplied BufRead exposes a much larger slice.
            let budget = MAX_LINE + 2 - self.frame.len();
            let prefix = &bytes[..bytes.len().min(budget)];
            let lf = prefix.iter().position(|&byte| byte == b'\n');
            let chunk_payload = &prefix[..lf.unwrap_or(prefix.len())];
            let ends_in_cr = chunk_payload.last().or_else(|| self.frame.last()) == Some(&b'\r');
            let payload = self.frame.len() + chunk_payload.len();
            let consumed = chunk_payload.len() + usize::from(lf.is_some());
            let total = self.frame.len() + consumed;
            if payload > MAX_LINE + usize::from(ends_in_cr) {
                return Err(StreamReadError::TooLong);
            }

            // Geometric growth, with the one-frame buffer capped even for a
            // stream that drip-feeds a byte at a time.
            if total > self.frame.capacity() {
                let capacity = (self.frame.capacity().max(4096) * 2)
                    .max(total)
                    .min(MAX_LINE + 2);
                self.frame.reserve_exact(capacity - self.frame.len());
            }
            self.frame.extend_from_slice(&prefix[..consumed]);
            self.input.consume(consumed);
            if lf.is_some() {
                return Ok(true);
            }
        }
    }
}
