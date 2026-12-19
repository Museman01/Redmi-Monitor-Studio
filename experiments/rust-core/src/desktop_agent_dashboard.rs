//! Explicit read-only Desktop orchestration above a trusted Agent v3 provider.
//! One owner serializes events on the exact deadline clock. No I/O/provider
//! acquisition, retry loop, Tauri command, or startup wiring lives here.

pub mod control;
pub mod control_authority;
pub mod control_replay;
pub mod owner;
pub mod worker;
use crate::{
    agent_audio::{self, BasicAudio, SoundEffectBody},
    agent_deadline_channel::{ExactDeadlineChannel, ExactDeadlineClock, ExactDeadlineDriver},
    agent_identity::{DeviceScope, IdentityError, KnownDeviceStore, LegacyCredentialSource, ProvisionedDevices, ScopedCredentialSource},
    agent_read::ReadError,
    agent_trusted_session::{AuthenticatedProvider, OrdinaryRead, ReadObservation, SessionBridge, SessionError, LAST_EXTERNAL_SOURCE_KEY},
    Source,
    connection_controller::{Authorization, AuthorizationError, Controller, EventError, Observation, Origin, Phase, SessionId},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashboardError {
    Authorization(AuthorizationError),
    InvalidProvisioning(IdentityError),
    Selection(EventError),
    Blocked(Phase),
    NoProvider,
    Retired,
    Clock,
    Exhausted,
    Session(SessionError),
    InvalidState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DashboardSession {
    // An opaque owner-bound D01 receipt; a generation alone could collide.
    session: SessionId,
    generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Card<T> {
    Observed(T),
    Unsupported,
    Rejected,
    Malformed,
}

/// A source is unknown when state does not explicitly distinguish Android
/// desktop from an external input. A retained setting is never proof on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveInput { Desktop, Hdmi1, Hdmi2, Dp, UsbC }

impl From<Source> for ActiveInput {
    fn from(value: Source) -> Self {
        match value {
            Source::Hdmi1 => Self::Hdmi1, Source::Hdmi2 => Self::Hdmi2,
            Source::Dp => Self::Dp, Source::UsbC => Self::UsbC,
        }
    }
}

/// One atomic batch; no fixture evidence, guessed settings, or old values.
/// Signal and audio are separately observed, not evidence of a single instant
/// or of any host display attachment. Only vetted fields enter this projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardRead {
    pub basic: BasicAudio,
    pub active_input: Option<ActiveInput>,
    pub signal_hdr: Card<bool>,
    pub sound_effect: Card<SoundEffectBody>,
    pub state_observed_ms: u64,
}

pub struct DesktopDashboard<D, Clock> {
    controller: Controller,
    bridge: SessionBridge<ExactDeadlineChannel<D>, Clock>,
    clock: ExactDeadlineClock,
    provisioned: Option<ProvisionedDevices>,
    generation: u64,
    active: Option<DashboardSession>,
    latest: Option<DashboardRead>,
}

/// Construction and provisioning never connect. A production owner must supply
/// a real provider for the same clock domain before explicit selection.
pub fn with_exact_clock<D: ExactDeadlineDriver>(
    clock: &ExactDeadlineClock,
) -> Result<DesktopDashboard<D, impl FnMut() -> u64>, DashboardError> {
    let bridge = clock.bridge().map_err(DashboardError::Session)?;
    Ok(DesktopDashboard {
        controller: Controller::default(),
        bridge,
        clock: clock.clone(),
        provisioned: None,
        generation: 0,
        active: None,
        latest: None,
    })
}

impl<D: ExactDeadlineDriver, Clock: FnMut() -> u64> DesktopDashboard<D, Clock> {
    /// Owner supplies one already-validated provisioning source to both policy
    /// and trust layers. Any newer revision, including missing/invalid data,
    /// retires the ready channel; stale revisions cannot overwrite it.
    pub fn replace_provisioning(
        &mut self, revision: u64, authorization: Authorization,
    ) -> Result<(), DashboardError> {
        let provisioned = match &authorization {
            Authorization::Provisioned(scopes) => Some(ProvisionedDevices::new(scopes.iter().cloned())),
            _ => None,
        };
        self.controller.replace_authorization(revision, authorization).map_err(DashboardError::Authorization)?;
        self.provisioned = None;
        self.retire()?;
        self.provisioned = provisioned.transpose().map_err(DashboardError::InvalidProvisioning)?;
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), DashboardError> {
        self.controller.cancel();
        self.retire()
    }

    /// A deliberate caller event (including explicitly choosing a saved target).
    /// Saved metadata does not call this method or establish readiness.
    pub fn connect<S, P>(
        &mut self, choice: DeviceScope, origin: Origin, store: &mut S, provider: Option<&mut P>,
    ) -> Result<DashboardSession, DashboardError>
    where S: KnownDeviceStore,
          P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
    {
        self.connect_scoped(choice, origin, &mut LegacyCredentialSource(store), provider)
    }

    pub(crate) fn connect_scoped<S, P>(
        &mut self, choice: DeviceScope, origin: Origin, store: &mut S, provider: Option<&mut P>,
    ) -> Result<DashboardSession, DashboardError>
    where S: ScopedCredentialSource, P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
    {
        self.cancel()?;
        let now = self.now()?;
        let attempt = self.controller.select(choice, origin, now)
            .map_err(DashboardError::Selection)?
            .ok_or_else(|| DashboardError::Blocked(self.controller.phase()))?;
        let result = self.establish_attempt(attempt, store, provider);
        if result.is_err() { self.cancel()?; }
        result
    }

    fn establish_attempt<S, P>(
        &mut self, attempt: crate::connection_controller::Attempt, store: &mut S, provider: Option<&mut P>,
    ) -> Result<DashboardSession, DashboardError>
    where S: ScopedCredentialSource,
          P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
    {
        let provider = provider.ok_or(DashboardError::NoProvider)?;
        let allowed = self.provisioned.as_ref().ok_or(DashboardError::Retired)?;
        let generation = self.generation.checked_add(1).ok_or(DashboardError::Exhausted)?;
        self.bridge.select(generation, Some(attempt.scope.clone())).map_err(DashboardError::Session)?;
        self.generation = generation;
        self.bridge.establish_scoped(generation, allowed, store, provider).map_err(DashboardError::Session)?;
        let now = self.now()?;
        self.controller.complete(attempt.id, Observation::Ready(attempt.scope), now)
            .map_err(DashboardError::Selection)?;
        self.bridge.check_current(generation).map_err(DashboardError::Session)?;
        let Phase::Ready { session } = self.controller.phase() else { return Err(DashboardError::Retired); };
        let current = DashboardSession { session, generation };
        self.active = Some(current);
        Ok(current)
    }

    /// Explicit grouped refresh: state, optionally negotiated signal and audio.
    /// Mandatory state or terminal channel errors erase the entire batch.
    pub fn refresh(&mut self, session: DashboardSession) -> Result<&DashboardRead, DashboardError> {
        self.refresh_group(session, false)
    }

    pub(crate) fn refresh_with_source(&mut self, session: DashboardSession) -> Result<&DashboardRead, DashboardError> {
        self.refresh_group(session, true)
    }

    fn refresh_group(&mut self, session: DashboardSession, include_input: bool) -> Result<&DashboardRead, DashboardError> {
        self.check(session)?;
        self.latest = None;
        match self.read_group(session.generation, include_input) {
            Ok(read) => {
                self.check(session)?;
                self.latest = Some(read);
                self.latest.as_ref().ok_or(DashboardError::Retired)
            }
            Err(error) => {
                self.cancel()?;
                Err(error)
            }
        }
    }

    /// Backend-only entry point: explicit intent, fresh state, separate
    /// authorization, and a correlated new readback. No retry and no existing
    /// desktop route calls this on hardware. Never reconcile from the ACK.
    pub(crate) fn apply_control(
        &mut self, session: DashboardSession, selection: (u64, u64, usize),
        target: control::Control, allowed: control::Allowed,
        authority: &mut dyn control_authority::ControlAuthority, still_current: impl Fn() -> bool,
        mut settle: Option<&mut dyn control_authority::SourceSettle>,
    ) -> Result<control::Outcome, ApplyError> {
        use control::{Ack, Control, Outcome, Plan};
        let source = matches!(target, Control::Input(_));
        if source && settle.is_none() { return Err(ApplyError::SettleUnavailable); }
        if !still_current() { return Err(ApplyError::Dashboard(DashboardError::Retired)); }
        let before = project(self.refresh_group(session, source)?, selection);
        let plan = Plan::prepare(&before, target, allowed).map_err(ApplyError::Plan)?;
        self.latest = None;
        let response = self.bridge.control(session.generation, selection.1, &plan, authority);
        let ack = match response {
            Ok(ack) => ack,
            Err(error @ (SessionError::ControlDenied | SessionError::Read(ReadError::Unsupported))) => {
                return Err(ApplyError::Dashboard(DashboardError::Session(error)));
            }
            Err(_) => {
                let _ = self.cancel();
                return Ok(Outcome::Unknown);
            }
        };
        if ack != Ack::Accepted { return Ok(plan.reconcile(ack, None)); }
        if let Some(waiter) = settle.as_mut().filter(|_| source) {
            const WAIT: u64 = crate::source_switch::ReadbackIntent::DELAY_MS;
            let since = self.now()?;
            let deadline = since.checked_add(WAIT + 400).ok_or(DashboardError::Clock)?;
            let waited = waiter.wait_for_source(std::time::Duration::from_millis(WAIT), deadline);
            let end = self.now()?;
            if !waited || end < since + WAIT || end >= deadline {
                let _ = self.cancel();
                return Ok(Outcome::Unknown);
            }
        }
        if !still_current() {
            let _ = self.cancel();
            return Ok(Outcome::Unknown);
        }
        let observed = match self.refresh_group(session, source) {
            Ok(state) => project(state, selection),
            Err(_) => return Ok(Outcome::Unknown),
        };
        Ok(plan.reconcile(ack, Some(&observed)))
    }

    /// Cached result is available only for the current unexpired owner receipt.
    /// This does not perform I/O or attest to connection health.
    pub fn latest(&mut self, session: DashboardSession) -> Result<Option<&DashboardRead>, DashboardError> {
        self.check(session)?;
        Ok(self.latest.as_ref())
    }

    fn read_group(&mut self, generation: u64, include_input: bool) -> Result<DashboardRead, DashboardError> {
        let state = self.read(generation, OrdinaryRead::State { include_desktop: true })?;
        if !state.supplied_object() { return Err(DashboardError::InvalidState); }
        let basic = agent_audio::parse_basic(state.body().get().as_bytes())
            .map_err(|_| DashboardError::InvalidState)?;
        let signal_hdr = self.optional(generation, OrdinaryRead::VideoInfo, parse_signal_hdr)?;
        let sound_effect = self.optional(generation, OrdinaryRead::SoundEffect, |wire| {
            agent_audio::parse_sound_effect(wire).ok()
        })?;
        let active_input = if include_input { self.current_input(generation, &state)? } else { None };
        Ok(DashboardRead { basic, active_input, signal_hdr, sound_effect, state_observed_ms: state.observed_at_ms() })
    }

    fn current_input(&mut self, generation: u64, before: &ReadObservation) -> Result<Option<ActiveInput>, DashboardError> {
        match parse_desktop_active(before) {
            Some(true) => return Ok(Some(ActiveInput::Desktop)),
            None => return Ok(None),
            Some(false) => {}
        }
        let Card::Observed(source) = self.optional(generation, OrdinaryRead::LastExternalSource, parse_external_port)? else {
            return Ok(None);
        };
        // A setting alone can be retained from before entering Android desktop.
        // A second correlated state reply must agree it is still external.
        let after = self.read(generation, OrdinaryRead::State { include_desktop: true })?;
        Ok(match parse_desktop_active(&after) {
            Some(false) => Some(source.into()),
            Some(true) => Some(ActiveInput::Desktop),
            None => None,
        })
    }

    fn optional<T>(
        &mut self, generation: u64, read: OrdinaryRead, parse: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<Card<T>, DashboardError> {
        match self.read(generation, read) {
            Ok(reply) if reply.supplied_object() =>
                Ok(parse(reply.body().get().as_bytes()).map_or(Card::Malformed, Card::Observed)),
            Ok(_) => Ok(Card::Malformed),
            Err(DashboardError::Session(SessionError::Read(ReadError::Unsupported))) => Ok(Card::Unsupported),
            Err(DashboardError::Session(SessionError::Read(ReadError::Rejected | ReadError::NotExecuted))) => Ok(Card::Rejected),
            Err(error) => Err(error),
        }
    }

    fn read(&mut self, generation: u64, operation: OrdinaryRead) -> Result<ReadObservation, DashboardError> {
        let read = self.bridge.read(generation, operation).map_err(DashboardError::Session)?;
        if !self.bridge.owns_current_observation(&read) { return Err(DashboardError::Retired); }
        Ok(read)
    }

    pub(crate) fn picture_levels(&mut self, session: DashboardSession) -> Result<PictureLevels, DashboardError> {
        self.check(session)?;
        let levels = self.optional(session.generation, OrdinaryRead::PictureLevels, PictureLevels::parse);
        match levels {
            Ok(Card::Observed(values)) => { self.check(session)?; Ok(values) }
            Ok(Card::Unsupported | Card::Rejected | Card::Malformed) => Ok(PictureLevels::default()),
            Err(error) => { self.cancel()?; Err(error) }
        }
    }

    pub(crate) fn is_ready(&mut self, session: DashboardSession) -> bool { self.check(session).is_ok() }

    fn check(&mut self, session: DashboardSession) -> Result<(), DashboardError> {
        if self.active != Some(session) || self.controller.phase() != (Phase::Ready { session: session.session }) {
            return Err(DashboardError::Retired);
        }
        if let Err(error) = self.bridge.check_current(session.generation) {
            self.cancel()?;
            return Err(DashboardError::Session(error));
        }
        Ok(())
    }

    fn retire(&mut self) -> Result<(), DashboardError> {
        self.active = None;
        self.latest = None;
        if self.generation == u64::MAX {
            self.bridge.retire();
            return Err(DashboardError::Exhausted);
        }
        let generation = self.generation + 1;
        self.bridge.select(generation, None).map_err(DashboardError::Session)?;
        self.generation = generation;
        Ok(())
    }

    fn now(&self) -> Result<u64, DashboardError> {
        self.clock.sample().ok_or(DashboardError::Clock)
    }
}

/// These are picture adjustments, not the independently read backlight.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PictureLevels {
    pub brightness: Option<u8>,
    pub contrast: Option<u8>,
    pub saturation: Option<u8>,
    pub sharpness: Option<u8>,
}

impl PictureLevels {
    fn parse(wire: &[u8]) -> Option<Self> {
        let value = serde_json::from_slice::<serde_json::Value>(wire).ok()?;
        let object = value.as_object()?;
        let level = |key| {
            let v = object.get(key)?;
            let n = match v {
                serde_json::Value::String(s) if !s.is_empty() && s.len() <= 3
                    && s.bytes().all(|b| b.is_ascii_digit()) => s.parse::<u8>().ok(),
                serde_json::Value::Number(n) => u8::try_from(n.as_u64()?).ok(),
                _ => None,
            }?;
            (n <= 100).then_some(n)
        };
        Some(Self { brightness: level("picture_brightness"), contrast: level("picture_contrast"),
            saturation: level("picture_saturation"), sharpness: level("picture_sharpness") })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyError {
    Dashboard(DashboardError),
    Plan(control::Blocked),
    SettleUnavailable,
}

impl From<DashboardError> for ApplyError {
    fn from(value: DashboardError) -> Self { Self::Dashboard(value) }
}

fn project(data: &DashboardRead, (revision, generation, selected_id): (u64, u64, usize)) -> worker::ReadSnapshot {
    let basic = data.basic;
    worker::ReadSnapshot {
        revision, generation, selected_id, backlight: basic.backlight, volume: basic.volume,
        volume_max: basic.volume_max, muted: basic.muted, active_input: data.active_input,
        sound_effects: worker::SoundEffects::NotRead,
        signal_hdr: match data.signal_hdr { Card::Observed(value) => Some(value), _ => None },
    }
}

fn parse_desktop_active(observation: &ReadObservation) -> Option<bool> {
    if !observation.supplied_object() { return None; }
    #[derive(serde::Deserialize)]
    struct State {
        #[serde(rename = "desktopActive")]
        desktop: Option<bool>,
    }
    serde_json::from_str::<State>(observation.body().get()).ok()?.desktop
}

fn parse_external_port(wire: &[u8]) -> Option<Source> {
    let object = serde_json::from_slice::<serde_json::Value>(wire).ok()?;
    let token = object.get(LAST_EXTERNAL_SOURCE_KEY)?;
    let port = match token.as_str() {
        Some("23") => 23, Some("24") => 24, Some("29") => 29, Some("30") => 30,
        Some(_) => return None,
        None => u8::try_from(token.as_u64()?).ok()?,
    };
    Source::try_from(port).ok()
}

// Pinned Python Agent v3 video_signal_info: mandatory integer hdrType,
// flag bool/integer when supplied, else infer from a nonzero hdrType.
// Use the raw validated numeric token so exponent/float forms are not integers
// and large legitimate integer IDs do not coerce or round.
fn parse_signal_hdr(wire: &[u8]) -> Option<bool> {
    use serde_json::value::RawValue;
    #[derive(serde::Deserialize)]
    struct Signal<'a> {
        #[serde(rename = "hdrType", borrow)]
        hdr_type: &'a RawValue,
        #[serde(rename = "isHDR", borrow)]
        flag: Option<&'a RawValue>,
    }
    fn digits(token: &str) -> Option<&str> {
        let digits = token.strip_prefix('-').unwrap_or(token);
        (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(digits)
    }
    let signal: Signal<'_> = serde_json::from_slice(wire).ok()?;
    let hdr_type = digits(signal.hdr_type.get())?;
    match signal.flag.map(RawValue::get) {
        Some("true") => Some(true),
        Some("false") => Some(false),
        Some(flag) if digits(flag).is_some() => Some(flag == "1"),
        _ => Some(hdr_type.bytes().any(|byte| byte != b'0')),
    }
}
