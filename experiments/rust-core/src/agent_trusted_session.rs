//! Read-only client lifecycle above a mandatory trusted Agent v3 provider.
//! This module neither implements authentication nor opens a connection.

use crate::agent_deadline_channel::ClockDomain;
use crate::agent_identity::{DeviceScope, IdentityError, KnownDeviceStore, LegacyCredentialSource, ProvisionedDevices, ScopedCredentialSource};
use crate::agent_read::{parse_hello, read_request, Capability, HelloCaps, Namespace, Read, ReadError};
use crate::agent_read_stream::{ReplyFrame, ReplyStream, StreamReadError};
use serde_json::{json, value::RawValue, Value};
use crate::desktop_agent_dashboard::{
    control::{Ack, Control, Plan},
    control_authority::{ControlAuthority, Dispatch},
};
use std::fmt;
use std::io::BufRead;
use std::sync::atomic::{AtomicU64, Ordering};

const OPERATION_MS: u64 = 2_000;
const MAX_UNMATCHED: usize = 16;
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

pub(crate) const PICTURE_LEVEL_KEYS: &[&str] = &["picture_brightness","picture_contrast","picture_saturation","picture_sharpness"];
pub(crate) const LAST_EXTERNAL_SOURCE_KEY: &str = "mitv.tvplayer.hdmi.last.source";

/// Deliberately omits arbitrary setting keys, subscriptions, and write verbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrdinaryRead {
    Ping,
    State { include_desktop: bool },
    VideoInfo,
    SoundEffect,
    LastExternalSource,
    PictureLevels,
}

impl From<OrdinaryRead> for Read<'static> {
    fn from(read: OrdinaryRead) -> Self {
        match read {
            OrdinaryRead::Ping => Self::Ping,
            OrdinaryRead::State { include_desktop } => Self::State { include_desktop },
            OrdinaryRead::VideoInfo => Self::VideoInfo,
            OrdinaryRead::SoundEffect => Self::SoundEffect,
            OrdinaryRead::PictureLevels => Self::Settings { keys: PICTURE_LEVEL_KEYS, namespace: Namespace::Global },
            OrdinaryRead::LastExternalSource => Self::Settings { keys: &[LAST_EXTERNAL_SOURCE_KEY], namespace: Namespace::Global },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderError {
    AuthenticationFailed,
    Unavailable,
    Deadline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    StaleSelection,
    AlreadyAttempted,
    NotReady,
    Identity(IdentityError),
    Provider(ProviderError),
    WrongPeer,
    Expired,
    Deadline,
    Clock,
    Read(ReadError),
    Frame,
    NoMatchingReply,
    Exhausted,
    ControlDenied,
}

/// Trust boundary. Implementations must use an established trusted provider,
/// authenticating this exact selected peer over the same returned channel,
/// with fresh evidence and this operation's deadline. A parsed hello, allowlist
/// entry or unauthenticated binary is never sufficient. The provider must not
/// synthesize verification from the requested identity or merely a wire claim.
/// The handle is an opaque capability from the caller's trusted local store.
pub trait AuthenticatedProvider<H> {
    type Channel: AuthenticatedChannel;

    fn establish(
        &mut self,
        selected: &DeviceScope,
        generation: u64,
        handle: H,
        deadline_ms: u64,
    ) -> Result<Authenticated<Self::Channel>, ProviderError>;
}

/// Trusted provider's attestation, not a wire-deserializable structure.
/// The hello bytes must be from the authenticated exchange on this channel;
/// own exactly one transport session and never share/reuse another's buffer.
/// All times in this API use the supplied monotonic clock's milliseconds.
pub struct Authenticated<C> {
    pub verified_scope: DeviceScope,
    pub verified_generation: u64,
    pub expires_at_ms: u64,
    pub verified_hello: Vec<u8>,
    pub channel: C,
}

/// The provider owns the actual authenticated, deadline-enforcing transport.
/// The associated buffered reader must retain prefetch across calls. The
/// deadline given to send applies to both sending and subsequent reading,
/// including interruptions; the bridge cannot preempt a blocking adapter.
/// Dropping this owned channel must retire it without reconnecting.
pub trait AuthenticatedChannel {
    type Input: BufRead;

    /// The optional exact-deadline channel checks clock identity at admission.
    /// Legacy channels keep their injected shared-clock contract.
    fn check_clock_domain(&self, _domain: Option<&ClockDomain>) -> Result<(), ProviderError> {
        Ok(())
    }

    fn send_line(&mut self, request: &[u8], deadline_ms: u64) -> Result<(), ProviderError>;

    /// The bridge uses this typed entry point. Older adapters may keep their
    /// existing implementation; restricted adapters can refuse raw sends.
    fn send_ordinary(&mut self, request: OrdinaryRequest<'_>, deadline_ms: u64) -> Result<(), ProviderError> {
        self.send_line(request.bytes(), deadline_ms)
    }

    /// Read-only or older drivers do not send control requests by default.
    fn send_control(&mut self, _request: ControlRequest<'_>, _deadline_ms: u64) -> Result<(), ProviderError> {
        Err(ProviderError::Unavailable)
    }

    /// Supplies a freshly observed bridge time before handing either buffered
    /// or new transport bytes to the ordinary reply decoder.
    fn prepare_ordinary_read(&mut self, _not_before_ms: u64, _deadline_ms: u64) -> Result<(), ProviderError> {
        Ok(())
    }

    /// Reject a bridge observation older than the transport's own sample.
    /// Legacy adapters retain their injected trusted-clock/deadline contract.
    /// This check must not perform transport I/O.
    fn check_ordinary_observation(&mut self, _observed_at_ms: u64) -> Result<(), ProviderError> {
        Ok(())
    }

    fn input(&mut self) -> &mut Self::Input;
}

/// A bounded ordinary read line prepared by this bridge, not a trust proof.
/// Only the bridge can construct it; adapters may borrow its canonical bytes.
pub struct OrdinaryRequest<'a> {
    bytes: &'a [u8],
    not_before_ms: u64,
}

impl OrdinaryRequest<'_> {
    pub fn bytes(&self) -> &[u8] { self.bytes }

    /// Bridge-observed lower bound in the shared deadline clock domain.
    pub fn not_before_ms(&self) -> u64 { self.not_before_ms }
}

/// A bounded, typed write after approval of the exact selected operation.
pub struct ControlRequest<'a> {
    bytes: &'a [u8],
    not_before_ms: u64,
}

impl ControlRequest<'_> {
    pub fn bytes(&self) -> &[u8] { self.bytes }
    pub fn not_before_ms(&self) -> u64 { self.not_before_ms }
}

enum Operation<'a> {
    Read(OrdinaryRead),
    Write { selection_generation: u64, plan: &'a Plan, authority: &'a mut dyn ControlAuthority },
}

struct Selected {
    scope: DeviceScope,
    attempted: bool,
}

struct Ready<C> {
    channel: C,
    caps: HelloCaps,
    expires_at: u64,
    next_id: i64,
}

/// A point-in-time ordinary reply. Its private origin cannot be forged from
/// raw JSON; use the controller's scope check before carrying it downstream.
pub struct ReadObservation {
    instance: u64,
    generation: u64,
    scope: DeviceScope,
    request_id: i64,
    observed_at_ms: u64,
    body: Box<RawValue>,
    supplied_object: bool,
}

impl ReadObservation {
    pub fn generation(&self) -> u64 { self.generation }
    pub fn scope(&self) -> &DeviceScope { &self.scope }
    pub fn request_id(&self) -> i64 { self.request_id }
    pub fn observed_at_ms(&self) -> u64 { self.observed_at_ms }
    pub fn body(&self) -> &RawValue { &self.body }

    /// Opt in to strict grouped reads while preserving the legacy body API.
    pub(crate) fn supplied_object(&self) -> bool { self.supplied_object }
}

impl fmt::Debug for ReadObservation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReadObservation([redacted])")
    }
}

/// Serialized by its mutable API. The trusted owner must deliver each selection,
/// revocation or provisioned-record change as a strictly newer generation and
/// discard retired results downstream; this local epoch is not a wire proof.
pub struct SessionBridge<C, Clock> {
    instance: u64,
    generation: u64,
    selected: Option<Selected>,
    ready: Option<Ready<C>>,
    last_clock: Option<u64>,
    clock_domain: Option<ClockDomain>,
    clock: Clock,
}

impl<C: AuthenticatedChannel, Clock: FnMut() -> u64> SessionBridge<C, Clock> {
    /// Use one trusted monotonic clock for this controller's entire lifetime.
    pub fn new(clock: Clock) -> Result<Self, SessionError> {
        Self::new_with_domain(clock, None)
    }

    pub(crate) fn new_in_domain(clock: Clock, domain: ClockDomain) -> Result<Self, SessionError> {
        Self::new_with_domain(clock, Some(domain))
    }

    fn new_with_domain(clock: Clock, clock_domain: Option<ClockDomain>) -> Result<Self, SessionError> {
        let instance = NEXT_INSTANCE.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        }).map_err(|_| SessionError::Exhausted)?;
        Ok(Self {
            instance, generation: 0, selected: None, ready: None, last_clock: None, clock_domain, clock,
        })
    }

    /// Ownership check only; this does not attest to present connection health,
    /// remaining lifetime, or freshness of the reading relative to later data.
    pub fn owns_current_observation(&self, observation: &ReadObservation) -> bool {
        self.ready.is_some()
            && self.instance == observation.instance
            && self.generation == observation.generation
            && self.selected.as_ref().is_some_and(|selected| selected.scope == observation.scope)
    }

    /// Newer selection, or None to revoke. Obsolete owner events do not alter
    /// the current session. No implicit reconnect or credential fallback.
    pub fn select(&mut self, generation: u64, scope: Option<DeviceScope>) -> Result<(), SessionError> {
        if generation <= self.generation {
            return Err(SessionError::StaleSelection);
        }
        self.ready = None;
        self.generation = generation;
        self.selected = scope.map(|scope| Selected { scope, attempted: false });
        Ok(())
    }

    pub fn establish<S, P>(
        &mut self,
        generation: u64,
        allowed: &ProvisionedDevices,
        store: &mut S,
        provider: &mut P,
    ) -> Result<(), SessionError>
    where
        S: KnownDeviceStore,
        P: AuthenticatedProvider<S::Handle, Channel = C>,
    {
        self.establish_scoped(generation, allowed, &mut LegacyCredentialSource(store), provider)
    }

    pub fn establish_scoped<S, P>(
        &mut self, generation: u64, allowed: &ProvisionedDevices, store: &mut S, provider: &mut P,
    ) -> Result<(), SessionError>
    where S: ScopedCredentialSource, P: AuthenticatedProvider<S::Handle, Channel = C>,
    {
        if generation != self.generation {
            return Err(SessionError::StaleSelection);
        }
        let selected = self.selected.as_mut().ok_or(SessionError::NotReady)?;
        if selected.attempted { return Err(SessionError::AlreadyAttempted); }
        selected.attempted = true;
        let scope = selected.scope.clone();
        let started = self.now()?;
        let deadline = started.checked_add(OPERATION_MS).ok_or(SessionError::Clock)?;
        allowed.require_scope(&scope).map_err(SessionError::Identity)?;
        let handle = store.load_for(allowed, &scope).map_err(SessionError::Identity)?;
        if self.now()? >= deadline { return Err(SessionError::Deadline); }
        let proof = provider.establish(&scope, generation, handle, deadline)
            .map_err(SessionError::Provider)?;
        let now = self.now()?;
        if now >= deadline { return Err(SessionError::Deadline); }
        if proof.verified_scope != scope || proof.verified_generation != generation {
            return Err(SessionError::WrongPeer);
        }
        if now >= proof.expires_at_ms { return Err(SessionError::Expired); }
        proof.channel.check_clock_domain(self.clock_domain.as_ref())
            .map_err(SessionError::Provider)?;
        let caps = parse_hello(Some(scope.device_id.as_str()), &proof.verified_hello, true)
            .map_err(SessionError::Read)?;
        Self::check_time(self.now()?, proof.expires_at_ms, deadline)?;
        self.ready = Some(Ready {
            channel: proof.channel, caps, expires_at: proof.expires_at_ms, next_id: 1,
        });
        Ok(())
    }

    pub(crate) fn retire(&mut self) {
        self.ready = None;
        self.selected = None;
    }

    /// Check ownership and remaining attestation lifetime without transport I/O.
    /// This does not attest to present connection health.
    pub(crate) fn check_current(&mut self, generation: u64) -> Result<(), SessionError> {
        if generation != self.generation { return Err(SessionError::StaleSelection); }
        let expires_at = self.ready.as_ref().ok_or(SessionError::NotReady)?.expires_at;
        let result = self.now().and_then(|now| {
            if now < expires_at { Ok(()) } else { Err(SessionError::Expired) }
        });
        if result.is_err() { self.ready = None; }
        result
    }

    /// Return the raw ordinary business object only for the current ready
    /// session. Terminal failures drop the transport; no automatic retry.
    /// Exactly matching negative replies are frame-local, not attestations.
    pub fn read(
        &mut self,
        generation: u64,
        operation: OrdinaryRead,
    ) -> Result<ReadObservation, SessionError> {
        self.exchange(generation, Operation::Read(operation))
    }

    pub(crate) fn control(
        &mut self, generation: u64, selection_generation: u64, plan: &Plan, authority: &mut dyn ControlAuthority,
    ) -> Result<Ack, SessionError> {
        match self.exchange(generation, Operation::Write { selection_generation, plan, authority }) {
            Ok(_) => Ok(Ack::Accepted),
            Err(SessionError::Read(ReadError::Rejected | ReadError::NotExecuted)) => Ok(Ack::Rejected),
            Err(error) => Err(error),
        }
    }

    fn exchange(&mut self, generation: u64, operation: Operation<'_>) -> Result<ReadObservation, SessionError> {
        if generation != self.generation { return Err(SessionError::StaleSelection); }
        let scope = self.selected.as_ref().ok_or(SessionError::NotReady)?.scope.clone();
        let mut ready = self.ready.take().ok_or(SessionError::NotReady)?;
        let started = self.now()?;
        if started >= ready.expires_at { return Err(SessionError::Expired); }
        let source_switch = matches!(&operation, Operation::Write { plan, .. } if matches!(plan.target(), Control::Input(_)));
        let budget = if source_switch { crate::source_switch::SwitchIntent::TIMEOUT_MS } else { OPERATION_MS };
        let deadline = started.checked_add(budget).ok_or(SessionError::Clock)?.min(ready.expires_at);
        let needed = match &operation {
            Operation::Read(OrdinaryRead::VideoInfo) => Some(Capability::VideoSignal),
            Operation::Read(OrdinaryRead::SoundEffect) => Some(Capability::SoundEffect),
            _ if source_switch => Some(Capability::SourceSwitch),
            _ => None,
        };
        if needed.is_some_and(|cap| !ready.caps.advertises(cap)) {
            self.ready = Some(ready);
            return Err(SessionError::Read(ReadError::Unsupported));
        }
        let id = ready.next_id;
        if id < 1 || id == i64::MAX { return Err(SessionError::Exhausted); }
        let envelope = match &operation {
            Operation::Read(read) => read_request((*read).into(), id, &ready.caps).map_err(SessionError::Read)?,
            Operation::Write { plan, .. } => control_envelope(id, plan),
        };
        let mut request = serde_json::to_vec(&envelope).map_err(|_| SessionError::Frame)?;
        request.push(b'\n');
        match operation {
            Operation::Read(_) => {
                ready.channel.send_ordinary(OrdinaryRequest { bytes: &request, not_before_ms: started }, deadline)
            }
            Operation::Write { selection_generation, plan, authority } => {
                if !authority.permits(&Dispatch { scope: &scope, generation: selection_generation, control: plan.target() }) {
                    self.ready = Some(ready);
                    return Err(SessionError::ControlDenied);
                }
                let now = self.now()?;
                Self::check_time(now, ready.expires_at, deadline)?;
                ready.channel.send_control(ControlRequest { bytes: &request, not_before_ms: now }, deadline)
            }
        }.map_err(SessionError::Provider)?;
        ready.next_id += 1;
        for _ in 0..=MAX_UNMATCHED {
            let before_read = self.now()?;
            Self::check_time(before_read, ready.expires_at, deadline)?;
            ready.channel.prepare_ordinary_read(before_read, deadline).map_err(SessionError::Provider)?;
            // Only unmatched frames reach the next iteration. The channel
            // owns the buffer, so prefetch survives each decoder borrow.
            let observed = ReplyStream::new(ready.channel.input()).next_reply_with_shape(id);
            let observed_at_ms = self.now()?;
            Self::check_time(observed_at_ms, ready.expires_at, deadline)?;
            if matches!(
                &observed,
                Ok((ReplyFrame::Matched(_) | ReplyFrame::Unmatched, _))
                    | Err(StreamReadError::Envelope(ReadError::Rejected | ReadError::NotExecuted))
            ) {
                ready.channel.check_ordinary_observation(observed_at_ms).map_err(SessionError::Provider)?;
            }
            match observed {
                Ok((ReplyFrame::Matched(body), supplied_object)) => {
                    self.ready = Some(ready);
                    return Ok(ReadObservation {
                        instance: self.instance, generation, scope,
                        request_id: id, observed_at_ms, body, supplied_object,
                    });
                }
                Ok((ReplyFrame::Unmatched, _)) => {}
                Ok((ReplyFrame::End, _)) => return Err(SessionError::NoMatchingReply),
                Err(StreamReadError::Envelope(error @ (ReadError::Rejected | ReadError::NotExecuted))) => {
                    self.ready = Some(ready);
                    return Err(SessionError::Read(error));
                }
                Err(_) => return Err(SessionError::Frame),
            }
        }
        Err(SessionError::NoMatchingReply)
    }

    fn now(&mut self) -> Result<u64, SessionError> {
        let time = (self.clock)();
        if (self.clock_domain.is_some() && time == u64::MAX)
            || self.last_clock.is_some_and(|previous| time < previous)
        {
            return Err(SessionError::Clock);
        }
        self.last_clock = Some(time);
        Ok(time)
    }

    fn check_time(now: u64, expires: u64, deadline: u64) -> Result<(), SessionError> {
        if now >= expires { return Err(SessionError::Expired); }
        if now >= deadline { return Err(SessionError::Deadline); }
        Ok(())
    }
}

fn control_envelope(id: i64, plan: &Plan) -> Value {
    match plan.target() {
        Control::Backlight(value) => json!({"t":"req","id":id,"cmd":"backlight.set","p":{"value":value}}),
        Control::Volume(value) => json!({"t":"req","id":id,"cmd":"volume.set","p":{"value":value,"unmute":plan.unmute() == Some(true)}}),
        Control::Input(input) => json!({"t":"req","id":id,"cmd":"source.switch","p":{"input":input.as_source() as u8}}),
    }
}
