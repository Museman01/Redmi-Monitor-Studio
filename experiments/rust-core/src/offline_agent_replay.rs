//! One-shot, in-memory replay of a fictional Agent v3 state read.
//!
//! This fixture cannot establish real authorization, live connectivity, or
//! hardware freshness. It neither opens nor accepts a transport.

use crate::{
    agent_audio::{parse_basic, BasicAudio, BodyError},
    agent_identity::{
        AgentDeviceId, DeviceScope, Endpoint, KnownDeviceStore, ProvisionedDevices,
        SavedCredential, StoreError,
    },
    agent_trusted_session::{
        Authenticated, AuthenticatedChannel, AuthenticatedProvider, OrdinaryRead, ProviderError,
        ReadObservation, SessionBridge, SessionError,
    },
    offline_overview::{self, OverviewFixture, OverviewReport, Read},
};
use std::io::Cursor;

/// The only fictional identity recognized by this replay.
pub const DEVICE_ID: &str = "0123456789abcdef0123456789abcdef";
const GENERATION: u64 = 1;
const TICK: u64 = 10;

fn fixture_scope() -> DeviceScope {
    DeviceScope {
        endpoint: Endpoint::new("monitor.invalid", 9911).expect("fixed fixture endpoint"),
        device_id: AgentDeviceId::new(DEVICE_ID).expect("fixed fixture ID"),
    }
}

struct FixtureHandle;

struct FixtureStore(DeviceScope);

impl KnownDeviceStore for FixtureStore {
    type Handle = FixtureHandle;

    fn load(
        &mut self,
        id: &AgentDeviceId,
    ) -> Result<Option<SavedCredential<Self::Handle>>, StoreError> {
        Ok((id == &self.0.device_id)
            .then(|| SavedCredential::from_store(self.0.clone(), FixtureHandle)))
    }
}

struct FixtureProvider<'a>(Option<Authenticated<FixtureChannel<'a>>>);

impl<'a> AuthenticatedProvider<FixtureHandle> for FixtureProvider<'a> {
    type Channel = FixtureChannel<'a>;

    fn establish(
        &mut self,
        selected: &DeviceScope,
        generation: u64,
        _: FixtureHandle,
        _: u64,
    ) -> Result<Authenticated<Self::Channel>, ProviderError> {
        self.0
            .take()
            .filter(|p| &p.verified_scope == selected && p.verified_generation == generation)
            .ok_or(ProviderError::AuthenticationFailed)
    }
}

struct FixtureChannel<'a> {
    input: Cursor<&'a [u8]>,
    sent: bool,
}

impl<'a> AuthenticatedChannel for FixtureChannel<'a> {
    type Input = Cursor<&'a [u8]>;

    fn send_line(&mut self, request: &[u8], _: u64) -> Result<(), ProviderError> {
        let expected = serde_json::json!({"t":"req","id":1,"cmd":"state","p":{"desktop":true}});
        if self.sent
            || request.last() != Some(&b'\n')
            || serde_json::from_slice(request).ok().as_ref() != Some(&expected)
        {
            return Err(ProviderError::Unavailable);
        }
        self.sent = true;
        Ok(())
    }

    fn input(&mut self) -> &mut Self::Input {
        &mut self.input
    }
}

/// A replayed state and its source envelope metadata. The tick is a fixture
/// constant, the scope is fictional, and the report is never a connection or
/// authorization claim. Debug output intentionally omits the fixture body.
#[derive(Debug)]
pub struct FixtureState {
    source: ReadObservation,
    state: Result<BasicAudio, BodyError>,
    overview: OverviewReport,
}

impl FixtureState {
    pub fn scope(&self) -> &DeviceScope {
        self.source.scope()
    }

    pub fn generation(&self) -> u64 {
        self.source.generation()
    }

    pub fn request_id(&self) -> i64 {
        self.source.request_id()
    }

    pub fn observed_at_fixture_ms(&self) -> u64 {
        self.source.observed_at_ms()
    }

    /// The exact body object accepted by the reader, including number spelling.
    /// Per the reader contract, a missing/non-object body is normalized to
    /// `{}`; this is not necessarily the original entire response frame.
    pub fn accepted_body(&self) -> &str {
        self.source.body().get()
    }

    pub fn state(&self) -> Result<BasicAudio, BodyError> {
        self.state
    }

    pub fn overview(&self) -> &OverviewReport {
        &self.overview
    }
}

/// Replay a literal fictional hello and response stream without I/O. The
/// private fixture provider supplies fixed attestation metadata independently
/// of the hello. Nothing in a reply can select the scope, and events and
/// unmatched response IDs cannot supply observations.
pub fn replay_state(hello: &[u8], responses: &[u8]) -> Result<FixtureState, SessionError> {
    // Avoid copying an unbounded hello into the owned provider attestation.
    // Allow framing (CRLF) in addition to the existing body size limit.
    if hello.len() > crate::agent_read::MAX_LINE + 2 {
        return Err(SessionError::Read(crate::agent_read::ReadError::Malformed));
    }
    let scope = fixture_scope();
    let mut provider = FixtureProvider(Some(Authenticated {
        verified_scope: scope.clone(),
        verified_generation: GENERATION,
        expires_at_ms: 5_000,
        verified_hello: hello.to_vec(),
        channel: FixtureChannel {
            input: Cursor::new(responses),
            sent: false,
        },
    }));
    run(scope, &mut provider)
}

fn run(
    selected: DeviceScope,
    provider: &mut FixtureProvider<'_>,
) -> Result<FixtureState, SessionError> {
    let scope = fixture_scope();
    let allowed = ProvisionedDevices::new([scope.clone()]).map_err(SessionError::Identity)?;
    let mut bridge = SessionBridge::new(|| TICK)?;
    bridge.select(GENERATION, Some(selected))?;
    bridge.establish(GENERATION, &allowed, &mut FixtureStore(scope), provider)?;
    let source = bridge.read(
        GENERATION,
        OrdinaryRead::State {
            include_desktop: true,
        },
    )?;
    if !bridge.owns_current_observation(&source) {
        return Err(SessionError::StaleSelection);
    }
    let state = parse_basic(source.body().get().as_bytes());
    let overview = offline_overview::project(OverviewFixture {
        device_state: state.map_or(Read::Failed, Read::Observed),
        ..OverviewFixture::default()
    });
    Ok(FixtureState { source, state, overview })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_identity::IdentityError;

    #[test]
    fn fixture_runner_checks_scope_and_requires_provider_attestation() {
        let mut wrong = fixture_scope();
        wrong.endpoint = Endpoint::new("sibling.invalid", 9911).unwrap();
        let mut provider = FixtureProvider(Some(Authenticated {
            verified_scope: fixture_scope(),
            verified_generation: GENERATION,
            expires_at_ms: 5_000,
            verified_hello: Vec::new(),
            channel: FixtureChannel { input: Cursor::new(&[]), sent: false },
        }));
        assert_eq!(
            run(wrong, &mut provider).unwrap_err(),
            SessionError::Identity(IdentityError::OutsideProvisionedScope)
        );
        assert!(provider.0.is_some());
        assert_eq!(
            run(fixture_scope(), &mut FixtureProvider(None)).unwrap_err(),
            SessionError::Provider(ProviderError::AuthenticationFailed)
        );
    }
}
