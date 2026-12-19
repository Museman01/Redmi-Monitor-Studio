//! Cooperative absolute deadlines for an already authenticated Agent channel.
//! No dialer, authentication, timeout implementation or live wiring is included.

use crate::agent_trusted_session::{AuthenticatedChannel, OrdinaryRequest, ProviderError};
use std::io::{self, BufRead, BufReader, Read, Write};

mod exact;
pub use exact::{ClockDomain, ExactDeadlineChannel, ExactDeadlineClock, ExactDeadlineDriver, OperationBudget};

const BUFFER_BYTES: usize = 4096;
const MAX_ORDINARY_REQUEST_BYTES: usize = 256;

/// A trusted, already established stream's timeout capability. Implementations
/// must enforce the given absolute monotonic deadline for the next I/O call
/// (read, write or flush), not start a fresh relative budget on each arm.
/// Arming must itself be bounded. The adapter cannot interrupt an arbitrary
/// blocking method, verify timeout support independently, or authenticate a
/// stream. Unsupported or failed configuration must return an error.
pub trait TransportDeadline {
    fn arm_deadline(&mut self, deadline_ms: u64) -> io::Result<()>;
}

struct Timed<S, Clock> {
    stream: S,
    clock: Clock,
    last: Option<u64>,
    deadline: Option<u64>,
    failed: bool,
}

impl<S, Clock: FnMut() -> Option<u64>> Timed<S, Clock> {
    fn fail(&mut self, kind: io::ErrorKind) -> io::Error {
        self.failed = true;
        io::Error::from(kind)
    }

    fn check_floor(&mut self, sample: u64) -> io::Result<()> {
        if self.failed {
            return Err(self.fail(io::ErrorKind::NotConnected));
        }
        if self.last.is_some_and(|last| sample < last) {
            return Err(self.fail(io::ErrorKind::InvalidData));
        }
        self.last = Some(sample);
        Ok(())
    }

    fn check(&mut self) -> io::Result<u64> {
        if self.failed { return Err(self.fail(io::ErrorKind::NotConnected)); }
        let now = (self.clock)().ok_or_else(|| self.fail(io::ErrorKind::InvalidData))?;
        self.check_floor(now)?;
        let deadline = self.deadline.ok_or_else(|| self.fail(io::ErrorKind::NotConnected))?;
        if now >= deadline { return Err(self.fail(io::ErrorKind::TimedOut)); }
        Ok(deadline)
    }

    fn finish<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        self.check()?;
        result.map_err(|error| self.fail(match error.kind() {
            // ReplyStream retries Interrupted, so retire on interruption here
            // instead of exposing an unbounded retry path to its caller.
            io::ErrorKind::Interrupted => io::ErrorKind::Other,
            kind => kind,
        }))
    }
}

impl<S: TransportDeadline, Clock: FnMut() -> Option<u64>> Timed<S, Clock> {
    fn arm(&mut self) -> io::Result<()> {
        let deadline = self.check()?;
        let armed = self.stream.arm_deadline(deadline);
        self.finish(armed)
    }
}

impl<S: Read + TransportDeadline, Clock: FnMut() -> Option<u64>> Read for Timed<S, Clock> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() { return Ok(0); }
        self.arm()?;
        let read = self.stream.read(buf);
        let count = self.finish(read)?;
        if count > buf.len() { return Err(self.fail(io::ErrorKind::InvalidData)); }
        Ok(count)
    }
}

/// Read-only buffer associated with the adapter. Ordinary access is via the
/// session bridge. Buffered bytes retain the operation deadline.
pub struct DeadlineInput<S, Clock>(BufReader<Timed<S, Clock>>);

impl<S: Read + TransportDeadline, Clock: FnMut() -> Option<u64>> Read for DeadlineInput<S, Clock> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() { return Ok(0); }
        let available = self.fill_buf()?;
        let len = available.len().min(output.len());
        output[..len].copy_from_slice(&available[..len]);
        self.consume(len);
        Ok(len)
    }
}

impl<S: Read + TransportDeadline, Clock: FnMut() -> Option<u64>> BufRead for DeadlineInput<S, Clock> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.0.get_mut().check()?;
        self.0.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.0.consume(amount);
    }
}

/// Owns one provider-supplied stream and its persistent input buffer. The
/// provider is responsible for proving the exact peer on this same stream and
/// synchronizing this clock with the bridge's monotonic millisecond domain.
/// Dropping the stream must retire it. No raw send or stream extraction API.
pub struct DeadlineChannel<S, Clock>(DeadlineInput<S, Clock>);

impl<S: Read + Write + TransportDeadline, Clock: FnMut() -> Option<u64>> DeadlineChannel<S, Clock> {
    pub fn new(stream: S, clock: Clock) -> Self {
        Self(DeadlineInput(BufReader::with_capacity(BUFFER_BYTES, Timed {
            stream, clock, last: None, deadline: None, failed: false,
        })))
    }

    fn send_prepared_control(
        &mut self, request: crate::agent_trusted_session::ControlRequest<'_>, deadline: u64,
    ) -> Result<(), ProviderError> {
        self.send(request.bytes(), request.not_before_ms(), deadline).map_err(provider_error)
    }

    fn send(&mut self, mut bytes: &[u8], floor: u64, deadline: u64) -> io::Result<()> {
        let timed = self.0.0.get_mut();
        if bytes.is_empty() || bytes.len() > MAX_ORDINARY_REQUEST_BYTES {
            return Err(timed.fail(io::ErrorKind::InvalidData));
        }
        timed.check_floor(floor)?;
        timed.deadline = Some(deadline);
        while !bytes.is_empty() {
            timed.arm()?;
            let wrote = timed.stream.write(bytes);
            let count = timed.finish(wrote)?;
            if count == 0 || count > bytes.len() {
                return Err(timed.fail(io::ErrorKind::WriteZero));
            }
            bytes = &bytes[count..];
        }
        timed.arm()?;
        let flushed = timed.stream.flush();
        timed.finish(flushed)
    }
}

impl<S: Read + Write + TransportDeadline, Clock: FnMut() -> Option<u64>> AuthenticatedChannel
    for DeadlineChannel<S, Clock>
{
    type Input = DeadlineInput<S, Clock>;

    fn send_line(&mut self, _: &[u8], _: u64) -> Result<(), ProviderError> {
        self.0.0.get_mut().fail(io::ErrorKind::InvalidInput);
        Err(ProviderError::Unavailable)
    }

    fn send_ordinary(&mut self, request: OrdinaryRequest<'_>, deadline_ms: u64) -> Result<(), ProviderError> {
        self.send(request.bytes(), request.not_before_ms(), deadline_ms).map_err(provider_error)
    }

    fn prepare_ordinary_read(&mut self, not_before_ms: u64, deadline_ms: u64) -> Result<(), ProviderError> {
        let timed = self.0.0.get_mut();
        if timed.deadline != Some(deadline_ms) {
            return Err(provider_error(timed.fail(io::ErrorKind::InvalidData)));
        }
        timed.check_floor(not_before_ms).map_err(provider_error)?;
        timed.check().map(|_| ()).map_err(provider_error)
    }

    fn check_ordinary_observation(&mut self, observed_at_ms: u64) -> Result<(), ProviderError> {
        self.0.0.get_mut().check_floor(observed_at_ms).map_err(provider_error)
    }

    fn input(&mut self) -> &mut Self::Input { &mut self.0 }
}

fn provider_error(error: io::Error) -> ProviderError {
    match error.kind() {
        io::ErrorKind::TimedOut => ProviderError::Deadline,
        _ => ProviderError::Unavailable,
    }
}
