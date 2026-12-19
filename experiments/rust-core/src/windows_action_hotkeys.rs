//! App-owned Win32 shortcut lifecycle. No capture, dispatch, window or message-pump creation.
//! https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey
//! https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-hotkey

use crate::shortcuts::{BindingId, Chord, ControlContext, Decision, RegistrationToken, ShortcutModel};

pub mod owner;

const FIRST_ID: u16 = 0x4000;
const LAST_ID: u16 = 0xBFFF;
const HOTKEY: u32 = 0x0312;
#[cfg(all(windows, feature = "windows-action-hotkeys"))]
const NO_REPEAT: u16 = 0x4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeChord { modifiers: u16, key: u16 }

fn native_chord(chord: &Chord) -> Option<NativeChord> {
    let mut modifiers = 0;
    for item in chord.modifier().split(" + ") {
        modifiers |= match item {
            "无" => 0, "Cmd" => 8, "Ctrl" => 2, "Option" => 1, "Shift" => 4,
            _ => return None,
        };
    }
    let key = match chord.key() {
        "+" => 0x6B, "-" => 0x6D, // VK_ADD / VK_SUBTRACT; no layout-dependent OEM guess.
        "PageUp" => 0x21, "PageDown" => 0x22,
        "←" => 0x25, "↑" => 0x26, "→" => 0x27, "↓" => 0x28,
        "F12" => return None, // Reserved for the debugger by Win32.
        s if s.len() == 1 => u16::from(s.as_bytes()[0]),
        s => 0x6F + s.strip_prefix('F')?.parse::<u16>().ok()?,
    };
    Some(NativeChord { modifiers, key })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterFailure { Conflict, Unavailable }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status { Registered, Conflict, Unavailable, Unsupported, NoIds, CleanupBlocked, Inactive }

pub trait Backend {
    fn bind(&mut self, id: u16, chord: NativeChord) -> Result<(), RegisterFailure>;
    fn unbind(&mut self, id: u16) -> bool;
}

struct Live {
    id: u16,
    chord: NativeChord,
    token: RegistrationToken,
}

pub struct Registrar<B: Backend> {
    backend: B,
    next: u16,
    live: Vec<Live>,
    active: bool,
}

impl<B: Backend> Registrar<B> {
    pub fn new(backend: B) -> Self {
        Self { backend, next: FIRST_ID, live: Vec::new(), active: false }
    }

    /// Invalidate before unbinding. A failed unbind is retained for retry and
    /// blocks all delivery and rebinding until cleanup succeeds.
    pub fn clear(&mut self, model: &mut ShortcutModel) -> bool {
        model.invalidate_registration();
        self.release()
    }

    fn release(&mut self) -> bool {
        self.active = false;
        self.live.retain(|entry| !self.backend.unbind(entry.id));
        self.live.is_empty()
    }

    pub fn replace(&mut self, model: &mut ShortcutModel) -> Vec<(BindingId, Status)> {
        self.replace_filtered(model, |_| true)
    }

    fn replace_filtered(&mut self, model: &mut ShortcutModel,
        eligible: impl Fn(crate::shortcuts::Action) -> bool,
    ) -> Vec<(BindingId, Status)> {
        let cleaned = self.clear(model);
        let mut statuses = Vec::new();
        for candidate in model.begin_registration() {
            let status = if !cleaned {
                Status::CleanupBlocked
            } else if !eligible(candidate.binding.action) {
                Status::Inactive
            } else if let Some(chord) = candidate.binding.chord.as_ref().and_then(native_chord) {
                if self.next > LAST_ID {
                    Status::NoIds
                } else {
                    let id = self.next;
                    self.next += 1; // Never reuse an ID; queued messages may outlive a binding.
                    match self.backend.bind(id, chord) {
                        Ok(()) => {
                            self.live.push(Live { id, chord, token: candidate.token.clone() });
                            Status::Registered
                        }
                        Err(RegisterFailure::Conflict) => Status::Conflict,
                        Err(RegisterFailure::Unavailable) => Status::Unavailable,
                    }
                }
            } else {
                Status::Unsupported
            };
            let _ = model.finish_registration(&candidate.token, status == Status::Registered);
            statuses.push((candidate.binding.id, status));
        }
        self.active = cleaned;
        statuses
    }

    /// Consume only app-owned thread messages routed directly by the owner pump.
    /// The unchanged core planner checks recording, readiness and action mapping.
    pub fn intent(&self, model: &ShortcutModel, message: u32, id: usize, payload: isize,
        context: ControlContext) -> Option<Decision>
    {
        if message != HOTKEY || !self.active { return None; }
        let bits = u32::try_from(payload).ok()?;
        let entry = self.live.iter().find(|row| usize::from(row.id) == id)?;
        if bits != (u32::from(entry.chord.key) << 16) | u32::from(entry.chord.modifiers) {
            return None;
        }
        model.plan_activation(&entry.token, context).ok()
    }
}

impl<B: Backend> Drop for Registrar<B> {
    fn drop(&mut self) { let _ = self.release(); }
}

#[cfg(all(windows, feature = "windows-action-hotkeys"))]
pub mod win32 {
    use super::{Backend, NativeChord, RegisterFailure, FIRST_ID, LAST_ID, NO_REPEAT};
    use std::collections::BTreeSet;
    use std::{marker::PhantomData, rc::Rc};
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_HOTKEY_ALREADY_REGISTERED};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};

    /// Same-thread Win32 registration. Create only on an app-owned thread with
    /// a message pump and an exclusively reserved ID range 0x4000..=0xBFFF.
    /// This is separate from the Desktop shell's preexisting Tauri window shortcut.
    pub struct ThreadHotkeys(BTreeSet<u16>, PhantomData<Rc<()>>);

    impl ThreadHotkeys {
        /// # Safety
        /// Caller owns the thread's message pump and reserved IDs exclusively
        /// until thread exit. Create at most one registrar for the thread's
        /// lifetime. Explicitly clear and retry failed cleanup before shutdown.
        pub unsafe fn for_reserved_thread() -> Self { Self(BTreeSet::new(), PhantomData) }
    }

    impl Backend for ThreadHotkeys {
        fn bind(&mut self, id: u16, chord: NativeChord) -> Result<(), RegisterFailure> {
            if !(FIRST_ID..=LAST_ID).contains(&id) || self.0.contains(&id) {
                return Err(RegisterFailure::Unavailable);
            }
            if unsafe { RegisterHotKey(std::ptr::null_mut(), i32::from(id), u32::from(chord.modifiers | NO_REPEAT), u32::from(chord.key)) } != 0 {
                self.0.insert(id);
                return Ok(());
            }
            Err(if unsafe { GetLastError() } == ERROR_HOTKEY_ALREADY_REGISTERED {
                RegisterFailure::Conflict
            } else {
                RegisterFailure::Unavailable
            })
        }

        fn unbind(&mut self, id: u16) -> bool {
            if !self.0.contains(&id) { return true; }
            if unsafe { UnregisterHotKey(std::ptr::null_mut(), i32::from(id)) } == 0 {
                return false;
            }
            self.0.remove(&id);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{Action, Binding, CommandIntent};
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        live: BTreeMap<u16, NativeChord>,
        conflict: bool,
        refuse_cleanup: bool,
    }

    impl Backend for Fake {
        fn bind(&mut self, id: u16, chord: NativeChord) -> Result<(), RegisterFailure> {
            if self.conflict { return Err(RegisterFailure::Conflict); }
            assert_eq!(self.live.insert(id, chord), None);
            Ok(())
        }
        fn unbind(&mut self, id: u16) -> bool {
            if self.refuse_cleanup { return false; }
            self.live.remove(&id).is_some()
        }
    }

    fn model(key: &str) -> (ShortcutModel, BindingId) {
        let mut model = ShortcutModel::default();
        let id = BindingId::parse("12345678-1234-1234-1234-000000000001").unwrap();
        model.add(Binding { id, action: Action::LocalDimmingCycle,
            chord: Some(Chord::parse("Ctrl + Alt", key).unwrap()) }).unwrap();
        (model, id)
    }

    #[test]
    fn exact_native_edges_plan_only_and_obey_shortcut_policy() {
        let (mut model, id) = model("F2");
        let mut hooks = Registrar::new(Fake::default());
        assert_eq!(hooks.replace(&mut model), [(id, Status::Registered)]);
        let context = ControlContext {
            can_control: true, local_dimming_supported: true, dimming: Some(2),
            ..Default::default()
        };
        let payload = (0x71 << 16) | 3;
        let message = |hooks: &Registrar<Fake>, model: &ShortcutModel, id, bits, ctx| {
            hooks.intent(model, HOTKEY, id, bits, ctx).map(|d| d.intent())
        };
        let native_id = usize::from(FIRST_ID);
        assert_eq!(message(&hooks, &model, native_id, payload, context), Some(CommandIntent::LocalDimming(3)));
        assert_eq!(message(&hooks, &model, native_id + 1, payload, context), None);
        assert_eq!(message(&hooks, &model, native_id, payload ^ 1, context), None);
        assert_eq!(message(&hooks, &model, native_id, payload, ControlContext::default()), None);
        model.set_editor_focused(true);
        let token = model.begin_capture(id).unwrap();
        assert_eq!(message(&hooks, &model, native_id, payload, context), None);
        model.cancel_capture(&token).unwrap();
        hooks.backend.refuse_cleanup = true;
        assert_eq!(hooks.replace(&mut model), [(id, Status::CleanupBlocked)]);
        assert_eq!(message(&hooks, &model, native_id, payload, context), None);
        hooks.backend.refuse_cleanup = false;
        assert_eq!(hooks.replace(&mut model), [(id, Status::Registered)]);
        assert_eq!(message(&hooks, &model, native_id, payload, context), None);
        assert_eq!(message(&hooks, &model, native_id + 1, payload, context), Some(CommandIntent::LocalDimming(3)));
        assert!(hooks.clear(&mut model));
        assert!(hooks.backend.live.is_empty());
    }

    #[test]
    fn conflict_reserved_key_and_exhaustion_never_activate() {
        let (mut reserved, id) = model("F12");
        let mut hooks = Registrar::new(Fake { conflict: true, ..Default::default() });
        assert_eq!(hooks.replace(&mut reserved), [(id, Status::Unsupported)]);
        let (mut valid, _) = model("A");
        assert_eq!(hooks.replace(&mut valid), [(id, Status::Conflict)]);
        assert!(hooks.backend.live.is_empty());
        hooks.next = LAST_ID + 1;
        assert_eq!(hooks.replace(&mut valid), [(id, Status::NoIds)]);
    }
}
