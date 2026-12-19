//! Bridge for a Desktop tray popup over the same authoritative Rust shell.
//! No window APIs, work-area queries, device calls, or implicit startup.

use super::{ActiveSource, AppSnapshot, Availability, Connection, ConnectionAction, Event, Fact, Intent,
    QuickAction, QuickControls, ShellState, TRAY_SOURCES, TrayBody, TrayView};
use crate::Source;
use std::{sync::Arc, time::{Duration, Instant}};

const MAX_OBSERVATION_AGE: Duration = Duration::from_secs(2);

/// Proof that the exact shell accepted one complete app-owned observation.
/// There is no API to refresh an earlier observation's acquisition timestamp.
#[derive(Clone, Debug)]
pub struct SessionObservation {
    generation: u64,
    revision: u64,
    captured_at: Instant,
    identity: Arc<()>,
}

impl SessionObservation {
    /// Feed the same authoritative selected-session snapshot used by the main
    /// shell, not a second tray query, partial source completion or IPC fields.
    /// Any emitted shell intents are preserved even when no tray proof exists.
    pub fn publish(shell: &mut ShellState, snapshot: AppSnapshot, captured_at: Instant, now: Instant)
        -> (Option<Self>, Vec<Intent>)
    {
        let before = shell.tray_full_observation.clone();
        let intents = shell.reduce(Event::Observe(snapshot));
        let proof = shell.tray_full_observation.as_ref().and_then(|identity| {
            if before.as_ref().is_some_and(|prior| Arc::ptr_eq(prior, identity)) { return None; }
            let proof = Self { generation: snapshot.source_generation?, revision: snapshot.source_revision,
                captured_at, identity: identity.clone() };
            proof.valid(shell, now).then_some(proof)
        });
        (proof, intents)
    }

    fn valid(&self, shell: &ShellState, now: Instant) -> bool {
        shell.connected()
            && shell.snapshot.source_generation == Some(self.generation)
            && shell.source_revision == Some(self.revision)
            && shell.tray_full_observation.as_ref().is_some_and(|id| Arc::ptr_eq(id, &self.identity))
            && now.checked_duration_since(self.captured_at)
                .is_some_and(|age| age <= MAX_OBSERVATION_AGE)
    }
}

#[derive(Clone, Debug)]
pub struct PanelInstance(Arc<()>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dismissal { Escape, FocusLeftPopup, NativeClose }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceIntent { FocusPopup, DismissPopup(Dismissal), FocusMain }

pub struct FocusPlan {
    pub surface: SurfaceIntent,
    pub shell_intents: Vec<Intent>,
}

pub struct OpenPlan {
    pub instance: PanelInstance,
    pub surface: SurfaceIntent,
    pub refresh: Option<Intent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceItem {
    pub source: Source,
    pub current: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelBody {
    Connection(ConnectionAction),
    /// A connection exists but it is not backed by a current shared observation.
    RefreshRequired,
    Ready { controls: QuickControls, inputs: [SourceItem; 4] },
}

pub struct Projection {
    instance: PanelInstance,
    observation: Option<SessionObservation>,
    pub body: PanelBody,
    /// Status text only; no connection-menu handlers are wired in this adapter.
    pub connection_action_enabled: bool,
    pub reconnect: Option<Availability>,
    pub check_updates: Availability,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    SelectSource(Source), Backlight(u8), BuiltinBrightness(u8),
    Follow(bool), Volume(u8), ToggleMute,
}

/// Advisory only. A future dispatch owner must revalidate this exact
/// observation, panel/session lifetime and the action using the shared shell.
/// In particular this planning phase never marks the source as pending.
#[derive(Clone, Debug)]
pub struct ControlPlan {
    action: QuickAction,
    observation: SessionObservation,
    instance: PanelInstance,
    click: Click,
}
impl ControlPlan {
    /// Advisory action for preview; not an authorization to dispatch.
    pub fn action(&self) -> QuickAction { self.action }
}

#[derive(Default)]
pub struct TrayPanel { instance: Option<PanelInstance> }

impl TrayPanel {
    /// Call only from the app-owned tray-open gesture, not a startup handler.
    /// Calling again while visible requests focus, without repeating refresh.
    pub fn open_from_tray(&mut self, shell: &mut ShellState) -> Option<OpenPlan> {
        if shell.window == super::Window::Quitting { return None; }
        let refresh = shell.reduce(Event::OpenTray).into_iter()
            .find(|intent| *intent == Intent::RefreshTrayOverviewAndVolume);
        let instance = PanelInstance(shell.tray_epoch.as_ref()?.clone());
        self.instance = Some(instance.clone());
        Some(OpenPlan { instance, surface: SurfaceIntent::FocusPopup, refresh })
    }

    fn current(&self, shell: &ShellState, instance: &PanelInstance) -> bool {
        shell.tray_view().open
            && self.instance.as_ref().is_some_and(|active| Arc::ptr_eq(&active.0, &instance.0))
            && shell.tray_epoch.as_ref().is_some_and(|active| Arc::ptr_eq(active, &instance.0))
    }

    pub fn dismiss(&mut self, shell: &mut ShellState, instance: &PanelInstance, reason: Dismissal)
        -> Option<SurfaceIntent>
    {
        if !self.current(shell, instance) { return None; }
        self.instance = None;
        shell.reduce(Event::DismissTray);
        Some(SurfaceIntent::DismissPopup(reason))
    }

    pub fn focus_main(&mut self, shell: &mut ShellState, instance: &PanelInstance)
        -> Option<FocusPlan>
    {
        if !self.current(shell, instance) { return None; }
        self.instance = None;
        let shell_intents = shell.reduce(Event::OpenMain);
        Some(FocusPlan { surface: SurfaceIntent::FocusMain, shell_intents })
    }

    pub fn project(&self, shell: &ShellState, instance: &PanelInstance,
        observation: Option<SessionObservation>, now: Instant) -> Option<Projection>
    {
        if !self.current(shell, instance) { return None; }
        let TrayView { body, reconnect_in_menu, .. } = shell.tray_view();
        let fresh = observation.filter(|sample| sample.valid(shell, now));
        let body = match (fresh.as_ref(), body) {
            (Some(_), TrayBody::Connected(controls)) => PanelBody::Ready {
                controls,
                inputs: TRAY_SOURCES.map(|source| {
                    // The shared control can retain the last confirmation for
                    // continuity. It is not a current-input observation.
                    let current = controls.switching_source == Fact::Known(false)
                        && shell.snapshot.source == Fact::Known(ActiveSource::Input(source))
                        && controls.source.value == Fact::Known(ActiveSource::Input(source));
                    SourceItem { source, current, enabled: !current && controls.source.availability == Availability::Enabled }
                }),
            },
            (_, TrayBody::ConnectionPrompt(action)) => PanelBody::Connection(action),
            _ => PanelBody::RefreshRequired,
        };
        Some(Projection { instance: instance.clone(), observation: fresh, body,
            connection_action_enabled: false,
            reconnect: reconnect_in_menu.map(|_| Availability::Disabled),
            check_updates: Availability::Disabled })
    }

    pub fn plan(&self, shell: &ShellState, projection: &Projection, click: Click, now: Instant)
        -> Option<ControlPlan>
    {
        if !self.current(shell, &projection.instance) { return None; }
        let observation = projection.observation.clone().filter(|sample| sample.valid(shell, now))?;
        // Obtain the current shared projection again; do not authorize from a
        // cached UI value after a source request entered its pending state.
        let PanelBody::Ready { controls, inputs } =
            self.project(shell, &projection.instance, Some(observation.clone()), now)?.body else { return None; };
        let enabled = Availability::Enabled;
        let action = match click {
            Click::SelectSource(source) if inputs.iter().any(|entry| entry.source == source && entry.enabled)
                => QuickAction::Source(source),
            Click::Backlight(value) if (1..=100).contains(&value) && controls.backlight.availability == enabled
                => QuickAction::Backlight(value),
            Click::BuiltinBrightness(value) if value <= 100 && controls.builtin_brightness.is_some_and(|control| control.availability == enabled)
                => QuickAction::BuiltinBrightness(value),
            Click::Follow(value) if controls.follow.availability == enabled
                => QuickAction::Follow(value),
            Click::Volume(value) if value <= 100 && controls.volume.availability == enabled
                => QuickAction::Volume(value),
            Click::ToggleMute if controls.muted.availability == enabled => {
                let Fact::Known(current) = controls.muted.value else { return None; };
                QuickAction::Mute(!current)
            }
            _ => return None,
        };
        Some(ControlPlan { action, observation, instance: projection.instance.clone(), click })
    }

    /// Re-evaluate the exact stamped click at handoff. A different derived
    /// action (e.g. mute toggled elsewhere) is rejected, not substituted.
    pub fn revalidate(&self, shell: &ShellState, plan: &ControlPlan, now: Instant)
        -> Option<QuickAction>
    {
        let fresh = self.project(shell, &plan.instance, Some(plan.observation.clone()), now)?;
        let checked = self.plan(shell, &fresh, plan.click, now)?;
        (checked.action == plan.action).then_some(checked.action)
    }

    pub fn connection(&self, shell: &ShellState) -> Connection { shell.snapshot.connection }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_state::{AppSnapshot, LaunchMode, ShellPreferences};

    fn setup() -> (ShellState, TrayPanel, SessionObservation) {
        let captured_at = Instant::now();
        let mut shell = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
        let observation = feed(&mut shell, 1, 1, captured_at);
        (shell, TrayPanel::default(), observation)
    }

    fn feed(shell: &mut ShellState, generation: u64, revision: u64, now: Instant) -> SessionObservation {
        SessionObservation::publish(shell, AppSnapshot {
            source_generation: Some(generation), source_revision: revision,
            connection: Connection::Connected, attached: Fact::Known(true),
            saved_monitor: Fact::Known(true), monitor_control: Fact::Known(true),
            backlight: Fact::Known(70), builtin_available: Fact::Known(true),
            builtin_brightness: Fact::Known(40), follow_available: Fact::Known(true),
            follow: Fact::Known(false), volume: Fact::Known(20), muted: Fact::Known(true),
            source: Fact::Known(ActiveSource::Input(Source::Hdmi1)),
            source_switch_available: Fact::Known(true), switching_source: Fact::Known(false),
            ..AppSnapshot::default()
        }, now, now).0.unwrap()
    }

    #[test]
    fn open_focus_dismiss_and_shared_typed_controls() {
        let (mut shell, mut panel, observation) = setup();
        let now = observation.captured_at;
        let open = panel.open_from_tray(&mut shell).unwrap();
        assert_eq!(open.surface, SurfaceIntent::FocusPopup);
        assert_eq!(open.refresh, Some(Intent::RefreshTrayOverviewAndVolume));
        assert_eq!(panel.open_from_tray(&mut shell).unwrap().refresh, None);
        let view = panel.project(&shell, &open.instance, Some(observation.clone()), now).unwrap();
        let PanelBody::Ready { controls, inputs } = view.body else { panic!("expected ready panel"); };
        assert_eq!(Some(controls), shell.main_view().quick);
        assert_eq!(inputs.map(|input| input.source), TRAY_SOURCES);
        assert!(inputs[0].current);
        assert!(!inputs[0].enabled);
        let plan = |click| panel.plan(&shell, &view, click, now).map(|p| p.action());
        assert_eq!(plan(Click::SelectSource(Source::Hdmi1)), None);
        assert_eq!(plan(Click::SelectSource(Source::Dp)), Some(QuickAction::Source(Source::Dp)));
        assert_eq!(plan(Click::Backlight(99)), Some(QuickAction::Backlight(99)));
        assert_eq!(plan(Click::Backlight(0)), None);
        assert_eq!(plan(Click::BuiltinBrightness(50)), Some(QuickAction::BuiltinBrightness(50)));
        assert_eq!(plan(Click::Follow(true)), Some(QuickAction::Follow(true)));
        assert_eq!(plan(Click::Volume(30)), Some(QuickAction::Volume(30)));
        assert_eq!(plan(Click::ToggleMute), Some(QuickAction::Mute(false)));
        assert_eq!(shell.tray_view().body, TrayBody::Connected(controls));
        let queued = panel.plan(&shell, &view, Click::ToggleMute, now).unwrap();
        assert_eq!(panel.revalidate(&shell, &queued, now), Some(QuickAction::Mute(false)));
        assert_eq!(panel.dismiss(&mut shell, &open.instance, Dismissal::Escape),
            Some(SurfaceIntent::DismissPopup(Dismissal::Escape)));
        let reopened = panel.open_from_tray(&mut shell).unwrap();
        assert!(panel.revalidate(&shell, &queued, now).is_none());
        assert!(panel.dismiss(&mut shell, &open.instance, Dismissal::FocusLeftPopup).is_none());
        shell.reduce(Event::CloseMain);
        let focus = panel.focus_main(&mut shell, &reopened.instance).unwrap();
        assert_eq!(focus.surface, SurfaceIntent::FocusMain);
        assert!(focus.shell_intents.contains(&Intent::PageAppeared(super::super::Page::Overview)));
        assert!(!shell.tray_view().open);
    }

    #[test]
    fn exact_observation_cannot_cross_shell_lifetimes_with_same_numbers() {
        let (_, _, proof) = setup();
        let (mut shell, mut panel, local) = setup();
        let now = local.captured_at.max(proof.captured_at);
        let popup = panel.open_from_tray(&mut shell).unwrap();
        assert_eq!(panel.project(&shell, &popup.instance, Some(proof), now).unwrap().body,
            PanelBody::RefreshRequired);
        assert!(matches!(panel.project(&shell, &popup.instance, Some(local), now).unwrap().body,
            PanelBody::Ready { .. }));
    }

    #[test]
    fn new_full_snapshot_with_unknown_source_preserves_known_other_controls() {
        let (mut shell, mut panel, first) = setup();
        let now = first.captured_at + Duration::from_millis(5);
        let popup = panel.open_from_tray(&mut shell).unwrap();
        let observation = SessionObservation::publish(&mut shell, AppSnapshot {
            source_generation: Some(first.generation), source_revision: first.revision + 1,
            connection: Connection::Connected, monitor_control: Fact::Known(true),
            volume: Fact::Known(21), backlight: Fact::Known(72),
            follow_available: Fact::Known(true), follow: Fact::Known(false),
            source: Fact::Unknown, source_switch_available: Fact::Unavailable,
            switching_source: Fact::Unknown, ..AppSnapshot::default()
        }, now, now).0.unwrap();
        let view = panel.project(&shell, &popup.instance, Some(observation), now).unwrap();
        let PanelBody::Ready { controls, inputs } = view.body else { panic!("expected ready panel"); };
        assert_eq!(Some(controls), shell.main_view().quick);
        assert_eq!(controls.volume.value, Fact::Known(21));
        assert!(inputs.iter().all(|input| !input.enabled));
        assert!(inputs.iter().all(|input| !input.current));
        assert_eq!(controls.source.value, Fact::Known(ActiveSource::Input(Source::Hdmi1)),
            "shared policy retains last confirmation without marking it current in the dropdown");
        assert_eq!(panel.plan(&shell, &view, Click::Volume(22), now).map(|p| p.action()), Some(QuickAction::Volume(22)));
        assert_eq!(panel.plan(&shell, &view, Click::Backlight(75), now).map(|p| p.action()), Some(QuickAction::Backlight(75)));
        assert_eq!(panel.plan(&shell, &view, Click::Follow(true), now).map(|p| p.action()), Some(QuickAction::Follow(true)));
        assert!(panel.plan(&shell, &view, Click::SelectSource(Source::Dp), now).is_none());
    }

    #[test]
    fn direct_close_reopen_before_poll_never_resurrects_enqueued_plan() {
        let (mut shell, mut panel, observation) = setup();
        let now = observation.captured_at;
        let old = panel.open_from_tray(&mut shell).unwrap();
        let view = panel.project(&shell, &old.instance, Some(observation.clone()), now).unwrap();
        let queued = panel.plan(&shell, &view, Click::Volume(10), now).unwrap();
        shell.reduce(Event::DismissTray);
        shell.reduce(Event::OpenTray);
        assert!(panel.revalidate(&shell, &queued, now).is_none());
        assert!(panel.dismiss(&mut shell, &old.instance, Dismissal::FocusLeftPopup).is_none());
        let next = panel.open_from_tray(&mut shell).unwrap();
        assert!(panel.project(&shell, &next.instance, Some(observation.clone()), now).is_some());
        assert!(panel.revalidate(&shell, &queued, now).is_none());
    }

    #[test]
    fn stale_view_pending_switch_disconnect_and_replacement_fail_closed() {
        let (mut shell, mut panel, observation) = setup();
        let now = observation.captured_at;
        let open = panel.open_from_tray(&mut shell).unwrap();
        let view = panel.project(&shell, &open.instance, Some(observation.clone()), now).unwrap();
        // Windows Instant arithmetic rounds sub-tick offsets. Assert the
        // inputs really lie on opposite sides of the guard on every platform.
        let offset = Duration::from_millis(1);
        let expired = now + MAX_OBSERVATION_AGE + offset;
        let before_capture = now - offset;
        assert!(expired.duration_since(now) > MAX_OBSERVATION_AGE);
        assert!(before_capture < now);
        assert!(panel.plan(&shell, &view, Click::Volume(30), expired).is_none());
        assert!(panel.plan(&shell, &view, Click::Volume(30), before_capture).is_none());
        let intents = shell.reduce(Event::Control(QuickAction::Source(Source::Dp)));
        let Intent::RequestSource { request, .. } = intents[0] else { panic!("expected source request"); };
        shell.reduce(Event::FinishSource { request, revision: 2, observed: Fact::Known(ActiveSource::Input(Source::Dp)) });
        assert_eq!(panel.project(&shell, &open.instance, Some(observation.clone()), now).unwrap().body, PanelBody::RefreshRequired);
        assert!(panel.plan(&shell, &view, Click::SelectSource(Source::UsbC), now).is_none());
        feed(&mut shell, 2, 1, now);
        assert!(panel.plan(&shell, &view, Click::Volume(30), now).is_none());
        assert_eq!(panel.project(&shell, &open.instance, Some(observation.clone()), now).unwrap().body,
            PanelBody::RefreshRequired);
        shell.reduce(Event::Observe(AppSnapshot { connection: Connection::Disconnected, saved_monitor: Fact::Known(true), ..AppSnapshot::default() }));
        assert_eq!(panel.project(&shell, &open.instance, None, now).unwrap().body,
            PanelBody::Connection(ConnectionAction::Reconnect));
    }
}
