//! Fixture-only update card and check service; no platform or transport adapter.
//! Policy adapted from GProCopilot (MIT, © 2026 silenceLee).
//! See docs/offline-update-policy.md for source pins, license and intentional limits.

use std::cmp::Ordering;
use std::sync::Arc;
pub mod package;

pub const AUTO_CHECK_INTERVAL_SECONDS: i64 = 86_400;
const MAX_VERSION_BYTES: usize = 128;

#[derive(Clone, Debug)]
pub struct Version {
    core: Vec<i64>,
    suffix: Option<String>,
}

impl Version {
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.len() > MAX_VERSION_BYTES {
            return None;
        }
        let raw = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
        let (core, suffix) = match raw.split_once('-') {
            None => (raw, None),
            Some((core, suffix))
                if !suffix.is_empty()
                    && suffix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) =>
            {
                (core, Some(suffix.to_owned()))
            }
            _ => return None,
        };
        let core = core
            .split('.')
            .map(|segment| {
                if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let significant = segment.trim_start_matches('0');
                if significant.is_empty() {
                    Some(0)
                } else {
                    significant.parse().ok()
                }
            })
            .collect::<Option<Vec<i64>>>()?;
        Some(Self { core, suffix })
    }

    pub fn display_string(&self) -> String {
        let mut result = self.core.iter().map(i64::to_string).collect::<Vec<_>>().join(".");
        if let Some(suffix) = &self.suffix {
            result.push('-');
            result.push_str(suffix);
        }
        result
    }

    pub fn is_prerelease(&self) -> bool {
        self.suffix.is_some()
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let nonzero = |v: &[i64]| v.iter().rposition(|&segment| segment != 0).map_or(0, |i| i + 1);
        self.core[..nonzero(&self.core)]
            .cmp(&other.core[..nonzero(&other.core)])
            .then_with(|| match (&self.suffix, &other.suffix) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(lhs), Some(rhs)) => compare_suffix(lhs.as_bytes(), rhs.as_bytes()),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Version {}

fn compare_suffix(mut lhs: &[u8], mut rhs: &[u8]) -> Ordering {
    fn take_number(input: &mut &[u8]) -> usize {
        let end = input.iter().take_while(|b| b.is_ascii_digit()).count();
        let start = input[..end].iter().position(|&b| b != b'0').unwrap_or(end);
        *input = &input[end..];
        start
    }
    while let (Some(&l), Some(&r)) = (lhs.first(), rhs.first()) {
        let ordering = if l.is_ascii_digit() && r.is_ascii_digit() {
            let (prev_lhs, prev_rhs) = (lhs, rhs);
            let start_l = take_number(&mut lhs);
            let start_r = take_number(&mut rhs);
            let l = &prev_lhs[start_l..prev_lhs.len() - lhs.len()];
            let r = &prev_rhs[start_r..prev_rhs.len() - rhs.len()];
            l.len().cmp(&r.len()).then_with(|| l.cmp(r))
        } else {
            let key = |b: u8| if b.is_ascii_digit() { b'0' } else { b.to_ascii_lowercase() };
            lhs = &lhs[1..];
            rhs = &rhs[1..];
            key(l).cmp(&key(r))
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    lhs.len().cmp(&rhs.len())
}

/// A modeled compatibility label, not a claim about an actual OS, binary or package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureTarget {
    Studio,
    Other,
}

/// All fields must match one catalog row exactly. Never use deserialized release data here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseFixture<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub tag: &'a str,
    pub title: &'a str,
    pub notes: &'a str,
    pub target: FixtureTarget,
}

pub const FIXTURE_OLDER: ReleaseFixture<'static> = ReleaseFixture {
    id: "fixture-older",
    version: "1.2",
    tag: "v1.2.0",
    title: "Older fixture",
    notes: "Synthetic old release notes.",
    target: FixtureTarget::Studio,
};
pub const FIXTURE_STABLE: ReleaseFixture<'static> = ReleaseFixture {
    id: "fixture-stable",
    version: "2.10",
    tag: "v2.10.0",
    title: "Stable fixture",
    notes: "Synthetic stable release notes.",
    target: FixtureTarget::Studio,
};
pub const FIXTURE_NEXT: ReleaseFixture<'static> = ReleaseFixture {
    id: "fixture-next",
    version: "3.0",
    tag: "v3.0",
    title: "Next fixture",
    notes: "Synthetic next release notes.",
    target: FixtureTarget::Studio,
};
pub const FIXTURE_PRERELEASE: ReleaseFixture<'static> = ReleaseFixture {
    id: "fixture-preview",
    version: "4.0-rc10",
    tag: "v4.0-RC10",
    title: "Preview fixture",
    notes: "Synthetic preview release notes.",
    target: FixtureTarget::Studio,
};
pub const FIXTURE_INCOMPATIBLE: ReleaseFixture<'static> = ReleaseFixture {
    id: "fixture-incompatible",
    version: "5.0",
    tag: "v5.0",
    title: "Incompatible fixture",
    notes: "Synthetic notes for a different compatibility target.",
    target: FixtureTarget::Other,
};

fn trusted(fixture: ReleaseFixture<'_>) -> Option<ReleaseFixture<'static>> {
    [FIXTURE_OLDER, FIXTURE_STABLE, FIXTURE_NEXT, FIXTURE_PRERELEASE, FIXTURE_INCOMPATIBLE]
        .into_iter()
        .find(|row| *row == fixture)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckRole {
    ManualUi,
    AutomaticScheduler,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    Busy,
    AutomaticDisabled,
    RateLimited,
    CheckInterval,
}

// Identity comparison retains a strong reference in every token; an old token
// cannot hit a new allocation, even across machines with identical inputs.
#[derive(Debug, Clone)]
struct Identity(Arc<()>);

impl Identity {
    fn new() -> Self {
        Self(Arc::new(()))
    }
}
impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Identity {}

/// Opaque one-attempt capability. Only the exact active token can complete a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRequest(Identity);

/// Opaque UI capability for the selection from one particular check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection(Identity);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Unavailable,
    InvalidVersion,
    UntrustedFixture,
    RateLimited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureResult<'a> {
    Release(ReleaseFixture<'a>),
    NoRelease,
    Unavailable,
    InvalidVersion,
    RateLimited { until: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoUpdate {
    NoStableRelease,
    Incompatible,
    CurrentOrOlder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate(NoUpdate),
    Available {
        release: ReleaseFixture<'static>,
        selection: Selection,
        notes_open: bool,
        unignored: bool,
    },
    Failed(Failure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserIntent {
    FullNotes { fixture_id: &'static str },
    DownloadPage { fixture_id: &'static str },
    ReleasesIndex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotesAction {
    Show,
    Later,
    Skip,
    FullNotes,
    DownloadPage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionOutcome {
    Applied,
    Browser(BrowserIntent),
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    Applied,
    Stale,
}

#[derive(Debug)]
struct Active {
    request: CheckRequest,
    started_at: i64,
    role: CheckRole,
}

#[derive(Debug)]
pub struct UpdatePolicy {
    current: Version,
    target: FixtureTarget,
    auto_check_enabled: bool,
    ignored: Option<Version>,
    last_checked_at: Option<i64>,
    rate_limit_until: Option<i64>,
    active: Option<Active>,
    status: Status,
}

impl UpdatePolicy {
    pub fn new(installed_fixture_version: &str, target: FixtureTarget) -> Result<Self, Failure> {
        Ok(Self {
            current: Version::parse(installed_fixture_version).ok_or(Failure::InvalidVersion)?,
            target,
            auto_check_enabled: true,
            ignored: None,
            last_checked_at: None,
            rate_limit_until: None,
            active: None,
            status: Status::Idle,
        })
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn auto_check_enabled(&self) -> bool {
        self.auto_check_enabled
    }

    pub fn set_auto_check_enabled(&mut self, enabled: bool) {
        self.auto_check_enabled = enabled;
    }

    pub fn ignored_version(&self) -> Option<&Version> {
        self.ignored.as_ref()
    }

    pub fn last_checked_at(&self) -> Option<i64> {
        self.last_checked_at
    }

    pub fn rate_limit_until(&self) -> Option<i64> {
        self.rate_limit_until
    }

    /// Caller supplies fixture time in whole seconds. Ordering is exact at signed bounds.
    pub fn begin(&mut self, role: CheckRole, now: i64) -> Result<CheckRequest, Blocked> {
        if self.active.is_some() {
            return Err(Blocked::Busy);
        }
        if role == CheckRole::AutomaticScheduler {
            if !self.auto_check_enabled {
                return Err(Blocked::AutomaticDisabled);
            }
            if self.rate_limit_until.is_some_and(|deadline| now < deadline) {
                return Err(Blocked::RateLimited);
            }
            if self.last_checked_at.is_some_and(|last| {
                i128::from(now) - i128::from(last) < i128::from(AUTO_CHECK_INTERVAL_SECONDS)
            }) {
                return Err(Blocked::CheckInterval);
            }
        }

        let request = CheckRequest(Identity::new());
        self.active = Some(Active { request: request.clone(), started_at: now, role });
        self.status = Status::Checking;
        Ok(request)
    }

    /// Called by the fixture-result producer. Stale results cannot mutate status or clocks.
    pub fn complete(&mut self, request: &CheckRequest, result: FixtureResult<'_>) -> Completion {
        if !self.active.as_ref().is_some_and(|active| &active.request == request) {
            return Completion::Stale;
        }
        let Some(active) = self.active.take() else { return Completion::Stale };
        let manual = active.role == CheckRole::ManualUi;
        let success = |this: &mut Self| {
            this.last_checked_at = Some(active.started_at);
            this.rate_limit_until = None;
        };
        let failure = |error| if manual { Status::Failed(error) } else { Status::Idle };
        let no_update = |reason| if manual { Status::UpToDate(reason) } else { Status::Idle };

        self.status = match result {
            FixtureResult::Release(input) => match trusted(input) {
                None => failure(Failure::UntrustedFixture),
                Some(release) => match Version::parse(release.version) {
                    None => failure(Failure::InvalidVersion),
                    Some(latest) => {
                        success(self);
                        let unignored = self.ignored.as_ref() != Some(&latest);
                        if latest.is_prerelease() {
                            no_update(NoUpdate::NoStableRelease)
                        } else if release.target != self.target {
                            no_update(NoUpdate::Incompatible)
                        } else if latest <= self.current {
                            no_update(NoUpdate::CurrentOrOlder)
                        } else if manual || unignored {
                            Status::Available {
                                release,
                                selection: Selection(active.request.0),
                                notes_open: manual,
                                unignored,
                            }
                        } else {
                            Status::Idle
                        }
                    }
                },
            },
            FixtureResult::NoRelease => {
                success(self);
                no_update(NoUpdate::NoStableRelease)
            }
            FixtureResult::Unavailable => failure(Failure::Unavailable),
            FixtureResult::InvalidVersion => failure(Failure::InvalidVersion),
            FixtureResult::RateLimited { until } => {
                self.rate_limit_until = Some(until);
                failure(Failure::RateLimited)
            }
        };
        Completion::Applied
    }

    /// UI-only selection actions; the current selection must match, not just its version.
    pub fn notes_action(&mut self, selection: &Selection, action: NotesAction) -> ActionOutcome {
        let Status::Available {
            release,
            selection: current,
            notes_open,
            ..
        } = &mut self.status
        else {
            return ActionOutcome::Rejected;
        };
        if current != selection || (action != NotesAction::Show && !*notes_open) {
            return ActionOutcome::Rejected;
        }
        match action {
            NotesAction::Show => *notes_open = true,
            NotesAction::Later => *notes_open = false,
            NotesAction::Skip => {
                self.ignored = Version::parse(release.version);
                self.status = Status::Idle;
            }
            NotesAction::FullNotes => {
                return ActionOutcome::Browser(BrowserIntent::FullNotes { fixture_id: release.id });
            }
            NotesAction::DownloadPage => {
                *notes_open = false;
                return ActionOutcome::Browser(BrowserIntent::DownloadPage { fixture_id: release.id });
            }
        }
        ActionOutcome::Applied
    }

    /// Failure-banner escape hatch, not a fetch, a URL, or a launch.
    pub fn failure_browser_intent(&self) -> ActionOutcome {
        if matches!(self.status, Status::Failed(_)) {
            ActionOutcome::Browser(BrowserIntent::ReleasesIndex)
        } else {
            ActionOutcome::Rejected
        }
    }
}
