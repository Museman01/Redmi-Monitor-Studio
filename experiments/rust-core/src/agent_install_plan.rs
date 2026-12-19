//! D02 pinned APK admission and one-shot install planning on a separately
//! authorized ADB route. No process, transport, shell or filesystem is opened.

use crate::agent_apk::{verify_pinned_apk, PINNED_VERSION_CODE};
use crate::agent_identity::DeviceScope;
use crate::agent_provision_lifecycle::{Attempt, FixtureLifecycle, FixtureOwner, Progress, StepResult};
use std::num::NonZeroU32;

const MAX_REPORT: usize = 8192;

pub mod adb_process;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorizedRoute {
    pub scope: DeviceScope,
    /// Replaced when either the owner or the ADB server/transport is replaced.
    pub generation: u64,
    pub transport_id: NonZeroU32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Installed {
    Absent,
    Version(NonZeroU32),
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallMode {
    Fresh,
    Upgrade,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    NotNeeded,
    InstalledUnknown,
    UnverifiedPackage,
    SignerUnknown,
    SignatureRejected,
    SignerMismatch,
    ToolUnavailable,
    StaleApproval,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolStatus {
    Success,
    Failed,
    Unknown,
}

/// Host-supplied result of a pinned-tool invocation with bounded capture.
/// No stderr text or command line is retained in planner results.
pub struct ToolReport {
    pub status: ToolStatus,
    pub stdout: Vec<u8>,
}

/// A trusted host adapter must run an established Android apksigner tool
/// against exactly the supplied immutable snapshot in a private staging area.
/// The adapter captures at most max_output bytes, runs without shell/ambient
/// path selection, and treats truncation or abnormal termination as Unknown.
pub trait PackageVerifier {
    fn verify_apk(&mut self, snapshot: &[u8], max_output: usize) -> ToolReport;
}

pub struct InstallRequest<'a> {
    route: &'a AuthorizedRoute,
    mode: InstallMode,
    installed: Installed,
    bytes: &'a [u8],
}

impl InstallRequest<'_> {
    pub fn route(&self) -> &AuthorizedRoute {
        self.route
    }

    pub fn mode(&self) -> InstallMode {
        self.mode
    }

    pub fn installed(&self) -> Installed {
        self.installed
    }

    pub fn apk(&self) -> &[u8] {
        self.bytes
    }
}

/// Trusted adapter consuming one exact request. It must recheck the selected
/// owner's current route and installed-package observation before dispatch.
/// Use the exact ADB transport ID on the same approved server generation; no
/// default device, reconnect, downgrade, generic shell, or retry. Materialize
/// only the supplied bytes as an app-private APK, never a caller path.
pub trait InstallDriver {
    fn install_once(&mut self, request: InstallRequest<'_>, max_output: usize) -> ToolReport;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InstallOutcome {
    /// A reported success, not installed-version or session proof.
    ReportedSuccess,
    /// The invocation reported failure; there is no automatic retry.
    Rejected,
    /// Completion is unconfirmed; require a fresh exact observation.
    Unknown,
}

impl InstallOutcome {
    fn lifecycle_observation(self) -> StepResult {
        match self {
            Self::ReportedSuccess => StepResult::Observed,
            Self::Rejected | Self::Unknown => StepResult::Failed,
        }
    }
}

/// Latest owner-approved route and package evidence from the trusted host.
/// This snapshot carries no permission to claim or dispatch an install twice.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CurrentInstall {
    pub owner: FixtureOwner,
    pub route: AuthorizedRoute,
    pub installed: Installed,
    pub signer_sha256: [u8; 32],
}

/// A single claim on one active lifecycle Install phase. The claim is never
/// refunded after a verification error or conflict; use a new lifecycle attempt
/// and a freshly approved observation.
pub struct Approval {
    ticket: Attempt,
    current: CurrentInstall,
}

impl Approval {
    pub fn claim(
        lifecycle: &mut FixtureLifecycle,
        ticket: &Attempt,
        current: CurrentInstall,
    ) -> Result<Self, PlanError> {
        if current.route.generation != current.owner.generation
            || !lifecycle.claim_install_slot(ticket, current.owner)
        {
            return Err(PlanError::StaleApproval);
        }
        Ok(Self { ticket: ticket.clone(), current })
    }
}

/// Non-copy completion for the original opaque ticket only. Supply fresh
/// post-run owner/route/package-approval evidence before committing it.
/// Dropping or rejecting a receipt never creates lifecycle success.
pub struct InstallReceipt {
    approval: Approval,
    outcome: InstallOutcome,
}

impl InstallReceipt {
    pub fn apply(
        self,
        lifecycle: &mut FixtureLifecycle,
        current: &CurrentInstall,
    ) -> Result<Progress, PlanError> {
        let approval = self.approval;
        if !approval.matches(lifecycle, current) {
            return Err(PlanError::StaleApproval);
        }
        lifecycle.observe_claimed_install(
            &approval.ticket,
            current.owner,
            self.outcome.lifecycle_observation(),
        ).map_err(|_| PlanError::StaleApproval)
    }
}

impl Approval {
    fn matches(&self, lifecycle: &FixtureLifecycle, current: &CurrentInstall) -> bool {
        // The observed installed version may legitimately have changed after
        // dispatch. Match ownership and the same signer separately at receipt
        // admission; post-install version still requires its own readback.
        self.current.owner == current.owner && self.current.route == current.route
            && self.current.signer_sha256 == current.signer_sha256
            && lifecycle.matches_claimed_install(&self.ticket, current.owner)
    }
}

/// A single approved install plan. Its immutable package cannot be replaced
/// between verification and dispatch, and dispatch consumes the plan.
pub struct InstallPlan {
    approval: Approval,
    bytes: Box<[u8]>,
    mode: InstallMode,
}

impl InstallPlan {
    pub fn stage(
        approval: Approval,
        bytes: Box<[u8]>,
        verifier: &mut impl PackageVerifier,
    ) -> Result<Self, PlanError> {
        Self::checked(approval, bytes, verifier, |bytes| verify_pinned_apk(bytes).is_ok())
    }

    fn checked(
        approval: Approval,
        bytes: Box<[u8]>,
        verifier: &mut impl PackageVerifier,
        verify_pin: impl FnOnce(&[u8]) -> bool,
    ) -> Result<Self, PlanError> {
        let mode = match approval.current.installed {
            Installed::Absent => InstallMode::Fresh,
            Installed::Version(v) if v.get() < PINNED_VERSION_CODE => InstallMode::Upgrade,
            Installed::Version(_) => return Err(PlanError::NotNeeded),
            Installed::Unknown => return Err(PlanError::InstalledUnknown),
        };
        if !verify_pin(&bytes) {
            return Err(PlanError::UnverifiedPackage);
        }
        let report = verifier.verify_apk(&bytes, MAX_REPORT);
        match report.status {
            ToolStatus::Success => {}
            ToolStatus::Failed => return Err(PlanError::SignatureRejected),
            ToolStatus::Unknown => return Err(PlanError::ToolUnavailable),
        }
        if signer(&report.stdout)? != approval.current.signer_sha256 {
            return Err(PlanError::SignerMismatch);
        }
        Ok(Self {
            approval,
            mode,
            bytes,
        })
    }

    pub fn dispatch(
        self,
        lifecycle: &FixtureLifecycle,
        current: &CurrentInstall,
        driver: &mut impl InstallDriver,
    ) -> Result<InstallReceipt, PlanError> {
        if !self.approval.matches(lifecycle, current)
            || current.installed != self.approval.current.installed
        {
            return Err(PlanError::StaleApproval);
        }
        let report = driver.install_once(InstallRequest {
            route: &current.route, mode: self.mode, installed: current.installed, bytes: &self.bytes,
        }, MAX_REPORT);
        let outcome = if report.stdout.len() > MAX_REPORT {
            InstallOutcome::Unknown
        } else {
            match report.status {
                ToolStatus::Success => match report.stdout.as_slice() {
                    b"Success\n" | b"Success\r\n" |
                    b"Performing Streamed Install\nSuccess\n" |
                    b"Performing Streamed Install\r\nSuccess\r\n" => {
                        InstallOutcome::ReportedSuccess
                    }
                    _ => InstallOutcome::Unknown,
                },
                ToolStatus::Failed => InstallOutcome::Rejected,
                ToolStatus::Unknown => InstallOutcome::Unknown,
            }
        };
        Ok(InstallReceipt { approval: self.approval, outcome })
    }

}

fn signer(input: &[u8]) -> Result<[u8; 32], PlanError> {
    let invalid = PlanError::SignerUnknown;
    if input.len() > MAX_REPORT || input.contains(&0) {
        return Err(invalid);
    }
    let input = std::str::from_utf8(input).map_err(|_| invalid)?;
    let mut count = false;
    let mut verified = false;
    let mut found = None;
    for line in input.lines() {
        if line == "Verifies" {
            if verified { return Err(invalid); }
            verified = true;
        }
        if line.starts_with("Number of signers:") {
            if count || line != "Number of signers: 1" {
                return Err(invalid);
            }
            count = true;
        }
        if line.starts_with("Signer #") && line.contains(" certificate SHA-256 digest:") {
            let hash = line.strip_prefix("Signer #1 certificate SHA-256 digest: ")
                .ok_or(invalid)?;
            if found.is_some() || hash.len() != 64 {
                return Err(invalid);
            }
            let mut bytes = [0; 32];
            let nibble = |b| match b {
                b'0'..=b'9' => Ok(b - b'0'),
                b'a'..=b'f' => Ok(b - b'a' + 10),
                b'A'..=b'F' => Ok(b - b'A' + 10),
                _ => Err(invalid),
            };
            for (byte, pair) in bytes.iter_mut().zip(hash.as_bytes().chunks_exact(2)) {
                *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
            }
            found = Some(bytes);
        }
    }
    if !count || !verified {
        return Err(invalid);
    }
    found.ok_or(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_identity::{AgentDeviceId, Endpoint};
    use crate::agent_provision_lifecycle::{
        FixturePin, FixtureSession, FixtureTarget, Observation, Phase, Readiness, SettingReading,
    };
    use std::{cell::Cell, rc::Rc};

    fn owner() -> CurrentInstall {
        CurrentInstall {
            owner: FixtureOwner {
                target: FixtureTarget { device_slot: 1, host_slot: 2, endpoint_slot: 3 },
                generation: 71,
            },
            route: AuthorizedRoute {
                scope: DeviceScope {
                    endpoint: Endpoint::new("fixture.invalid", 45800).unwrap(),
                    device_id: AgentDeviceId::new("0123456789abcdef0123456789abcdef").unwrap(),
                },
                generation: 71,
                transport_id: NonZeroU32::new(8).unwrap(),
            },
            installed: Installed::Version(NonZeroU32::new(11).unwrap()),
            signer_sha256: [0xab; 32],
        }
    }

    fn install_phase(current: &CurrentInstall) -> (FixtureLifecycle, Attempt) {
        let mut life = FixtureLifecycle::default();
        let session = FixtureSession::Authenticated { version: Some(11) };
        let ticket = life.begin_upgrade(Readiness {
            saved: true, owner: Some(current.owner), session, pin: FixturePin::Matched,
        }).unwrap();
        life.observe(&ticket, Some(current.owner),
            Observation::Baseline { session, setting: SettingReading::On }).unwrap();
        life.observe(&ticket, Some(current.owner),
            Observation::DebugConnection(StepResult::Observed)).unwrap();
        assert_eq!(life.phase(), Some(Phase::Install));
        (life, ticket)
    }

    fn report() -> Vec<u8> {
        format!("Verifies\nNumber of signers: 1\nSigner #1 certificate SHA-256 digest: {}\n",
            "ab".repeat(32)).into_bytes()
    }

    struct Verifier(usize, Vec<u8>);
    impl PackageVerifier for Verifier {
        fn verify_apk(&mut self, bytes: &[u8], limit: usize) -> ToolReport {
            self.0 += 1;
            assert_eq!(bytes, b"synthetic");
            assert_eq!(limit, MAX_REPORT);
            ToolReport { status: ToolStatus::Success, stdout: self.1.clone() }
        }
    }

    struct Driver {
        calls: usize,
        reply: ToolReport,
        rotate: Option<Rc<Cell<u64>>>,
    }

    impl InstallDriver for Driver {
        fn install_once(&mut self, request: InstallRequest<'_>, limit: usize) -> ToolReport {
            self.calls += 1;
            assert_eq!(request.route(), &owner().route);
            assert_eq!(request.mode(), InstallMode::Upgrade);
            assert_eq!(request.installed(), owner().installed);
            assert_eq!(request.apk(), b"synthetic");
            assert_eq!(limit, MAX_REPORT);
            if let Some(generation) = &self.rotate {
                generation.set(generation.get() + 1);
            }
            ToolReport { status: self.reply.status, stdout: self.reply.stdout.clone() }
        }
    }

    fn driver() -> Driver {
        Driver {
            calls: 0,
            reply: ToolReport { status: ToolStatus::Success, stdout: b"Success\n".to_vec() },
            rotate: None,
        }
    }

    fn synthetic(approval: Approval, verifier: &mut Verifier) -> Result<InstallPlan, PlanError> {
        InstallPlan::checked(approval, b"synthetic".to_vec().into_boxed_slice(),
            verifier, |bytes| bytes == b"synthetic")
    }

    #[test]
    fn production_pin_failure_burns_grant_before_tool_and_cannot_reclaim_ticket() {
        let current = owner();
        let (mut life, ticket) = install_phase(&current);
        let approval = Approval::claim(&mut life, &ticket, current.clone()).unwrap();
        let mut verify = Verifier(0, report());
        assert_eq!(InstallPlan::stage(approval, Box::new([0; 9]), &mut verify).err(),
            Some(PlanError::UnverifiedPackage));
        assert_eq!(verify.0, 0);
        assert!(Approval::claim(&mut life, &ticket, current.clone()).is_err());
        assert!(life.observe(&ticket, Some(current.owner),
            Observation::Install(StepResult::Observed)).is_err());
        assert_eq!(life.phase(), Some(Phase::Install));
    }

    #[test]
    fn rejects_bad_signature_reports_without_reusable_approval() {
        for stdout in [
            b"Number of signers: 1\n".to_vec(),
            format!("{}Signer #2 certificate SHA-256 digest: {}\n",
                String::from_utf8(report()).unwrap(), "ab".repeat(32)).into_bytes(),
            vec![b' '; MAX_REPORT + 1],
            vec![0xff],
        ] {
            let current = owner();
            let (mut life, ticket) = install_phase(&current);
            let approval = Approval::claim(&mut life, &ticket, current.clone()).unwrap();
            assert_eq!(synthetic(approval, &mut Verifier(0, stdout)).err(), Some(PlanError::SignerUnknown));
            assert!(Approval::claim(&mut life, &ticket, current).is_err());
        }
    }

    #[test]
    fn changed_pre_dispatch_baseline_or_route_never_reaches_driver() {
        for which in 0..4 {
            let mut current = owner();
            let (mut life, ticket) = install_phase(&current);
            let approval = Approval::claim(&mut life, &ticket, current.clone()).unwrap();
            let plan = synthetic(approval, &mut Verifier(0, report())).unwrap();
            match which {
                0 => current.route.generation += 1,
                1 => current.route.transport_id = NonZeroU32::new(9).unwrap(),
                2 => current.installed = Installed::Absent,
                _ => current.signer_sha256 = [0xff; 32],
            }
            let mut backend = driver();
            assert_eq!(plan.dispatch(&life, &current, &mut backend).err(), Some(PlanError::StaleApproval));
            assert_eq!(backend.calls, 0);
        }
    }

    #[test]
    fn owner_rotation_during_install_cannot_produce_a_lifecycle_success() {
        let mut current = owner();
        let (mut life, ticket) = install_phase(&current);
        let approval = Approval::claim(&mut life, &ticket, current.clone()).unwrap();
        let plan = synthetic(approval, &mut Verifier(0, report())).unwrap();
        let tracker = Rc::new(Cell::new(current.route.generation));
        let mut backend = driver();
        backend.rotate = Some(tracker.clone());
        let receipt = plan.dispatch(&life, &current, &mut backend).unwrap();
        current.route.generation = tracker.get();
        current.owner.generation = tracker.get();
        assert_eq!(receipt.apply(&mut life, &current), Err(PlanError::StaleApproval));
        assert_eq!(life.phase(), Some(Phase::Install));
    }

    #[test]
    fn old_receipt_cannot_advance_a_different_current_ticket_in_same_owner_scope() {
        let current = owner();
        let (mut life, ticket) = install_phase(&current);
        let (mut other, other_ticket) = install_phase(&current);
        let approval = Approval::claim(&mut life, &ticket, current.clone()).unwrap();
        let _other_approval = Approval::claim(&mut other, &other_ticket, current.clone()).unwrap();
        let plan = synthetic(approval, &mut Verifier(0, report())).unwrap();
        let receipt = plan.dispatch(&life, &current, &mut driver()).unwrap();
        assert_eq!(receipt.apply(&mut other, &current), Err(PlanError::StaleApproval));
        assert_eq!(other.phase(), Some(Phase::Install));
    }

    #[test]
    fn fresh_exact_receipt_advances_only_its_install_phase() {
        let mut current = owner();
        let (mut life, ticket) = install_phase(&current);
        let approval = Approval::claim(&mut life, &ticket, current.clone()).unwrap();
        let plan = synthetic(approval, &mut Verifier(0, report())).unwrap();
        let receipt = plan.dispatch(&life, &current, &mut driver()).unwrap();
        current.installed = Installed::Version(NonZeroU32::new(12).unwrap());
        assert_eq!(receipt.apply(&mut life, &current), Ok(Progress::Awaiting(Phase::Reconnect)));
    }
}
