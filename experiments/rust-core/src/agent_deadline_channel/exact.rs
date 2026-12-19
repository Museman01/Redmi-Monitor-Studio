//! Optional, inert handoff for providers that already own an authenticated
//! driver with operation-level absolute deadline support.

use super::{DeadlineChannel, TransportDeadline};
use crate::agent_trusted_session::{
    Authenticated, AuthenticatedChannel, ProviderError, SessionBridge, SessionError,
};
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Opaque clock identity; equal readings are not evidence of a shared domain.
#[derive(Clone)]
pub struct ClockDomain(Arc<()>);

impl ClockDomain {
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

struct ClockState {
    sample: Box<dyn FnMut() -> Option<u64>>,
    last: Option<u64>,
    poisoned: bool,
}

/// A single owner-injected monotonic millisecond clock used by the bridge,
/// handoff, and operation driver. Missing or backward samples poison it.
#[derive(Clone)]
pub struct ExactDeadlineClock {
    state: Rc<RefCell<ClockState>>,
    domain: ClockDomain,
}

impl ExactDeadlineClock {
    #[cfg(feature = "agent-verified-tls")]
    pub(crate) fn same_instance(&self, other: &Self) -> bool { self.domain.same(&other.domain) }

    /// Start a process-local clock for the Agent worker. Create it inside
    /// that worker and share this same instance with its trusted provider.
    pub fn monotonic() -> Self {
        let origin = std::time::Instant::now();
        Self::new(move || u64::try_from(origin.elapsed().as_millis()).ok())
    }

    pub fn new(sample: impl FnMut() -> Option<u64> + 'static) -> Self {
        Self {
            state: Rc::new(RefCell::new(ClockState {
                sample: Box::new(sample),
                last: None,
                poisoned: false,
            })),
            domain: ClockDomain(Arc::new(())),
        }
    }

    pub(crate) fn sample(&self) -> Option<u64> {
        let mut state = self.state.try_borrow_mut().ok()?;
        if state.poisoned {
            return None;
        }
        match (state.sample)() {
            Some(value) if value < u64::MAX && state.last.is_none_or(|last| value >= last) => {
                state.last = Some(value);
                Some(value)
            }
            _ => {
                state.poisoned = true;
                None
            }
        }
    }

    #[cfg(feature = "agent-client-proof")]
    pub(crate) fn budget(&self, deadline_ms: u64) -> OperationBudget<'_> {
        OperationBudget { clock: self, deadline_ms }
    }

    /// Construct the session bridge in this exact clock domain.
    pub fn bridge<D: ExactDeadlineDriver>(
        &self,
    ) -> Result<SessionBridge<ExactDeadlineChannel<D>, impl FnMut() -> u64>, SessionError> {
        let clock = self.clone();
        // MAX can neither start an operation nor fall within an outstanding
        // deadline; it is reserved for a failed checked clock at this boundary.
        SessionBridge::new_in_domain(move || clock.sample().unwrap_or(u64::MAX), self.domain.clone())
    }

    /// Move the authenticated exchange and its exact driver into the adapter.
    /// This preserves provider evidence; it does not make an assertion into
    /// proof. The provider must retain no aliases or detached input buffer.
    pub fn wrap<D: ExactDeadlineDriver>(
        &self,
        attestation: Authenticated<D>,
    ) -> Authenticated<ExactDeadlineChannel<D>> {
        let Authenticated {
            verified_scope,
            verified_generation,
            expires_at_ms,
            verified_hello,
            channel,
        } = attestation;
        let clock = self.clone();
        Authenticated {
            verified_scope,
            verified_generation,
            expires_at_ms,
            verified_hello,
            channel: ExactDeadlineChannel {
                channel: DeadlineChannel::new(
                    ExactIo {
                        driver: channel,
                        clock: self.clone(),
                        next: None,
                    },
                    Box::new(move || clock.sample()),
                ),
                domain: self.domain.clone(),
            },
        }
    }
}

/// Borrowed absolute budget for exactly one driver operation. Remaining time
/// is computed from the same clock used by the bridge, never a fresh window.
pub struct OperationBudget<'a> {
    clock: &'a ExactDeadlineClock,
    deadline_ms: u64,
}

impl OperationBudget<'_> {
    #[cfg(feature = "agent-verified-tls")]
    pub(crate) fn clock(&self) -> &ExactDeadlineClock { self.clock }

    pub fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }

    pub fn remaining(&self) -> io::Result<Duration> {
        let now = self
            .clock
            .sample()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
        let millis = self
            .deadline_ms
            .checked_sub(now)
            .filter(|value| *value > 0)
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))?;
        Ok(Duration::from_millis(millis))
    }
}

/// Trust boundary for a driver that owns the exact authenticated logical
/// stream, including any bytes prefetched by authentication. Each method must
/// accept the same absolute budget through dispatch and any internal waits,
/// avoid late dispatch, and fail if unsupported. The wrapper cannot preempt
/// blocking calls or turn relative socket options into that guarantee.
pub trait ExactDeadlineDriver {
    /// An independently qualified transport can opt in. This is not a user
    /// grant, and the bridge still requires a separate per-operation check.
    fn write_transport_supported(&self) -> bool { false }

    fn read_before(&mut self, buf: &mut [u8], budget: &OperationBudget<'_>) -> io::Result<usize>;
    fn write_before(&mut self, buf: &[u8], budget: &OperationBudget<'_>) -> io::Result<usize>;
    fn flush_before(&mut self, budget: &OperationBudget<'_>) -> io::Result<()>;
}

type Clock = Box<dyn FnMut() -> Option<u64>>;

/// Exposed only as the associated input's type parameter. No public constructor,
/// accessor or extraction path exists for the wrapped driver.
#[doc(hidden)]
pub struct ExactIo<D> {
    driver: D,
    clock: ExactDeadlineClock,
    next: Option<u64>,
}

impl<D: ExactDeadlineDriver> ExactIo<D> {
    fn run<T>(
        &mut self,
        op: impl FnOnce(&mut D, &OperationBudget<'_>) -> io::Result<T>,
    ) -> io::Result<T> {
        let deadline_ms = self
            .next
            .take()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotConnected))?;
        let budget = OperationBudget {
            clock: &self.clock,
            deadline_ms,
        };
        budget.remaining()?;
        let result = op(&mut self.driver, &budget);
        budget.remaining()?;
        result
    }
}

impl<D> TransportDeadline for ExactIo<D> {
    fn arm_deadline(&mut self, deadline_ms: u64) -> io::Result<()> {
        self.next = None;
        OperationBudget {
            clock: &self.clock,
            deadline_ms,
        }
        .remaining()?;
        self.next = Some(deadline_ms);
        Ok(())
    }
}

impl<D: ExactDeadlineDriver> Read for ExactIo<D> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.run(|driver, budget| driver.read_before(buf, budget))
    }
}

impl<D: ExactDeadlineDriver> Write for ExactIo<D> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.run(|driver, budget| driver.write_before(buf, budget))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.run(ExactDeadlineDriver::flush_before)
    }
}

pub struct ExactDeadlineChannel<D> {
    channel: DeadlineChannel<ExactIo<D>, Clock>,
    domain: ClockDomain,
}

impl<D: ExactDeadlineDriver> AuthenticatedChannel for ExactDeadlineChannel<D> {
    type Input = <DeadlineChannel<ExactIo<D>, Clock> as AuthenticatedChannel>::Input;

    fn check_clock_domain(&self, domain: Option<&ClockDomain>) -> Result<(), ProviderError> {
        if domain.is_some_and(|domain| self.domain.same(domain)) {
            Ok(())
        } else {
            Err(ProviderError::Unavailable)
        }
    }

    fn send_line(&mut self, bytes: &[u8], deadline: u64) -> Result<(), ProviderError> {
        self.channel.send_line(bytes, deadline)
    }

    fn send_ordinary(
        &mut self,
        request: crate::agent_trusted_session::OrdinaryRequest<'_>,
        deadline: u64,
    ) -> Result<(), ProviderError> {
        self.channel.send_ordinary(request, deadline)
    }

    fn send_control(
        &mut self,
        request: crate::agent_trusted_session::ControlRequest<'_>,
        deadline: u64,
    ) -> Result<(), ProviderError> {
        if !self.channel.0.0.get_ref().stream.driver.write_transport_supported() {
            return Err(ProviderError::Unavailable);
        }
        self.channel.send_prepared_control(request, deadline)
    }

    fn prepare_ordinary_read(&mut self, floor: u64, deadline: u64) -> Result<(), ProviderError> {
        self.channel.prepare_ordinary_read(floor, deadline)
    }

    fn check_ordinary_observation(&mut self, observed: u64) -> Result<(), ProviderError> {
        self.channel.check_ordinary_observation(observed)
    }

    fn input(&mut self) -> &mut Self::Input {
        self.channel.input()
    }
}
