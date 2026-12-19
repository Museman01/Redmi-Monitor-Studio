//! Offline Windows shell view model. No OS calls or device dispatch.
//!
//! Design reference: silence1422/GProCopilot @ 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d
//! (MIT, copyright (c) 2026 silenceLee): NativePage/AppRootView/AppSidebar,
//! AppLaunchMode/AppLifecycleDelegate/MainWindowController and AppMenuBarPanel/StatusBarController.

use crate::Source;
pub mod tray_panel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Picture,
    Audio,
    Game,
    Light,
    Automation,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Control,
    Automation,
    Settings,
}

impl Page {
    pub const ALL: [Self; 7] = [
        Self::Overview, Self::Picture, Self::Audio, Self::Game, Self::Light,
        Self::Automation, Self::Settings,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview", Self::Picture => "picture", Self::Audio => "audio",
            Self::Game => "game", Self::Light => "light", Self::Automation => "automation",
            Self::Settings => "settings",
        }
    }

    pub fn section(self) -> Section {
        match self {
            Self::Automation => Section::Automation,
            Self::Settings => Section::Settings,
            _ => Section::Control,
        }
    }

    pub fn requires_connection(self) -> bool {
        matches!(self, Self::Picture | Self::Audio | Self::Game | Self::Light)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fact<T> {
    #[default]
    Unknown,
    Unavailable,
    Known(T),
}

impl<T> Fact<T> {
    fn on(self, enabled: bool) -> Self {
        if enabled { self } else { Self::Unavailable }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Unknown,
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveSource {
    Desktop,
    Input(Source),
}

/// Read-only snapshot supplied by the application adapter. No synthesized values.
/// Publish a complete new snapshot on disconnect/target change; do not reuse cached
/// readings from another session or monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppSnapshot {
    /// Monotonically increasing synthetic session identity. Use a new
    /// generation for every target/session change, including reconnect.
    pub source_generation: Option<u64>,
    /// Revision from the same ordered synthetic feed as FinishSource. Strictly
    /// increases for connected snapshots and completions within a generation.
    pub source_revision: u64,
    pub connection: Connection,
    pub attached: Fact<bool>,
    pub saved_monitor: Fact<bool>,
    pub monitor_control: Fact<bool>,
    pub backlight: Fact<u8>,
    pub builtin_available: Fact<bool>,
    pub builtin_brightness: Fact<u8>,
    pub follow_available: Fact<bool>,
    pub follow: Fact<bool>,
    pub volume: Fact<u8>,
    pub muted: Fact<bool>,
    pub source: Fact<ActiveSource>,
    pub source_switch_available: Fact<bool>,
    pub switching_source: Fact<bool>,
    pub checking_updates: Fact<bool>,
    pub preset_busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Enabled,
    Disabled,
    Unknown,
}

impl From<Fact<bool>> for Availability {
    fn from(value: Fact<bool>) -> Self {
        match value {
            Fact::Known(true) => Self::Enabled,
            Fact::Unknown => Self::Unknown,
            _ => Self::Disabled,
        }
    }
}

fn and(left: Availability, right: Availability) -> Availability {
    use Availability::*;
    match (left, right) {
        (Disabled, _) | (_, Disabled) => Disabled,
        (Unknown, _) | (_, Unknown) => Unknown,
        _ => Enabled,
    }
}

fn idle(busy: Fact<bool>) -> Availability {
    match busy {
        Fact::Known(value) => Fact::Known(!value).into(),
        other => other.into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control<T> {
    pub value: Fact<T>,
    pub availability: Availability,
}

fn percent(value: Fact<u8>, min: u8) -> Fact<u8> {
    match value {
        Fact::Known(v) if !(min..=100).contains(&v) => Fact::Unknown,
        other => other,
    }
}

fn value_when_supported<T>(value: Fact<T>, supported: Fact<bool>) -> Fact<T> {
    match supported {
        Fact::Known(true) => value,
        Fact::Unknown => Fact::Unknown,
        _ => Fact::Unavailable,
    }
}

fn control<T>(value: Fact<T>, availability: Availability) -> Control<T> {
    let availability = if matches!(value, Fact::Unavailable) {
        Availability::Disabled
    } else {
        availability
    };
    Control { value, availability }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuickControls {
    pub backlight: Control<u8>,
    pub builtin_brightness: Option<Control<u8>>,
    /// true = Follow, false = Independent.
    pub follow: Control<bool>,
    pub volume: Control<u8>,
    pub muted: Control<bool>,
    pub source: Control<ActiveSource>,
    pub switching_source: Fact<bool>,
}

pub const TRAY_SOURCES: [Source; 4] = [Source::Hdmi1, Source::Hdmi2, Source::Dp, Source::UsbC];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseBehavior {
    #[default]
    Background,
    Quit,
}

impl CloseBehavior {
    /// Same saved values/default as the existing preferences reader.
    pub fn from_saved(value: Option<&str>) -> Self {
        match value {
            Some("quitApp") => Self::Quit,
            _ => Self::Background,
        }
    }
    pub fn saved_value(self) -> &'static str {
        match self {
            Self::Background => "closeWindow",
            Self::Quit => "quitApp",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellPreferences {
    pub close_behavior: CloseBehavior,
    /// Saved desire is not evidence that OS startup registration is active.
    pub autostart_desired: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartupObservation {
    #[default]
    Unknown,
    Enabled,
    NotRegistered,
    NeedsApproval,
    NotFound,
    Unavailable,
    Failed,
}

pub const LOGIN_ARGUMENT: &str = "--gpro-launched-as-login-item";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Manual,
    Login,
}
impl LaunchMode {
    pub fn resolve<'a>(args: impl IntoIterator<Item = &'a str>, verified_login_event: bool) -> Self {
        if args.into_iter().any(|arg| arg == LOGIN_ARGUMENT) || verified_login_event {
            Self::Login
        } else {
            Self::Manual
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Visible,
    Hidden,
    Quitting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MainView {
    pub window: Window,
    pub selection: Option<Page>,
    pub sidebar: [(Page, bool); 7],
    pub connection: Connection,
    pub attached: Fact<bool>,
    pub preset_busy_overlay: bool,
    /// The same projection offered by the tray, not a second copy of device state.
    pub quick: Option<QuickControls>,
    pub preferences: ShellPreferences,
    pub startup_observed: StartupObservation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionAction {
    Checking,
    Connecting,
    Reconnect,
    OpenSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayBody {
    Connected(QuickControls),
    ConnectionPrompt(ConnectionAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrayView {
    pub open: bool,
    pub body: TrayBody,
    /// None = not shown in the connected-overflow menu; the disconnected primary
    /// action instead comes from ConnectionPrompt.
    pub reconnect_in_menu: Option<Availability>,
    pub check_updates: Availability,
}

/// Side-effect descriptions only. An adapter may consume them later; this
/// reducer does not register startup, open windows, send monitor writes, etc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    FocusMain,
    HideMain,
    Quit,
    PageAppeared(Page),
    RefreshTrayOverviewAndVolume,
    SavePreferences(ShellPreferences),
    SetStartup { enabled: bool, user_initiated: bool },
    RequestReconnect,
    RequestUpdateCheck,
    RequestControl(QuickAction),
    RequestSource { request: SourceRequest, source: Source },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickAction {
    Backlight(u8),
    BuiltinBrightness(u8),
    Follow(bool),
    Volume(u8),
    Mute(bool),
    Source(Source),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceRequest {
    pub generation: u64,
    pub serial: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Observe(AppSnapshot),
    /// Result from the matching synthetic request, including cancellation or
    /// failure (supply an authoritative observation or Unknown, never the target).
    FinishSource { request: SourceRequest, revision: u64, observed: Fact<ActiveSource> },
    Navigate(Option<Page>),
    OpenMain,
    OpenSettings,
    CloseMain,
    Quit,
    OpenTray,
    DismissTray,
    SetCloseBehavior(CloseBehavior),
    SetStartupPreference(bool),
    ObserveStartup(StartupObservation),
    ReconcileStartup,
    Reconnect,
    CheckUpdates,
    ToggleMute,
    Control(QuickAction),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ShellState {
    snapshot: AppSnapshot,
    selection: Option<Page>,
    window: Window,
    tray_open: bool,
    tray_epoch: Option<std::sync::Arc<()>>,
    tray_full_observation: Option<std::sync::Arc<()>>,
    preferences: ShellPreferences,
    observed_startup: StartupObservation,
    reconciled: bool,
    // The confirmed input at switch start. A pending target is never highlighted.
    confirmed_source: Fact<ActiveSource>,
    latest_source_generation: Option<u64>,
    pending_source: Option<(SourceRequest, u64)>,
    source_revision: Option<u64>,
    source_serial: u64,
}

impl ShellState {
    pub fn new(mode: LaunchMode, preferences: ShellPreferences) -> Self {
        Self {
            snapshot: AppSnapshot::default(),
            selection: Some(Page::Overview),
            window: match mode { LaunchMode::Manual => Window::Visible, LaunchMode::Login => Window::Hidden },
            tray_open: false,
            tray_epoch: None,
            tray_full_observation: None,
            preferences,
            observed_startup: StartupObservation::Unknown,
            reconciled: false,
            confirmed_source: Fact::Unknown,
            latest_source_generation: None,
            pending_source: None,
            source_revision: None,
            source_serial: 0,
        }
    }

    fn connected(&self) -> bool {
        self.snapshot.connection == Connection::Connected
    }

    fn quick(&self) -> Option<QuickControls> {
        let s = self.snapshot;
        if !self.connected() {
            return None;
        }
        let monitor = s.monitor_control.into();
        let muted = control(s.muted, if matches!(s.muted, Fact::Unknown) {
            and(monitor, Availability::Unknown)
        } else { monitor });
        Some(QuickControls {
            backlight: control(percent(s.backlight, 1), monitor),
            builtin_brightness: (s.builtin_available == Fact::Known(true)).then(|| {
                control(percent(s.builtin_brightness, 0), Availability::Enabled)
            }),
            follow: control(value_when_supported(s.follow, s.follow_available), and(monitor, s.follow_available.into())),
            volume: control(percent(s.volume, 0), monitor),
            muted,
            source: control(self.confirmed_source, if s.source_generation.is_none() {
                Availability::Unknown
            } else if self.pending_source.is_some() {
                Availability::Disabled
            } else {
                and(s.source_switch_available.into(), idle(s.switching_source))
            }),
            switching_source: if s.source_generation.is_none() {
                Fact::Unknown
            } else if self.pending_source.is_some() {
                Fact::Known(true)
            } else {
                s.switching_source
            },
        })
    }

    pub fn main_view(&self) -> MainView {
        MainView {
            window: self.window,
            selection: self.selection,
            sidebar: Page::ALL.map(|page| (page, self.connected() || !page.requires_connection())),
            connection: self.snapshot.connection,
            attached: self.snapshot.attached.on(self.connected()),
            preset_busy_overlay: self.snapshot.preset_busy,
            quick: self.quick(),
            preferences: self.preferences,
            startup_observed: self.observed_startup,
        }
    }

    pub fn tray_view(&self) -> TrayView {
        let s = self.snapshot;
        let body = if let Some(quick) = self.quick() {
            TrayBody::Connected(quick)
        } else {
            TrayBody::ConnectionPrompt(match (s.connection, s.saved_monitor) {
                (Connection::Connecting, _) => ConnectionAction::Connecting,
                (Connection::Unknown, _) | (_, Fact::Unknown) => ConnectionAction::Checking,
                (_, Fact::Known(true)) => ConnectionAction::Reconnect,
                _ => ConnectionAction::OpenSettings,
            })
        };
        TrayView {
            open: self.tray_open,
            body,
            reconnect_in_menu: self.connected().then(|| s.saved_monitor.into()),
            check_updates: idle(s.checking_updates),
        }
    }

    /// Return intents in order. No intent implies no new work; it never
    /// indicates that a native action succeeded.
    pub fn reduce(&mut self, event: Event) -> Vec<Intent> {
        use Event::*;
        let mut intents = Vec::new();
        if self.window == Window::Quitting {
            return intents;
        }
        match event {
            Observe(mut snapshot) => {
                let was_connected = self.connected();
                if let Some(generation) = snapshot.source_generation {
                    if self.latest_source_generation.is_some_and(|latest| generation < latest) {
                        return intents;
                    }
                    if self.latest_source_generation == Some(generation)
                        && self.snapshot.source_generation.is_none()
                    {
                        // A previous scope cannot be resurrected by a delayed
                        // result after disconnect or loss of identity.
                        snapshot.source_generation = None;
                    } else {
                        self.latest_source_generation = Some(generation);
                    }
                }
                if snapshot.source_generation != self.snapshot.source_generation {
                    self.source_revision = None;
                    self.confirmed_source = Fact::Unknown;
                    self.pending_source = None;
                }
                if snapshot.source_generation.is_some() {
                    if self.source_revision.is_some_and(|floor| snapshot.source_revision <= floor) {
                        return intents;
                    }
                    if snapshot.connection == Connection::Connected {
                        self.source_revision = Some(snapshot.source_revision);
                    }
                }
                if snapshot.connection != Connection::Connected {
                    self.confirmed_source = Fact::Unknown;
                    self.pending_source = None;
                    // Connecting already belongs to the incoming session. Keep
                    // its identity, but never treat setup data as a confirmed read.
                    if snapshot.connection != Connection::Connecting {
                        snapshot.source_generation = None;
                        self.source_revision = None;
                    }
                }
                self.snapshot = snapshot;
                self.tray_full_observation = (self.connected() && snapshot.source_generation.is_some()
                    && self.pending_source.is_none())
                    .then(|| std::sync::Arc::new(()));
                if !self.connected() {
                    self.select(self.selection, &mut intents);
                } else {
                    if snapshot.source_generation.is_some()
                        && self.pending_source.is_none()
                        && snapshot.switching_source == Fact::Known(false)
                    {
                        self.confirmed_source = snapshot.source;
                    }
                    if !was_connected && self.tray_open {
                        intents.push(Intent::RefreshTrayOverviewAndVolume);
                    }
                }
            }
            FinishSource { request, revision, observed } => {
                if self.pending_source.is_some_and(|(pending, start_floor)| {
                    pending == request && revision > start_floor
                }) && self.snapshot.source_generation == Some(request.generation)
                {
                    self.pending_source = None;
                    self.tray_full_observation = None;
                    if self.source_revision.is_none_or(|floor| revision > floor) {
                        self.source_revision = Some(revision);
                        self.confirmed_source = observed;
                        self.snapshot.source = observed;
                        self.snapshot.switching_source = Fact::Known(false);
                    } else {
                        // The request is terminal even though its data arrived
                        // late. Never install stale values or clear a newer busy
                        // observation. An idle newer snapshot is now authoritative.
                        self.confirmed_source = if self.snapshot.switching_source == Fact::Known(false) {
                            self.snapshot.source
                        } else {
                            Fact::Unknown
                        };
                    }
                }
            }
            Navigate(page) => self.select(page, &mut intents),
            OpenMain | OpenSettings => {
                let was_hidden = self.window == Window::Hidden;
                self.tray_open = false;
                self.tray_epoch = None;
                if event == OpenSettings {
                    self.select(Some(Page::Settings), &mut intents);
                }
                self.window = Window::Visible;
                intents.insert(0, Intent::FocusMain);
                if was_hidden {
                    intents.push(Intent::PageAppeared(self.selection.unwrap_or(Page::Overview)));
                }
            }
            CloseMain if self.window == Window::Hidden => {}
            CloseMain if self.preferences.close_behavior == CloseBehavior::Background => {
                self.window = Window::Hidden;
                intents.push(Intent::HideMain);
            }
            CloseMain | Quit => {
                self.window = Window::Quitting;
                self.tray_open = false;
                self.tray_epoch = None;
                intents.push(Intent::Quit);
            }
            OpenTray if !self.tray_open => {
                self.tray_open = true;
                self.tray_epoch = Some(std::sync::Arc::new(()));
                if self.connected() {
                    intents.push(Intent::RefreshTrayOverviewAndVolume);
                }
            }
            OpenTray => {}
            DismissTray => { self.tray_open = false; self.tray_epoch = None; },
            SetCloseBehavior(behavior) if self.preferences.close_behavior != behavior => {
                self.preferences.close_behavior = behavior;
                intents.push(Intent::SavePreferences(self.preferences));
            }
            SetCloseBehavior(_) => {}
            SetStartupPreference(enabled) => {
                self.reconciled = true; // explicit choice supersedes silent launch reconciliation
                self.preferences.autostart_desired = Some(enabled);
                intents.push(Intent::SavePreferences(self.preferences));
                intents.push(Intent::SetStartup { enabled, user_initiated: true });
            }
            ObserveStartup(observed) => self.observed_startup = observed,
            ReconcileStartup if !self.reconciled && self.observed_startup != StartupObservation::Unknown => {
                self.reconciled = true;
                match (self.preferences.autostart_desired, self.observed_startup) {
                    (None, StartupObservation::Enabled) => {
                        self.preferences.autostart_desired = Some(true);
                        intents.push(Intent::SavePreferences(self.preferences));
                    }
                    (Some(true), StartupObservation::NotRegistered | StartupObservation::NotFound) => {
                        intents.push(Intent::SetStartup { enabled: true, user_initiated: false });
                    }
                    _ => {}
                }
            }
            ReconcileStartup => {}
            Reconnect if self.snapshot.saved_monitor == Fact::Known(true)
                && matches!(self.snapshot.connection, Connection::Connected | Connection::Disconnected) => {
                intents.push(Intent::RequestReconnect);
            }
            Reconnect => {}
            CheckUpdates if idle(self.snapshot.checking_updates) == Availability::Enabled => {
                intents.push(Intent::RequestUpdateCheck);
            }
            CheckUpdates => {}
            ToggleMute => {
                if let Some(controls) = self.quick() {
                    if let self::Control { value: Fact::Known(muted), availability: Availability::Enabled } = controls.muted {
                        intents.push(Intent::RequestControl(QuickAction::Mute(!muted)));
                    }
                }
            }
            Control(action) => {
                if self.quick().is_some_and(|quick| match action {
                    QuickAction::Backlight(v) => (1..=100).contains(&v) && quick.backlight.availability == Availability::Enabled,
                    QuickAction::BuiltinBrightness(v) => v <= 100 && quick.builtin_brightness.is_some_and(|c| c.availability == Availability::Enabled),
                    QuickAction::Follow(_) => quick.follow.availability == Availability::Enabled,
                    QuickAction::Volume(v) => v <= 100 && quick.volume.availability == Availability::Enabled,
                    QuickAction::Mute(_) => quick.muted.availability == Availability::Enabled,
                    QuickAction::Source(source) => quick.source.availability == Availability::Enabled
                        && quick.source.value != Fact::Known(ActiveSource::Input(source)),
                }) {
                    if let QuickAction::Source(source) = action {
                        if let (Some(generation), Some(serial), Some(start_floor)) = (
                            self.snapshot.source_generation,
                            self.source_serial.checked_add(1),
                            self.source_revision,
                        )
                        {
                            self.source_serial = serial;
                            let request = SourceRequest { generation, serial };
                            self.pending_source = Some((request, start_floor));
                            self.tray_full_observation = None;
                            intents.push(Intent::RequestSource { request, source });
                        }
                    } else {
                        intents.push(Intent::RequestControl(action));
                    }
                }
            }
        }
        intents
    }

    fn select(&mut self, requested: Option<Page>, intents: &mut Vec<Intent>) {
        let selection = requested.map(|page| {
            if page.requires_connection() && !self.connected() { Page::Overview } else { page }
        });
        if self.selection != selection {
            self.selection = selection;
            if let Some(page) = selection.filter(|_| self.window == Window::Visible) {
                intents.push(Intent::PageAppeared(page));
            }
        }
    }
}

/// Window frame and work areas are in caller-normalized logical units.
/// No monitor enumeration or DPI conversion is performed here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    fn valid(self) -> bool {
        [self.x, self.y, self.width, self.height, self.x + self.width, self.y + self.height]
            .into_iter().all(f64::is_finite) && self.width > 0.0 && self.height > 0.0
            && (self.width * self.height).is_finite()
    }

    fn intersection(self, rhs: Self) -> f64 {
        ((self.x + self.width).min(rhs.x + rhs.width) - self.x.max(rhs.x)).max(0.0)
            * ((self.y + self.height).min(rhs.y + rhs.height) - self.y.max(rhs.y)).max(0.0)
    }

    fn fitted(self, area: Self) -> Self {
        let width = self.width.min(area.width);
        let height = self.height.min(area.height);
        Self {
            x: self.x.max(area.x).min(area.x + (area.width - width)),
            y: self.y.max(area.y).min(area.y + (area.height - height)),
            width, height,
        }
    }

    fn centered(self, area: Self) -> Self {
        let width = self.width.min(area.width);
        let height = self.height.min(area.height);
        Self {
            x: area.x + (area.width - width) * 0.5,
            y: area.y + (area.height - height) * 0.5,
            width, height,
        }
    }
}

/// Mirror the saved-position/fit/recenter branches. The launch area is
/// caller-selected (e.g. primary), with first valid work area as a fallback.
/// No valid work area returns None, leaving placement to the window host.
pub fn restore_frame(
    saved: Option<Frame>,
    areas: &[Frame],
    launch: Option<Frame>,
    frame_chrome_height: f64,
) -> Option<Frame> {
    let valid_areas = areas.iter().copied().filter(|area| area.valid());
    let launch = launch.filter(|area| area.valid()).or_else(|| valid_areas.clone().next())?;
    if let Some(saved) = saved.filter(|frame| frame.valid()) {
        let mut best = None::<(f64, Frame)>;
        for area in valid_areas {
            let score = saved.intersection(area);
            if best.is_none_or(|(prior, _)| score > prior) {
                best = Some((score, area));
            }
        }
        let (intersection, area) = best.unwrap_or_else(|| (saved.intersection(launch), launch));
        return Some(if intersection >= 120.0 * 80.0 { saved.fitted(area) } else { saved.centered(launch) });
    }

    if !frame_chrome_height.is_finite() || frame_chrome_height < 0.0 {
        return None;
    }
    let width = 1200.0_f64.min((0.85 * launch.width).floor()).max(900.0_f64.min(launch.width.floor()));
    // Match the Python oracle's bounded tiny-screen fallback. Apple's 52 point
    // toolbar estimate is distinct from the adapter-supplied actual frame chrome.
    let content_height = 780.0_f64.min((0.85 * launch.height).floor())
        .max(568.0_f64.min((launch.height - 52.0).floor()).max(0.0));
    Some(Frame { x: 0.0, y: 0.0, width: width.max(1.0), height: (content_height + frame_chrome_height).max(1.0) }.centered(launch))
}
