//! Adapter for one built-in fictional scene. No readers or effect adapters.
use redmi_wire_core::{
    agent_audio::BasicAudio,
    offline_overview::{
        Capabilities, ConnectionFacts, ConnectionStatus, OfflineOverview, OverviewFixture,
        Picture, Read, Reading, Scope, Snapshot, SourceSample, Stamp,
    },
    shell_state::{ActiveSource, AppSnapshot, Connection, Event, Fact, LaunchMode, Page, ShellState},
    Source,
};

pub const TITLE: &str = "GPro | Offline fixture preview";
pub const BANNER: &str = "OFFLINE PREVIEW  /  Built-in fictional data only";
pub const FOOTER: &str = "Read-only. No device is connected or queried by this window.";
pub const FIRST_NAV_ID: u16 = 100;

pub struct Preview {
    shell: ShellState,
    overview: OfflineOverview,
}

pub struct View {
    pub page: Page,
    pub buttons: [(Page, bool); 7],
    pub content: String,
}

pub fn label(page: Page) -> &'static str {
    match page {
        Page::Overview => "Overview",
        Page::Picture => "Picture",
        Page::Audio => "Audio",
        Page::Game => "Game",
        Page::Light => "Light",
        Page::Automation => "Automation",
        Page::Settings => "Settings",
    }
}

impl Preview {
    pub fn new() -> Self {
        let connected = Connection::Connected;
        let yes = Fact::Known(true);
        let no = Fact::Known(false);
        let stamp = |revision| Stamp { generation: 1, revision };
        let source = SourceSample { desktop: Some(false), external: Some(Source::Dp) };
        let device = BasicAudio {
            backlight: Some(48),
            state_backlight: Some(48),
            volume: Some(17),
            volume_max: Some(30),
            muted: Some(false),
            ..Default::default()
        };

        let mut shell = ShellState::new(LaunchMode::Manual, Default::default());
        // The return value has no consumer. This preview never dispatches shell intents.
        drop(shell.reduce(Event::Observe(AppSnapshot {
            source_generation: Some(stamp(1).generation),
            source_revision: stamp(1).revision,
            connection: connected,
            attached: yes,
            saved_monitor: no,
            monitor_control: Fact::Unavailable,
            source: Fact::Known(ActiveSource::Input(Source::Dp)),
            source_switch_available: Fact::Unavailable,
            ..Default::default()
        })));

        let mut overview = OfflineOverview::default();
        overview.observe_connection(stamp(1), ConnectionFacts {
            state: connected, attached: yes, saved_monitor: no,
        }).expect("valid built-in connection");
        let ticket = overview.begin_refresh(stamp(2), Scope::Overview).expect("valid built-in stamp");
        overview.publish_overview(ticket, OverviewFixture {
            capabilities: Capabilities { settings: yes, video_signal: yes },
            before: Read::Observed(source),
            after: Read::Observed(source),
            device_state: Read::Observed(device),
            picture: Read::Observed(Picture { backlight_mirror: Some(48), contrast: Some(57), ..Default::default() }),
            signal_hdr: Read::Observed(false),
        }).expect("valid built-in overview");
        Self { shell, overview }
    }

    pub fn navigate(&mut self, id: u16) -> bool {
        let Some(index) = id.checked_sub(FIRST_NAV_ID) else { return false };
        let Some(&(page, true)) = self.shell.main_view().sidebar.get(usize::from(index)) else {
            return false;
        };
        drop(self.shell.reduce(Event::Navigate(Some(page))));
        true
    }

    pub fn view(&self) -> View {
        let shell = self.shell.main_view();
        let page = shell.selection.unwrap_or(Page::Overview);
        let overview = self.overview.view();
        let content = match (page, overview.snapshot) {
            (Page::Overview | Page::Picture | Page::Audio | Page::Game, Snapshot::Current { report, .. }) => {
                let values = report.brightness_volume;
                let backlight = describe(values.backlight, |n| format!("{n}%"));
                let contrast = describe(values.contrast, |n| format!("{n}%"));
                let volume = match (values.volume.value(), values.volume_max.value()) {
                    (Some(n), Some(maximum)) => format!("{n} of {maximum} steps"),
                    _ => describe(values.volume, |n| format!("{n} steps")),
                };
                let mute = describe(values.muted, |value| on_off(value).into());
                let hdr = describe(report.display_mode.signal_hdr, |value| on_off(value).into());
                let source = describe(report.input_source.active, |source| match source {
                    ActiveSource::Desktop => "Desktop",
                    ActiveSource::Input(Source::Dp) => "DisplayPort",
                    ActiveSource::Input(Source::Hdmi1) => "HDMI 1",
                    ActiveSource::Input(Source::Hdmi2) => "HDMI 2",
                    ActiveSource::Input(Source::UsbC) => "USB-C",
                }.into());
                match page {
                    Page::Overview => {
                        let connection = if overview.connection == ConnectionStatus::ConnectedAttached {
                            "Simulated connected and attached"
                        } else {
                            "Not provided by fixture"
                        };
                        format!("Fictional monitor\r\n\r\nFixture connection: {connection}\r\nInput: {source}\r\nBacklight: {backlight}\r\nVolume: {volume}\r\nHDR signal: {hdr}")
                    }
                    Page::Picture => format!("Fixture picture\r\n\r\nBacklight: {backlight}\r\nContrast: {contrast}"),
                    Page::Audio => format!("Fixture audio\r\n\r\nVolume: {volume}\r\nMuted: {mute}"),
                    Page::Game => format!("Fixture signal\r\n\r\nInput: {source}\r\nHDR signal: {hdr}\r\n\r\nNo game controls are available."),
                    _ => unreachable!(),
                }
            }
            (Page::Light, _) => "No lighting readings are included in this fixture.".into(),
            (Page::Automation, _) => "No rules are loaded or run by this preview.".into(),
            (Page::Settings, _) => "Settings are not read or changed by this preview.".into(),
            _ => "No fixture report is available.".into(),
        };
        View { page, buttons: shell.sidebar, content }
    }
}

fn describe<T>(reading: Reading<T>, format: impl FnOnce(T) -> String) -> String {
    match reading {
        Reading::Observed { value, .. } => format(value),
        Reading::Hint { value, .. } => format!("{} (fixture hint)", format(value)),
        Reading::Unknown => "Unknown".into(),
        Reading::ReadFailed => "Fixture read failed".into(),
        Reading::Unsupported => "Unsupported in fixture".into(),
        Reading::SourceUnconfirmed => "Fixture input unconfirmed".into(),
    }
}

fn on_off(value: bool) -> &'static str {
    if value { "On" } else { "Off" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_overview_is_read_only_and_explicitly_offline() {
        let view = Preview::new().view();
        assert!(TITLE.contains("Offline") && BANNER.contains("fictional"));
        assert!(FOOTER.contains("Read-only"));
        assert_eq!(view.page, Page::Overview);
        assert!(view.content.contains("Fixture connection: Simulated"));
        assert!(view.content.contains("DisplayPort"));
        assert!(view.content.contains("48%"));
        assert!(view.content.contains("17 of 30 steps"));
        assert!(view.content.contains("HDR signal: Off"));
    }

    #[test]
    fn all_shell_pages_render_their_own_text_and_return_to_the_same_fixture() {
        let mut preview = Preview::new();
        let original = preview.view().content;
        let expected = ["Fictional monitor", "Contrast: 57%", "Muted: Off",
            "No game controls", "No lighting readings", "No rules", "not read or changed"];
        for (index, (page, enabled)) in preview.view().buttons.into_iter().enumerate() {
            assert!(enabled);
            assert!(preview.navigate(FIRST_NAV_ID + index as u16));
            let view = preview.view();
            assert_eq!(view.page, page);
            assert!(!label(view.page).is_empty());
            assert!(view.content.contains(expected[index]));
        }
        assert!(preview.navigate(FIRST_NAV_ID));
        assert_eq!(preview.view().content, original);
    }

    #[test]
    fn out_of_range_ids_cannot_navigate() {
        let mut preview = Preview::new();
        assert!(preview.navigate(FIRST_NAV_ID + 2));
        for unknown in [0, FIRST_NAV_ID - 1, FIRST_NAV_ID + 7, u16::MAX] {
            assert!(!preview.navigate(unknown));
            assert_eq!(preview.view().page, Page::Audio);
        }
    }
}
