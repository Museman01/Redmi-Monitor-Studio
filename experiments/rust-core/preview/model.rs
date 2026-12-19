//! Render one frame of the built-in fictional session without executing shell intents.
use redmi_wire_core::{
    agent_audio::{AudioInspection, Observation as AudioValue, SoundEffectStatus},
    display_catalog::{Observation, State},
    fixture_session::{Current, FixtureScenario, Projection},
    gaming::{ChoiceGate, CrosshairStyle},
    offline_overview::Reading,
    shell_state::{ActiveSource, Event, Fact, Page, ShellState},
    Source,
};

pub const TITLE: &str = "GPro | Offline fixture preview";
pub const BANNER: &str = "OFFLINE PREVIEW  /  Built-in fictional data only";
pub const FOOTER: &str = "Read-only. No device is connected or queried by this window.";
pub const FIRST_NAV_ID: u16 = 100;

pub struct Preview {
    shell: ShellState,
    projection: Projection,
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
        Self::from_scenario(FixtureScenario::Normal)
    }

    fn from_scenario(scenario: FixtureScenario) -> Self {
        let mut session = scenario.replay().expect("valid built-in fixture");
        let frame = session.frames.pop().expect("fixture has a terminal frame");
        Self { shell: session.shell, projection: frame.projection }
    }

    pub fn navigate(&mut self, id: u16) -> bool {
        let Some(index) = id.checked_sub(FIRST_NAV_ID) else { return false };
        let Some(&(page, true)) = self.shell.main_view().sidebar.get(usize::from(index)) else {
            return false;
        };
        // Navigation is local. The returned intents have no consumer.
        drop(self.shell.reduce(Event::Navigate(Some(page))));
        true
    }

    pub fn view(&self) -> View {
        let shell = self.shell.main_view();
        let page = shell.selection.unwrap_or(Page::Overview);
        let content = match page {
            Page::Light => "No lighting readings are included in this fixture.".into(),
            Page::Automation => "No rules are loaded or run by this preview.".into(),
            Page::Settings => "Settings are not read or changed by this preview.".into(),
            _ => match &self.projection {
                Projection::Current(frame) => render_current(page, frame),
                Projection::Offline => "Fictional monitor\r\n\r\nFixture connection: Simulated disconnected\r\nNo current fixture readings.".into(),
            },
        };
        View { page, buttons: shell.sidebar, content }
    }
}

fn render_current(page: Page, frame: &Current) -> String {
    let report = &frame.overview;
    let values = report.brightness_volume;
    let backlight = || describe(values.backlight, |n| format!("{n}%"));
    let hdr = || describe(report.display_mode.signal_hdr, |value| on_off(value).into());
    let source = || describe(report.input_source.active, |source| source_name(source).into());
    match page {
        Page::Overview => {
            let volume = match (values.volume.value(), values.volume_max.value()) {
                (Some(n), Some(maximum)) => format!("{n} of {maximum} steps"),
                _ => describe(values.volume, |n| format!("{n} steps")),
            };
            format!(
                "Fictional monitor\r\n\r\nFixture connection: Simulated connected\r\nInput: {}\r\nBacklight: {}\r\nVolume: {volume}\r\nHDR signal: {}",
                source(), backlight(), hdr(),
            )
        }
        Page::Picture => format!(
            "Fixture picture\r\n\r\nPicture mode: {}\r\nBacklight: {}\r\nHDR signal: {}",
            picture_mode(&frame.picture_mode), backlight(), hdr(),
        ),
        Page::Audio => render_audio(&frame.audio),
        Page::Game => {
            let mode = fact(&frame.game.game_mode);
            let domain = match frame.game.hdr_domain {
                Fact::Known(true) => "HDR",
                Fact::Known(false) => "SDR",
                Fact::Unknown => "Unknown",
                Fact::Unavailable => "Unavailable in fixture",
            };
            let crosshair = frame.game.crosshair_readback_style.map(crosshair_name).unwrap_or("Unknown");
            let gate = match frame.crosshair_gate {
                ChoiceGate::Eligible => "Available in fixture (read-only here)".into(),
                ChoiceGate::NoContext => "Unknown (fixture input unconfirmed)".into(),
                other => format!("Not available in fixture ({other:?})"),
            };
            format!(
                "Fixture gaming\r\n\r\nGame mode: {mode}\r\nGaming signal domain: {domain}\r\nCrosshair: {crosshair}\r\nCrosshair status: {gate}"
            )
        }
        _ => unreachable!("only reading pages use the current fixture"),
    }
}

fn source_name(source: ActiveSource) -> &'static str {
    match source {
        ActiveSource::Desktop => "Desktop",
        ActiveSource::Input(Source::Dp) => "DisplayPort",
        ActiveSource::Input(Source::Hdmi1) => "HDMI 1",
        ActiveSource::Input(Source::Hdmi2) => "HDMI 2",
        ActiveSource::Input(Source::UsbC) => "USB-C",
    }
}

#[cfg(feature = "windows-fixture-tray")]
impl Preview {
    // Only the values of the shared tray projection. No OpenTray event (which
    // may propose refresh work), capability action or copy of device state.
    pub fn tray_labels(&self) -> Vec<String> {
        use redmi_wire_core::shell_state::TrayBody;
        let TrayBody::Connected(quick) = self.shell.tray_view().body else {
            return vec!["Fixture connection: No current readings".into()];
        };
        vec![
            "Fixture connection: Simulated connected".into(),
            format!("Backlight: {}", level(quick.backlight.value, "%")),
            format!("Follow: {}", fact(&quick.follow.value)),
            format!("Volume: {}", level(quick.volume.value, "%")),
            format!("Mute: {}", fact(&quick.muted.value)),
            format!("Input: {}", value(quick.source.value, |source| source_name(source).into())),
        ]
    }
}

#[cfg(feature = "windows-fixture-tray")]
fn value<T>(fact: Fact<T>, format: impl FnOnce(T) -> String) -> String {
    match fact {
        Fact::Known(value) => format(value),
        Fact::Unknown => "Unknown".into(),
        Fact::Unavailable => "Unavailable in fixture".into(),
    }
}

#[cfg(feature = "windows-fixture-tray")]
fn level(reading: Fact<u8>, suffix: &str) -> String {
    value(reading, |n| format!("{n}{suffix}"))
}

fn picture_mode(state: &State) -> String {
    match state {
        State::Available { observation: Observation::Observed { value, label: Some(label), .. }, .. } =>
            format!("{label} (ID {value})"),
        State::Available { observation: Observation::Observed { value, label: None, .. }, .. } =>
            format!("Unrecognized fixture mode (ID {value})"),
        State::Available { observation: Observation::Missing, .. } => "Unknown".into(),
        State::DependencyUnknown => "Unknown (fixture signal and mode unconfirmed)".into(),
        State::Unsupported => "Unsupported in fixture".into(),
        State::Inactive => "Inactive in fixture".into(),
        State::NoCompatibleDomain => "No compatible modes in fixture".into(),
    }
}

fn render_audio(audio: &AudioInspection) -> String {
    let values = audio.page_values();
    let volume = match (values.get("volume"), values.get("volume_max")) {
        (Some(AudioValue::Integer(n)), Some(AudioValue::Integer(max))) => format!("{n} of {max} steps"),
        (Some(AudioValue::Integer(n)), _) => format!("{n} steps (maximum unknown)"),
        _ => "Unknown".into(),
    };
    let muted = match values.get("muted") {
        Some(AudioValue::Boolean(value)) => on_off(*value),
        _ => "Unknown",
    };
    let id = |field| match values.get(field) {
        Some(AudioValue::Integer(n)) => n.to_string(),
        Some(AudioValue::OpenInteger(n)) => n.as_str().to_string(),
        _ => "Unknown".into(),
    };
    let effect = match audio.sound_effect_status {
        SoundEffectStatus::NotAdvertised => "Not supported in fixture",
        SoundEffectStatus::Unavailable => "Fixture read unavailable",
        SoundEffectStatus::Incomplete => "Fixture read incomplete",
        SoundEffectStatus::Complete => "Fixture read complete",
    };
    format!(
        "Fixture audio\r\n\r\nVolume: {volume}\r\nMuted: {muted}\r\nSound mode ID: {}\r\nOutput ID: {}\r\nSound effect: {effect}",
        id("sound_mode"), id("audio_output_device"),
    )
}

fn crosshair_name(style: CrosshairStyle) -> &'static str {
    match style {
        CrosshairStyle::Off => "Off",
        CrosshairStyle::WhiteRingDot => "White ring and dot",
        CrosshairStyle::WhiteDot => "White dot",
        CrosshairStyle::WhiteCrossDot => "White cross and dot",
        CrosshairStyle::GreenChevron => "Green chevron",
        CrosshairStyle::GreenHollowCross => "Green hollow cross",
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

fn fact(value: &Fact<bool>) -> &'static str {
    match value {
        Fact::Known(value) => on_off(*value),
        Fact::Unknown => "Unknown",
        Fact::Unavailable => "Unavailable in fixture",
    }
}

fn on_off(value: bool) -> &'static str {
    if value { "On" } else { "Off" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn navigate(preview: &mut Preview, offset: u16) -> String {
        assert!(preview.navigate(FIRST_NAV_ID + offset));
        preview.view().content
    }

    #[test]
    fn fixture_overview_is_read_only_and_explicitly_offline() {
        let view = Preview::new().view();
        assert!(TITLE.contains("Offline") && BANNER.contains("fictional"));
        assert!(FOOTER.contains("Read-only"));
        assert_eq!(view.page, Page::Overview);
        for value in ["Fixture connection: Simulated", "HDMI 1", "71%", "15 of 50 steps", "HDR signal: Off"] {
            assert!(view.content.contains(value), "{value}");
        }
    }

    #[test]
    fn all_shell_pages_render_their_own_text_and_return_to_the_same_fixture() {
        let mut preview = Preview::new();
        let original = preview.view().content;
        let expected: [&[&str]; 7] = [
            &["Fictional monitor"],
            &["Picture mode: 游戏 (ID 4)", "Backlight: 71%"],
            &["Volume: 15 of 50 steps", "Muted: Off", "Sound mode ID: 3", "Output ID: 1", "Fixture read complete"],
            &["Game mode: On", "Gaming signal domain: SDR", "Crosshair: White dot", "read-only here"],
            &["No lighting readings"],
            &["No rules"],
            &["not read or changed"],
        ];
        for (index, (page, enabled)) in preview.view().buttons.into_iter().enumerate() {
            assert!(enabled);
            let content = navigate(&mut preview, index as u16);
            assert_eq!(preview.view().page, page);
            assert!(!label(page).is_empty());
            for prefix in expected[index] {
                assert!(content.contains(prefix), "{content:?} did not include {prefix:?}");
            }
        }
        assert_eq!(navigate(&mut preview, 0), original);
    }

    #[test]
    fn partial_frame_shows_explicit_unknowns_instead_of_prior_readbacks() {
        let mut preview = Preview::from_scenario(FixtureScenario::Partial);
        let overview = navigate(&mut preview, 0);
        assert!(overview.contains("Input: Fixture input unconfirmed"));
        assert!(overview.contains("Backlight: 42% (fixture hint)"));
        assert!(overview.contains("Volume: Fixture read failed"));
        let picture = navigate(&mut preview, 1);
        assert!(picture.contains("Picture mode: Unknown"));
        assert!(!picture.contains("ID 4"));
        let audio = navigate(&mut preview, 2);
        assert!(audio.contains("Volume: Unknown") && audio.contains("Muted: Unknown"));
        assert!(audio.contains("Sound effect: Fixture read unavailable"));
        assert!(!audio.contains("15 of 50"));
        let game = navigate(&mut preview, 3);
        assert!(game.contains("Game mode: Unavailable in fixture") && game.contains("Gaming signal domain: Unavailable in fixture"));
        assert!(game.contains("Crosshair: Unknown") && game.contains("fixture input unconfirmed"));
        assert!(!game.contains("White dot"));
    }

    #[test]
    fn disconnect_disables_device_pages_and_shows_no_old_readings() {
        let mut preview = Preview::from_scenario(FixtureScenario::Disconnected);
        let view = preview.view();
        assert_eq!(view.page, Page::Overview);
        assert!(view.content.contains("Simulated disconnected") && view.content.contains("No current fixture readings"));
        assert!(!view.content.contains("HDMI") && !view.content.contains("71%"));
        assert_eq!(view.buttons.map(|(_, enabled)| enabled), [true, false, false, false, false, true, true]);
        for offset in 1..=4 {
            assert!(!preview.navigate(FIRST_NAV_ID + offset));
            assert_eq!(preview.view().content, view.content);
        }
    }

    #[cfg(feature = "windows-fixture-tray")]
    #[test]
    fn tray_uses_shared_readbacks_without_refresh_or_navigation() {
        let mut preview = Preview::new();
        let original_tray = preview.shell.tray_view();
        let labels = preview.tray_labels();
        for label in ["Fixture connection: Simulated connected", "Backlight: 71%", "Volume: 30%", "Input: HDMI 1"] {
            assert!(labels.iter().any(|row| row == label), "{labels:?}");
        }
        assert_eq!(preview.shell.tray_view(), original_tray);
        assert!(preview.navigate(FIRST_NAV_ID + 2));
        assert_eq!(preview.tray_labels(), labels);
        assert_eq!(preview.view().page, Page::Audio);
        assert_eq!(preview.shell.tray_view(), original_tray);
    }

    #[cfg(feature = "windows-fixture-tray")]
    #[test]
    fn tray_never_borrows_prior_or_hint_values_for_partial_or_disconnected_frames() {
        let partial = Preview::from_scenario(FixtureScenario::Partial).tray_labels();
        assert!(partial.iter().any(|row| row == "Volume: Unknown"));
        assert!(partial.iter().any(|row| row == "Input: Unknown"));
        assert!(!partial.join(";").contains("42%"));
        assert_eq!(
            Preview::from_scenario(FixtureScenario::Disconnected).tray_labels(),
            ["Fixture connection: No current readings"],
        );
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
