//! Offline D20 policy. All input and confirmation records are synthetic values;
//! no OS event, write, timer, or HUD operation is performed here.

use crate::brightness_sync::should_handle_brightness_key;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

pub const LEVEL_DEBOUNCE_MS: u64 = 40;
pub const BACKLIGHT_RAMP_MS: u16 = 220;
pub const HUD_VISIBLE_MS: u16 = 1800;
pub const HUD_FADE_MS: u16 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Brighter,
    Dimmer,
    Louder,
    Quieter,
    Mute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    SystemDefined { subtype: i16, data1: u32 },
    HardwareKeyDown { code: i64 },
    HardwareKeyUp,
    CustomShortcut,
    TrayAction,
    Other,
}

impl Event {
    pub fn key(self) -> Option<Key> {
        use Key::*;
        match self {
            Self::SystemDefined { subtype: 8, data1 } if (data1 >> 8) & 0xff == 0x0a => {
                match data1 >> 16 {
                    0 => Some(Louder),
                    1 => Some(Quieter),
                    2 => Some(Brighter),
                    3 => Some(Dimmer),
                    7 => Some(Mute),
                    _ => None,
                }
            }
            Self::HardwareKeyDown { code } => match code {
                72 => Some(Louder),
                73 => Some(Quieter),
                74 => Some(Mute),
                144 => Some(Brighter),
                145 => Some(Dimmer),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub brightness: bool,
    pub volume: bool,
    pub builtin_follow_owns_brightness: bool,
}

impl Options {
    pub fn permission_banner(self, capture_available: bool) -> bool {
        !capture_available
            && (self.volume || (self.brightness && !self.builtin_follow_owns_brightness))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RouteMatch {
    Target,
    Other,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Context {
    pub options: Options,
    pub capture_available: bool,
    pub can_control: bool,
    /// Fixture-issued nonzero identity; absent means not verified locally attached.
    pub attached_target: Option<u64>,
    pub pointer_display: RouteMatch,
    pub sound_output: RouteMatch,
}

impl Context {
    fn scope(self, lane: Lane) -> Option<u64> {
        if !self.capture_available || !self.can_control {
            return None;
        }
        let allowed = match lane {
            Lane::Backlight => should_handle_brightness_key(
                self.options.builtin_follow_owns_brightness,
                self.options.brightness && self.pointer_display == RouteMatch::Target,
            ),
            Lane::Audio => self.options.volume && self.sound_output == RouteMatch::Target,
        };
        self.attached_target
            .filter(|target| allowed && *target != 0)
    }
}

/// Supply normalized model/EDID aliases drawn from the scoped monitor. A
/// display name is not a substitute for an explicit conflicting display ID.
pub fn pointer_match(
    is_builtin: Option<bool>,
    display_id: Option<u64>,
    target_id: Option<u64>,
    name: Option<&str>,
    aliases: &[&str],
) -> RouteMatch {
    match is_builtin {
        Some(true) => return RouteMatch::Other,
        Some(false) => {}
        None => return RouteMatch::Unknown,
    }
    match (
        display_id.filter(|id| *id != 0),
        target_id.filter(|id| *id != 0),
    ) {
        (Some(display), Some(target)) if display == target => RouteMatch::Target,
        (Some(_), Some(_)) => RouteMatch::Other,
        _ => output_name_match(name, aliases),
    }
}

/// An absent/blank candidate or empty alias set is not positive evidence.
/// When aliases exist, allow a case-insensitive substring (e.g. an eqMac suffix).
pub fn output_name_match(name: Option<&str>, aliases: &[&str]) -> RouteMatch {
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return RouteMatch::Unknown;
    };
    let name = name.to_lowercase();
    let mut has_alias = false;
    for alias in aliases
        .iter()
        .map(|alias| alias.trim())
        .filter(|alias| !alias.is_empty())
    {
        has_alias = true;
        if name.contains(&alias.to_lowercase()) {
            return RouteMatch::Target;
        }
    }
    if has_alias {
        RouteMatch::Other
    } else {
        RouteMatch::Unknown
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub backlight: Option<i32>,
    pub volume: Option<i32>,
    pub muted: Option<bool>,
}

/// Internal-display observations come from a separate fixture stream after the
/// system handles a brightness key. Never synthesize an internal-display write.
pub fn builtin_brightness_sample(awake: bool, readback: Option<f64>) -> Option<f64> {
    readback.filter(|level| awake && (0.0..=1.0).contains(level))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Backlight {
        percent: u8,
        ramp_ms: u16,
        user_initiated: bool,
    },
    Volume {
        percent: u8,
        unmute: bool,
    },
    Mute {
        muted: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Backlight,
    Audio,
}

impl Action {
    fn lane(self) -> Lane {
        match self {
            Self::Backlight { .. } => Lane::Backlight,
            Self::Volume { .. } | Self::Mute { .. } => Lane::Audio,
        }
    }
}

impl Key {
    fn lane(self) -> Lane {
        match self {
            Self::Brighter | Self::Dimmer => Lane::Backlight,
            Self::Louder | Self::Quieter | Self::Mute => Lane::Audio,
        }
    }
}

/// Proof of dispatch from this reducer only. Feed it back with an explicit fake
/// result. It is not a wire command or permission to perform I/O.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    instance: u64,
    id: u64,
    target: u64,
    action: Action,
}

impl Ticket {
    pub fn action(self) -> Action {
        self.action
    }
    pub fn target(self) -> u64 {
        self.target
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    PassThrough,
    /// The same logical event was already handled, or this is a mute auto-repeat.
    Suppressed,
    Queued(Action),
    Ready(Ticket),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultSample {
    Failed,
    Backlight(u8),
    Audio { volume: u8, muted: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudIntent {
    pub title: &'static str,
    pub symbol: &'static str,
    pub level_percent: u8,
    pub value_text: String,
    pub visible_ms: u16,
    pub fade_ms: u16,
}

fn hud(action: Action, result: ResultSample) -> Option<HudIntent> {
    let volume_symbol = |volume, muted| match (volume, muted) {
        (_, true) | (0, _) => "speaker.slash.fill",
        (1..=33, _) => "speaker.wave.1.fill",
        (34..=66, _) => "speaker.wave.2.fill",
        _ => "speaker.wave.3.fill",
    };
    let (title, symbol, level_percent, value_text) = match (action, result) {
        (Action::Backlight { percent, .. }, ResultSample::Backlight(level)) if level == percent => {
            ("背光", "sun.max.fill", level, format!("{level}%"))
        }
        (
            Action::Volume { percent, .. },
            ResultSample::Audio {
                volume,
                muted: false,
            },
        ) if volume == percent => (
            "音量",
            volume_symbol(volume, false),
            volume,
            format!("{volume}%"),
        ),
        (Action::Mute { muted: wanted }, ResultSample::Audio { volume, muted })
            if wanted == muted && volume <= 100 =>
        {
            (
                "静音",
                volume_symbol(volume, muted),
                if muted { 0 } else { volume },
                if muted {
                    "静音".to_owned()
                } else {
                    format!("{volume}%")
                },
            )
        }
        _ => return None,
    };
    Some(HudIntent {
        title,
        symbol,
        level_percent,
        value_text,
        visible_ms: HUD_VISIBLE_MS,
        fade_ms: HUD_FADE_MS,
    })
}

fn step(current: i32, up: bool, low: i32) -> u8 {
    let notch = (current.clamp(low, 100) * 16 + 50) / 100;
    let next = (notch + if up { 1 } else { -1 }).clamp(0, 16);
    ((next * 100 + 8) / 16).clamp(low, 100) as u8
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    ticket: Ticket,
    due_ms: u64,
}

#[derive(Debug, Default)]
struct Channel {
    pending: Option<Pending>,
    inflight: Option<Ticket>,
}

#[derive(Debug)]
pub struct Reducer {
    instance: Option<u64>,
    context: Context,
    backlight: Channel,
    audio: Channel,
    now_ms: u64,
    next_ticket: u64,
    last_handled_press: Option<u64>,
}

impl Default for Reducer {
    fn default() -> Self {
        // Exhaustion fails closed; wrapping would let a retired instance's
        // ticket accidentally match one from a new instance.
        let instance = NEXT_INSTANCE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .ok();
        Self {
            instance,
            context: Context::default(),
            backlight: Channel::default(),
            audio: Channel::default(),
            now_ms: 0,
            next_ticket: 0,
            last_handled_press: None,
        }
    }
}

impl Reducer {
    pub fn set_context(&mut self, context: Context) {
        for lane in [Lane::Backlight, Lane::Audio] {
            let prior = self.context.scope(lane);
            if prior != context.scope(lane) || prior.is_none() {
                *self.channel(lane) = Channel::default();
            }
        }
        self.context = context;
    }

    fn channel(&mut self, lane: Lane) -> &mut Channel {
        match lane {
            Lane::Backlight => &mut self.backlight,
            Lane::Audio => &mut self.audio,
        }
    }

    /// `press_id` is assigned by the fixture, monotonically increasing across
    /// distinct presses/repeats and shared by duplicate representations of the
    /// same press. This does not guess whether two native messages are duplicates.
    /// Dispatch due work by calling `advance` before feeding later presses.
    pub fn press(
        &mut self,
        press_id: u64,
        event: Event,
        repeat: bool,
        now_ms: u64,
        observed: Snapshot,
    ) -> Decision {
        let Some(key) = event.key() else {
            return Decision::PassThrough;
        };
        let lane = key.lane();
        let Some(target) = self.context.scope(lane) else {
            return Decision::PassThrough;
        };
        let Some(instance) = self.instance else {
            return Decision::PassThrough;
        };
        if now_ms < self.now_ms {
            return Decision::PassThrough;
        }
        self.now_ms = now_ms;
        if self.last_handled_press.is_some_and(|last| last >= press_id) {
            return Decision::Suppressed;
        }
        self.last_handled_press = Some(press_id);
        if repeat && key == Key::Mute {
            return Decision::Suppressed;
        }
        let Some(id) = self.next_ticket.checked_add(1) else {
            return Decision::PassThrough;
        };
        self.next_ticket = id;
        let channel = self.channel(lane);
        let previous = channel
            .pending
            .map(|p| p.ticket)
            .or(channel.inflight)
            .map(Ticket::action);
        let action = match key {
            Key::Brighter | Key::Dimmer => {
                let current = match previous {
                    Some(Action::Backlight { percent, .. }) => i32::from(percent),
                    _ => observed.backlight.unwrap_or(50),
                };
                Action::Backlight {
                    percent: step(current, key == Key::Brighter, 1),
                    ramp_ms: BACKLIGHT_RAMP_MS,
                    user_initiated: true,
                }
            }
            Key::Louder | Key::Quieter => {
                let (current, unmute) = match previous {
                    Some(Action::Volume { percent, unmute }) => (i32::from(percent), unmute),
                    Some(Action::Mute { muted }) => (observed.volume.unwrap_or(50), muted),
                    _ => (
                        observed.volume.unwrap_or(50),
                        observed.muted.unwrap_or(false),
                    ),
                };
                Action::Volume {
                    percent: step(current, key == Key::Louder, 0),
                    unmute,
                }
            }
            Key::Mute => {
                let muted = match previous {
                    Some(Action::Mute { muted }) => muted,
                    Some(Action::Volume { .. }) => false,
                    _ => observed.muted.unwrap_or(false),
                };
                Action::Mute { muted: !muted }
            }
        };
        let ticket = Ticket {
            instance,
            id,
            target,
            action,
        };
        // Newer same-lane intent retires an older completion as HUD evidence,
        // regardless of whether the older operation was dispatched yet.
        channel.inflight = None;
        if key == Key::Mute {
            channel.pending = None;
            channel.inflight = Some(ticket);
            Decision::Ready(ticket)
        } else {
            channel.pending = Some(Pending {
                ticket,
                due_ms: now_ms.saturating_add(LEVEL_DEBOUNCE_MS),
            });
            Decision::Queued(action)
        }
    }

    /// Advance the fixture monotonic clock. No sleeping or scheduling.
    /// Backlight precedes audio when both lanes are due.
    pub fn advance(&mut self, now_ms: u64) -> [Option<Ticket>; 2] {
        if now_ms < self.now_ms {
            return [None, None];
        }
        self.now_ms = now_ms;
        [Lane::Backlight, Lane::Audio].map(|lane| {
            let scope = self.context.scope(lane);
            let channel = self.channel(lane);
            let ready = channel.pending.filter(|pending| now_ms >= pending.due_ms)?;
            channel.pending = None;
            if scope != Some(ready.ticket.target) {
                return None;
            }
            channel.inflight = Some(ready.ticket);
            Some(ready.ticket)
        })
    }

    /// Fail, mismatch, duplicate, stale generation or changed scope yield no
    /// feedback; a matching fake confirmation is single-use.
    /// Supply the latest confirmed snapshot to subsequent calls to `press`.
    pub fn settle(&mut self, ticket: Ticket, result: ResultSample) -> Option<HudIntent> {
        if self.instance != Some(ticket.instance) {
            return None;
        }
        let lane = ticket.action.lane();
        if self.context.scope(lane) != Some(ticket.target) {
            return None;
        }
        let channel = self.channel(lane);
        if channel.inflight != Some(ticket) {
            return None;
        }
        channel.inflight = None;
        hud(ticket.action, result)
    }
}
