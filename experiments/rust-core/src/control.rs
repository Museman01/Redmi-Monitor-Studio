//! Typed device profiles and serial, readback-verified control.
//! The backend is responsible for authenticating and identifying the physical device.
use crate::Source;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile { GPro2025, GPro2026, GProSharedAndroid }

impl Profile {
    /// Android model identifies a shared family, not a product generation.
    pub fn identify(edid: &str, model: &str) -> Option<Self> {
        let known_model = model.trim().eq_ignore_ascii_case("MiTV-MFFU1");
        let edid = edid.trim();
        if edid.is_empty() {
            return known_model.then_some(Self::GProSharedAndroid);
        }
        if edid.eq_ignore_ascii_case("XMI27B3") {
            Some(Self::GPro2025)
        } else if edid.eq_ignore_ascii_case("XMI3009") {
            Some(Self::GPro2026)
        } else {
            None
        }
    }

    pub fn supports(self, source: Source) -> bool {
        source != Source::UsbC || self == Self::GPro2026
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub source: Option<Source>,
    pub volume: Option<u8>,
    pub backlight: Option<u8>,
    pub muted: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting { Source(Source), Volume(u8), Backlight(u8) }

impl Setting {
    fn matches(self, state: &State) -> bool {
        match self {
            Self::Source(v) => state.source == Some(v),
            Self::Volume(v) => state.volume == Some(v),
            Self::Backlight(v) => state.backlight == Some(v),
        }
    }

    fn valid(self, profile: Profile) -> bool {
        match self {
            Self::Source(v) => profile.supports(v),
            Self::Volume(v) => v <= 100,
            Self::Backlight(v) => (1..=100).contains(&v),
        }
    }
}

/// A single connected backend, bound to one physical device.
/// Never automatically retry writes; an ambiguous timeout must be reported.
pub trait Backend {
    type Error;
    fn read_state(&mut self) -> Result<State, Self::Error>;
    fn write(&mut self, setting: Setting) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum ControlError<E> { InvalidSetting, Backend(E), NotConfirmed(Setting) }

/// Exclusive mutable access serializes calls; share via a Mutex if needed.
/// No automatic switching between independent transports.
pub struct Controller<B> { profile: Profile, backend: B }

impl<B: Backend> Controller<B> {
    pub fn new(profile: Profile, backend: B) -> Self {
        Self { profile, backend }
    }

    pub fn state(&mut self) -> Result<State, ControlError<B::Error>> {
        self.backend.read_state().map_err(ControlError::Backend)
    }

    pub fn set(&mut self, setting: Setting) -> Result<State, ControlError<B::Error>> {
        if !setting.valid(self.profile) {
            return Err(ControlError::InvalidSetting);
        }
        let before = self.state()?;
        // Last external source may match even when a built-in app is foregrounded.
        if !matches!(setting, Setting::Source(_)) && setting.matches(&before) {
            return Ok(before);
        }
        self.backend.write(setting).map_err(ControlError::Backend)?;
        let after = self.state()?;
        if setting.matches(&after) {
            Ok(after)
        } else {
            Err(ControlError::NotConfirmed(setting))
        }
    }

    pub fn into_backend(self) -> B { self.backend }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Failure { Read, Write }
    #[derive(Default)]
    struct Fake {
        states: VecDeque<Result<State, Failure>>,
        writes: Vec<Setting>,
        fail_write: bool,
        reads: usize,
    }

    impl Backend for Fake {
        type Error = Failure;
        fn read_state(&mut self) -> Result<State, Failure> {
            self.reads += 1;
            self.states.pop_front().unwrap_or(Err(Failure::Read))
        }
        fn write(&mut self, setting: Setting) -> Result<(), Failure> {
            self.writes.push(setting);
            if self.fail_write { Err(Failure::Write) } else { Ok(()) }
        }
    }

    fn volume(v: u8) -> State { State { volume: Some(v), ..State::default() } }
    fn source(v: Source) -> State { State { source: Some(v), ..State::default() } }
    fn fake(states: &[State]) -> Fake {
        Fake { states: states.iter().copied().map(Ok).collect(), ..Fake::default() }
    }

    #[test]
    fn profile_identity() {
        use Profile::*;
        for (edid, model, expected) in [
            (" Xmi27b3 ", "", Some(GPro2025)),
            ("", "mitv-mffu1", Some(GProSharedAndroid)),
            ("XMI3009", "", Some(GPro2026)),
            ("XMI3009", "MiTV-MFFU1", Some(GPro2026)),
            ("UNKNOWN", "MiTV-MFFU1", None),
            ("", "", None),
        ] {
            assert_eq!(Profile::identify(edid, model), expected);
        }
    }

    #[test]
    fn invalid_values_never_reach_backend() {
        let mut c = Controller::new(Profile::GPro2025, Fake::default());
        for v in [Setting::Volume(101), Setting::Backlight(0),
                  Setting::Backlight(101), Setting::Source(Source::UsbC)] {
            assert_eq!(c.set(v), Err(ControlError::InvalidSetting));
        }
        let b = c.into_backend();
        assert_eq!(b.reads, 0);
        assert!(b.writes.is_empty());
    }

    #[test]
    fn duplicate_volume_skips_write() {
        let mut c = Controller::new(Profile::GPro2025, fake(&[volume(20)]));
        assert_eq!(c.set(Setting::Volume(20)), Ok(volume(20)));
        let b = c.into_backend();
        assert_eq!(b.reads, 1);
        assert!(b.writes.is_empty());
    }

    #[test]
    fn confirmed_write() {
        let mut c = Controller::new(Profile::GPro2025, fake(&[volume(20), volume(30)]));
        assert_eq!(c.set(Setting::Volume(30)), Ok(volume(30)));
        assert_eq!(c.into_backend().writes, vec![Setting::Volume(30)]);
    }

    #[test]
    fn source_always_activates() {
        let dp = source(Source::Dp);
        let mut c = Controller::new(Profile::GPro2025, fake(&[dp, dp]));
        assert_eq!(c.set(Setting::Source(Source::Dp)), Ok(dp));
        assert_eq!(c.into_backend().writes, vec![Setting::Source(Source::Dp)]);
    }

    #[test]
    fn not_applied_does_not_retry() {
        let mut c = Controller::new(Profile::GPro2025, fake(&[volume(20), volume(20)]));
        assert_eq!(c.set(Setting::Volume(30)), Err(ControlError::NotConfirmed(Setting::Volume(30))));
        assert_eq!(c.into_backend().writes.len(), 1);
    }

    #[test]
    fn write_failure_does_not_retry() {
        let mut b = fake(&[volume(20)]);
        b.fail_write = true;
        let mut c = Controller::new(Profile::GPro2025, b);
        assert_eq!(c.set(Setting::Volume(30)), Err(ControlError::Backend(Failure::Write)));
        assert_eq!(c.into_backend().writes.len(), 1);
    }

    #[test]
    fn failed_initial_read_blocks_write() {
        let mut c = Controller::new(Profile::GPro2025, Fake::default());
        assert_eq!(c.set(Setting::Volume(30)), Err(ControlError::Backend(Failure::Read)));
        assert!(c.into_backend().writes.is_empty());
    }

    #[test]
    fn failed_readback_does_not_retry() {
        let mut c = Controller::new(Profile::GPro2025, fake(&[volume(20)]));
        assert_eq!(c.set(Setting::Volume(30)), Err(ControlError::Backend(Failure::Read)));
        assert_eq!(c.into_backend().writes.len(), 1);
    }

    #[test]
    fn usb_c_supported_on_2026() {
        let target = source(Source::UsbC);
        let mut c = Controller::new(Profile::GPro2026, fake(&[source(Source::Dp), target]));
        assert_eq!(c.set(Setting::Source(Source::UsbC)), Ok(target));
    }

    #[test]
    fn backlight_readback_and_dedup() {
        let old = State { backlight: Some(25), ..State::default() };
        let new = State { backlight: Some(80), ..State::default() };
        let mut c = Controller::new(Profile::GPro2025, fake(&[old, new, new]));
        assert_eq!(c.set(Setting::Backlight(80)), Ok(new));
        assert_eq!(c.set(Setting::Backlight(80)), Ok(new));
        assert_eq!(c.into_backend().writes, vec![Setting::Backlight(80)]);
    }
}
