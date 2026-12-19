//! Explicit production-callable owner for a reserved message-pump thread.
//! Keep this separate from the existing Tauri window shortcut. The app must
//! supply authoritative lifecycle/context updates before processing queued keys.
//! A Windows owner inherits ThreadHotkeys' unsafe constructor contract: one
//! registrar on its exclusively reserved thread for that thread's lifetime.
//! Disable and re-enable the same owner; never recreate an owner on a running
//! thread, because already queued WM_HOTKEY messages carry no epoch.

use super::{Backend, Registrar, Status};
use crate::shortcuts::{Action, BindingId, CaptureToken, ControlContext, Decision, Error, ShortcutModel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update<T> {
    Active(T),
    Inactive,
    CleanupBlocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureError {
    CleanupBlocked,
    Shortcut(Error),
}

pub struct Owner<B: Backend> {
    registrar: Registrar<B>,
    model: ShortcutModel,
    capture: Option<CaptureToken>,
    opted_in: bool,
    foreground: bool,
    terminated: bool,
    context: ControlContext,
}

impl<B: Backend> Owner<B> {
    /// No registration occurs until explicit opt-in, foreground and readiness.
    pub fn new(backend: B, mut model: ShortcutModel) -> Self {
        model.set_editor_focused(false);
        model.invalidate_registration();
        Self { registrar: Registrar::new(backend), model, capture: None, opted_in: false,
            foreground: false, terminated: false, context: ControlContext::default() }
    }

    /// Set before pump delivery; no retry/rebind for unrelated context values.
    pub fn update(&mut self, opted_in: bool, foreground: bool, context: ControlContext)
        -> Option<Update<Vec<(BindingId, Status)>>>
    {
        let old = self.eligibility();
        self.opted_in = opted_in;
        self.foreground = foreground;
        self.context = context;
        if !foreground && self.capture.is_some() {
            self.model.set_editor_focused(false);
            self.capture = None;
        }
        let next = self.eligibility();
        // Retry failed cleanup on inactive transitions even with no gate change.
        if next != old || next == (false, false) { Some(self.refresh()) } else { None }
    }

    fn eligibility(&self) -> (bool, bool) {
        let enabled = !self.terminated && self.opted_in && self.foreground && self.capture.is_none()
            && self.context.can_control && !self.context.preset_busy;
        (enabled && self.context.local_dimming_supported,
         enabled && self.context.colorful_led_supported)
    }

    /// Recompute registration or explicitly retry failures.
    pub fn refresh(&mut self) -> Update<Vec<(BindingId, Status)>> {
        let (dimming, lighting) = self.eligibility();
        if !dimming && !lighting {
            return if self.registrar.clear(&mut self.model) { Update::Inactive }
                else { Update::CleanupBlocked };
        }
        let statuses = self.registrar.replace_filtered(&mut self.model, |action| {
            match action {
                Action::LocalDimmingToggle | Action::LocalDimmingCycle => dimming,
                Action::AmbientLightToggle | Action::AmbientLightCycle => lighting,
            }
        });
        if !self.registrar.live.is_empty() && !self.registrar.active { return Update::CleanupBlocked; }
        Update::Active(statuses)
    }

    /// Replace deserialized, validated preferences without exposing a mutable
    /// model that could leave old OS bindings behind. A capture is cancelled.
    pub fn replace_model(&mut self, mut model: ShortcutModel) -> Update<Vec<(BindingId, Status)>> {
        self.capture = None;
        model.set_editor_focused(false);
        self.model = model;
        self.refresh()
    }

    /// Must succeed before the editor begins to capture key input.
    pub fn begin_recording(&mut self, id: BindingId) -> Result<CaptureToken, CaptureError> {
        if self.terminated || !self.foreground || self.capture.is_some() { return Err(CaptureError::Shortcut(Error::WrongState)); }
        if !self.model.saved().iter().any(|row| row.id == id) {
            return Err(CaptureError::Shortcut(Error::MissingBinding));
        }
        if !self.registrar.clear(&mut self.model) { return Err(CaptureError::CleanupBlocked); }
        self.model.set_editor_focused(true);
        match self.model.begin_capture(id) {
            Ok(token) => { self.capture = Some(token.clone()); Ok(token) }
            Err(error) => {
                self.model.set_editor_focused(false);
                Err(CaptureError::Shortcut(error))
            }
        }
    }

    /// A rejected chord leaves recording active and keeps native bindings off.
    pub fn finish_recording(&mut self, token: &CaptureToken, chord: Option<(&str, &str)>)
        -> Result<Update<Vec<(BindingId, Status)>>, Error>
    {
        if self.capture.is_none() { return Err(Error::StaleCapture); }
        if let Some((modifier, key)) = chord {
            self.model.record(token, modifier, key)?;
        } else {
            self.model.cancel_capture(token)?;
        }
        self.capture = None;
        self.model.set_editor_focused(false);
        Ok(self.refresh())
    }

    /// Explicitly disable before quitting the owner thread; retries on failure
    /// do not permit any further intent meanwhile.
    pub fn shutdown(&mut self) -> bool {
        self.terminated = true;
        self.opted_in = false;
        self.foreground = false;
        self.capture = None;
        self.model.set_editor_focused(false);
        self.registrar.clear(&mut self.model)
    }

    #[cfg(any(test, windows))]
    fn message(&self, has_window: bool, message: u32, id: usize, payload: isize) -> Option<Decision> {
        if has_window || self.eligibility() == (false, false) { return None; }
        self.registrar.intent(&self.model, message, id, payload, self.context)
    }
}

#[cfg(all(windows, feature = "windows-action-hotkeys"))]
impl Owner<super::win32::ThreadHotkeys> {
    /// Pass the real queue item obtained on the owner thread, not a window
    /// callback, app event forwarded from another thread, or IPC payload.
    /// The caller must freshly check its own foreground window immediately
    /// before each delivery, not pass its last focus event or an IPC assertion.
    /// WM_HOTKEY itself is not proof of trusted input or authority to dispatch.
    pub fn pump_message(&self, message: &windows_sys::Win32::UI::WindowsAndMessaging::MSG,
        app_is_foreground_now: bool,
    )
        -> Option<Decision>
    {
        if !app_is_foreground_now { return None; }
        self.message(!message.hwnd.is_null(), message.message, message.wParam, message.lParam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{Binding, Chord, CommandIntent};
    use crate::windows_action_hotkeys::{NativeChord, RegisterFailure, FIRST_ID, HOTKEY};
    use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

    #[derive(Default)]
    struct State { ids: BTreeSet<u16>, cleanup_fails: bool, conflict: bool }
    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<State>>);
    impl Backend for Fake {
        fn bind(&mut self, id: u16, _: NativeChord) -> Result<(), RegisterFailure> {
            let mut state = self.0.borrow_mut();
            if state.conflict { return Err(RegisterFailure::Conflict); }
            assert!(state.ids.insert(id));
            Ok(())
        }
        fn unbind(&mut self, id: u16) -> bool {
            let mut state = self.0.borrow_mut();
            !state.cleanup_fails && state.ids.remove(&id)
        }
    }
    fn setup() -> (Owner<Fake>, Fake, BindingId, ControlContext) {
        let mut model = ShortcutModel::default();
        let id = BindingId::parse("12345678-1234-1234-1234-000000000001").unwrap();
        model.add(Binding { id, action: Action::LocalDimmingToggle,
            chord: Some(Chord::parse("Ctrl", "A").unwrap()) }).unwrap();
        let fake = Fake::default();
        let ctx = ControlContext { can_control: true, local_dimming_supported: true,
            ..Default::default() };
        (Owner::new(fake.clone(), model), fake, id, ctx)
    }

    #[test]
    fn opt_in_window_scope_readiness_recording_and_blur_unbind() {
        let (mut owner, fake, id, ctx) = setup();
        assert_eq!(owner.update(false, true, ctx), Some(Update::Inactive));
        assert!(fake.0.borrow().ids.is_empty());
        assert_eq!(owner.update(true, true, ctx), Some(Update::Active(vec![(id, Status::Registered)])));
        let payload = (0x41 << 16) | 2;
        assert!(owner.message(true, HOTKEY, usize::from(FIRST_ID), payload).is_none());
        assert_eq!(owner.message(false, HOTKEY, usize::from(FIRST_ID), payload).map(Decision::intent),
                   Some(CommandIntent::LocalDimming(3)));
        assert_eq!(owner.update(true, true, ControlContext { dimming: Some(1), ..ctx }), None);
        let token = owner.begin_recording(id).unwrap();
        assert!(fake.0.borrow().ids.is_empty());
        assert!(owner.finish_recording(&token, Some(("Ctrl", "not a key"))).is_err());
        assert!(fake.0.borrow().ids.is_empty());
        assert!(matches!(owner.finish_recording(&token, None), Ok(Update::Active(_))));
        assert!(owner.message(false, HOTKEY, usize::from(FIRST_ID), payload).is_none());
        assert!(owner.message(false, HOTKEY, usize::from(FIRST_ID + 1), payload).is_some());
        assert_eq!(owner.update(true, false, ctx), Some(Update::Inactive));
        assert!(fake.0.borrow().ids.is_empty());
        assert_eq!(owner.update(true, true, ControlContext { can_control: false, ..ctx }), Some(Update::Inactive));
        assert!(fake.0.borrow().ids.is_empty());
        assert!(owner.shutdown());
    }

    #[test]
    fn cleanup_failure_blocks_recording_and_conflict_is_reported() {
        let (mut owner, fake, id, ctx) = setup();
        fake.0.borrow_mut().conflict = true;
        assert_eq!(owner.update(true, true, ctx), Some(Update::Active(vec![(id, Status::Conflict)])));
        fake.0.borrow_mut().conflict = false;
        assert_eq!(owner.refresh(), Update::Active(vec![(id, Status::Registered)]));
        fake.0.borrow_mut().cleanup_fails = true;
        assert!(matches!(owner.begin_recording(id), Err(CaptureError::CleanupBlocked)));
        assert!(owner.message(false, HOTKEY, usize::from(FIRST_ID + 1), (0x41 << 16) | 2).is_none());
        assert!(!owner.shutdown());
        fake.0.borrow_mut().cleanup_fails = false;
        assert_eq!(owner.update(true, true, ctx), Some(Update::Inactive));
        assert!(fake.0.borrow().ids.is_empty());
        assert!(matches!(owner.begin_recording(id), Err(CaptureError::Shortcut(Error::WrongState))));
        assert_eq!(owner.refresh(), Update::Inactive);
        assert!(owner.shutdown());
    }

    #[test]
    fn missing_row_preserves_binding_and_delayed_recording_cannot_mutate_a_new_capture() {
        let (mut owner, fake, id, ctx) = setup();
        let missing = BindingId::parse("12345678-1234-1234-1234-000000000002").unwrap();
        let payload = (0x41 << 16) | 2;
        assert_eq!(owner.update(true, true, ctx), Some(Update::Active(vec![(id, Status::Registered)])));
        assert!(matches!(owner.begin_recording(missing), Err(CaptureError::Shortcut(Error::MissingBinding))));
        assert!(owner.message(false, HOTKEY, usize::from(FIRST_ID), payload).is_some());
        assert!(fake.0.borrow().ids.contains(&FIRST_ID));

        let a = owner.begin_recording(id).unwrap();
        assert_eq!(owner.update(true, false, ctx), Some(Update::Inactive));
        assert!(matches!(owner.update(true, true, ctx), Some(Update::Active(_))));
        let b = owner.begin_recording(id).unwrap();
        assert_eq!(owner.finish_recording(&a, Some(("Ctrl", "B"))), Err(Error::StaleCapture));
        assert_eq!(owner.finish_recording(&a, None), Err(Error::StaleCapture));
        assert!(fake.0.borrow().ids.is_empty());
        assert!(matches!(owner.finish_recording(&b, Some(("Ctrl", "C"))), Ok(Update::Active(_))));
        let current = usize::from(FIRST_ID + 2);
        assert!(owner.message(false, HOTKEY, current, (0x43 << 16) | 2).is_some());
        assert!(owner.message(false, HOTKEY, current, (0x42 << 16) | 2).is_none());
    }

    #[cfg(all(windows, feature = "windows-action-hotkeys"))]
    #[test]
    fn link_owner_symbols_without_invoking_win32() {
        type Native = Owner<super::super::win32::ThreadHotkeys>;
        let _ = std::hint::black_box(Native::refresh as fn(&mut Native) -> _);
        let _ = std::hint::black_box(Native::pump_message as fn(&Native, &_, bool) -> _);
        let _ = std::hint::black_box(Native::shutdown as fn(&mut Native) -> _);
    }
}
