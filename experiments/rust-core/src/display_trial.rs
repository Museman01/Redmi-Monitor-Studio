//! Fail-closed transaction protocol for display changes that can lose the picture.
//! No live adapter is registered. A UI countdown is not a recovery mechanism.
use std::time::Duration;

pub const ROLLBACK_AFTER: Duration = Duration::from_secs(120);

#[derive(Debug, PartialEq, Eq)]
pub enum Blocked {
    NoChange,
    StaleOrUnsupported,
    RecoveryUnavailable,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResultState {
    Kept,
    Restored,
    RecoveryPending,
    RestoreUnverified,
}

/// Must observe live applied state, not cached firmware preferences. The binding
/// must include the device, active input, and topology/session generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation<B, S> {
    pub binding: B,
    pub state: S,
}

/// Contract for an independently tested restore channel. All calls must be
/// bounded. No implementation may use an in-app/UI timer or depend on the
/// changed video link for restore. A failed apply may already have mutated
/// state. The watchdog must own the apply/restore ordering, reject late
/// commands, and lock out a second trial on the same output until resolved.
pub trait IndependentRecovery {
    type Binding: Eq;
    type State: Eq;
    type Lease;

    /// Returns fresh applied state only if the complete requested state is
    /// supported on the selected device/input. No writes or implicit fallback.
    fn preflight(
        &mut self,
        selected: &Self::Binding,
        desired: &Self::State,
    ) -> Option<Observation<Self::Binding, Self::State>>;

    /// Atomically validates the before-state again and acknowledges an armed
    /// watchdog, bound to the before-state and desired state. The independent
    /// clock starts at arm; a lost app or dropped lease must NOT cancel it.
    fn arm(
        &mut self,
        before: &Observation<Self::Binding, Self::State>,
        desired: &Self::State,
        timeout: Duration,
    ) -> Option<Self::Lease>;

    /// One-use change; the watchdog rejects a stale binding or expired lease.
    fn apply_once(&mut self, lease: &Self::Lease) -> bool;

    /// Live readback must identify the bound physical output and report its
    /// complete applied state.
    fn observe(
        &mut self,
        lease: &Self::Lease,
    ) -> Option<Observation<Self::Binding, Self::State>>;

    /// Atomically check deadline (<120s), binding and matching applied state;
    /// only then cancel restoration. False must leave recovery armed.
    fn keep_if_current(&mut self, lease: &Self::Lease) -> bool;

    /// Ask the independent watchdog to restore now. A false result leaves
    /// its timed restore scheduled. A true result still requires live readback.
    fn restore_now(&mut self, lease: &Self::Lease) -> bool;
}

#[must_use = "the watchdog remains armed unless the trial is resolved"]
pub struct Trial<R: IndependentRecovery> {
    lease: R::Lease,
    before: Observation<R::Binding, R::State>,
    desired: R::State,
}

pub enum Start<R: IndependentRecovery> {
    AwaitingConfirmation(Trial<R>),
    Blocked(Blocked),
    ApplyFailed(ResultState),
}

impl<R: IndependentRecovery> Trial<R> {
    pub fn start(recovery: &mut R, selected: &R::Binding, desired: R::State) -> Start<R> {
        let before = match recovery.preflight(selected, &desired) {
            Some(observation) if &observation.binding == selected => observation,
            _ => return Start::Blocked(Blocked::StaleOrUnsupported),
        };
        if before.state == desired {
            return Start::Blocked(Blocked::NoChange);
        }
        let Some(lease) = recovery.arm(&before, &desired, ROLLBACK_AFTER) else {
            return Start::Blocked(Blocked::RecoveryUnavailable);
        };
        let trial = Self { lease, before, desired };
        if !recovery.apply_once(&trial.lease) || !trial.matches_desired(recovery) {
            return Start::ApplyFailed(trial.restore(recovery));
        }
        Start::AwaitingConfirmation(trial)
    }

    /// Call only after the person explicitly confirms the tested picture.
    /// Consumes the trial so delayed/replayed input cannot keep it twice.
    pub fn confirm(self, recovery: &mut R) -> ResultState {
        if self.matches_desired(recovery) && recovery.keep_if_current(&self.lease) {
            ResultState::Kept
        } else {
            self.restore(recovery)
        }
    }

    pub fn restore(self, recovery: &mut R) -> ResultState {
        if !recovery.restore_now(&self.lease) {
            return ResultState::RecoveryPending;
        }
        match recovery.observe(&self.lease) {
            Some(actual) if actual == self.before => ResultState::Restored,
            _ => ResultState::RestoreUnverified,
        }
    }

    fn matches_desired(&self, recovery: &mut R) -> bool {
        recovery.observe(&self.lease).is_some_and(|actual| {
            actual.binding == self.before.binding && actual.state == self.desired
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Watchdog {
        trace: Vec<&'static str>,
        binding: u8,
        current: bool,
        elapsed: Duration,
        armed: bool,
        deny_arm: bool,
        lose_apply_reply: bool,
        unreadable: bool,
        deny_early_restore: bool,
        wrong_restore: bool,
    }

    impl Watchdog {
        fn elapse(&mut self, seconds: u64) {
            self.elapsed = Duration::from_secs(seconds);
            if self.elapsed >= ROLLBACK_AFTER && self.armed {
                self.current = false;
                self.armed = false;
            }
        }
    }

    impl IndependentRecovery for Watchdog {
        type Binding = u8;
        type State = bool;
        type Lease = ();

        fn preflight(&mut self, _: &u8, _: &bool) -> Option<Observation<u8, bool>> {
            self.trace.push("preflight");
            self.observe(&())
        }

        fn arm(&mut self, _: &Observation<u8, bool>, _: &bool, timeout: Duration) -> Option<()> {
            self.trace.push("arm");
            assert_eq!(timeout, Duration::from_secs(120));
            self.armed = !self.deny_arm;
            self.armed.then_some(())
        }

        fn apply_once(&mut self, _: &()) -> bool {
            self.trace.push("apply");
            assert!(self.armed);
            self.current = true;
            !self.lose_apply_reply
        }

        fn observe(&mut self, _: &()) -> Option<Observation<u8, bool>> {
            (!self.unreadable).then_some(Observation { binding: self.binding, state: self.current })
        }

        fn keep_if_current(&mut self, _: &()) -> bool {
            self.trace.push("keep");
            if !self.armed || self.elapsed >= ROLLBACK_AFTER || self.binding != 0 || !self.current {
                return false;
            }
            self.armed = false;
            true
        }

        fn restore_now(&mut self, _: &()) -> bool {
            self.trace.push("restore");
            if self.deny_early_restore {
                return false;
            }
            self.current = self.wrong_restore;
            self.armed = false;
            true
        }
    }

    fn begin(w: &mut Watchdog) -> Trial<Watchdog> {
        match Trial::start(w, &0, true) {
            Start::AwaitingConfirmation(t) => t,
            _ => panic!("trial should start"),
        }
    }

    #[test]
    fn requires_independent_arm_before_change() {
        let mut w = Watchdog { deny_arm: true, ..Default::default() };
        assert!(matches!(Trial::start(&mut w, &0, true), Start::Blocked(Blocked::RecoveryUnavailable)));
        assert_eq!(w.trace, ["preflight", "arm"]);
        assert!(!w.current);
    }

    #[test]
    fn refuses_stale_binding_and_noop_before_arm() {
        let mut w = Watchdog { binding: 1, ..Default::default() };
        assert!(matches!(Trial::start(&mut w, &0, true), Start::Blocked(Blocked::StaleOrUnsupported)));
        assert!(matches!(Trial::start(&mut w, &1, false), Start::Blocked(Blocked::NoChange)));
        assert_eq!(w.trace, ["preflight", "preflight"]);
    }

    #[test]
    fn lost_apply_reply_recovers_without_replaying() {
        let mut w = Watchdog { lose_apply_reply: true, ..Default::default() };
        assert!(matches!(Trial::start(&mut w, &0, true), Start::ApplyFailed(ResultState::Restored)));
        assert_eq!(w.trace, ["preflight", "arm", "apply", "restore"]);
        assert!(!w.current);
    }

    #[test]
    fn only_matching_and_timely_confirmation_can_keep() {
        let mut w = Watchdog::default();
        let t = begin(&mut w);
        w.elapse(119);
        assert_eq!(t.confirm(&mut w), ResultState::Kept);
        w.elapse(120);
        assert!(w.current);
    }

    #[test]
    fn exact_deadline_and_dropped_app_restore_without_confirmation() {
        let mut w = Watchdog::default();
        {
            let _unconfirmed = begin(&mut w);
            w.elapse(119);
            assert!(w.current);
        }
        w.elapse(120);
        assert!(!w.current);
        assert_eq!(w.trace, ["preflight", "arm", "apply"]);
        let mut w = Watchdog::default();
        let t = begin(&mut w);
        w.elapse(120);
        assert_eq!(t.confirm(&mut w), ResultState::Restored);
        assert!(!w.trace.contains(&"keep"));
    }

    #[test]
    fn binding_change_and_unreadable_restore_are_not_verified() {
        let mut w = Watchdog::default();
        let t = begin(&mut w);
        w.binding = 1;
        assert_eq!(t.confirm(&mut w), ResultState::RestoreUnverified);
        assert!(!w.trace.contains(&"keep"));
        let mut w = Watchdog::default();
        let t = begin(&mut w);
        w.unreadable = true;
        assert_eq!(t.confirm(&mut w), ResultState::RestoreUnverified);
        assert!(!w.trace.contains(&"keep"));
    }

    #[test]
    fn failed_early_restore_leaves_watchdog_armed() {
        let mut w = Watchdog { deny_early_restore: true, ..Default::default() };
        let t = begin(&mut w);
        assert_eq!(t.restore(&mut w), ResultState::RecoveryPending);
        assert!(w.armed);
        w.elapse(120);
        assert!(!w.current);
    }

    #[test]
    fn restore_ack_without_matching_state_is_not_success() {
        let mut w = Watchdog { wrong_restore: true, ..Default::default() };
        assert_eq!(begin(&mut w).restore(&mut w), ResultState::RestoreUnverified);
    }
}
