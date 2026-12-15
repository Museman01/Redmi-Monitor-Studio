//! Edge detection for future OS adapters. No OS API, timer or background service.
use crate::simulation::Event;
#[derive(Default)]
pub struct EventGate {
    hdr: Option<bool>,
    foreground: Option<String>,
    minute: Option<(i32, u16)>,
}
impl EventGate {
    /// First observation establishes baseline, not an automation trigger.
    pub fn hdr(&mut self, enabled: bool) -> Option<Event> {
        let old = self.hdr.replace(enabled);
        old.filter(|v| *v != enabled).map(|_| Event::Hdr(enabled))
    }
    pub fn foreground(&mut self, name: &str) -> Option<Event> {
        let name = name.trim().to_ascii_lowercase();
        if !Event::ForegroundApp(name.clone()).valid() { return None; }
        if self.foreground.as_deref() == Some(name.as_str()) { return None; }
        let old = self.foreground.replace(name.clone());
        old.map(|_| Event::ForegroundApp(name))
    }
    /// Day is a caller-provided ordered local-calendar day index.
    /// Ignore backward clock changes and repeated minutes; no catch-up.
    pub fn minute(&mut self, day: i32, minute: u16) -> Option<Event> {
        if minute >= 1440 { return None; }
        let next = (day, minute);
        if self.minute.is_some_and(|old| next <= old) { return None; }
        let old = self.minute.replace(next);
        old.map(|_| Event::Minute(minute))
    }
    pub fn reset(&mut self) { *self = Self::default(); }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn baseline_and_edges() {
        let mut g = EventGate::default();
        assert_eq!(g.hdr(true),None);
        assert_eq!(g.hdr(true),None);
        assert_eq!(g.hdr(false),Some(Event::Hdr(false)));
        assert_eq!(g.foreground("game.exe"),None);
        assert_eq!(g.foreground(" GAME.EXE "),None);
        assert_eq!(g.foreground(""),None);
        assert_eq!(g.foreground("editor.exe"),Some(Event::ForegroundApp("editor.exe".into())));
        g.reset(); assert_eq!(g.hdr(true),None);
    }
    #[test]
    fn minute_repeat_backward_and_rollover() {
        let mut g = EventGate::default();
        assert_eq!(g.minute(7,1437),None);
        assert_eq!(g.minute(7,1439),Some(Event::Minute(1439)));
        assert_eq!(g.minute(7,1438),None);
        assert_eq!(g.minute(7,1439),None);
        assert_eq!(g.minute(8,0),Some(Event::Minute(0)));
        assert_eq!(g.minute(8,1440),None);
        g.reset(); assert_eq!(g.minute(7,10),None);
    }
}
