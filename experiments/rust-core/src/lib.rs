//! Experimental Rust device-control core.
//! Python remains the reference implementation.
pub mod control;
pub mod response;
pub mod saved_rule_day;
pub mod schedule_policy;
pub mod saved_profile_library;
pub mod saved_profile_capture;
pub mod saved_profile_plan;
pub mod session;
pub mod adb;
pub mod agent_apk;
pub mod agent_install_plan;
pub mod brightness_curve;
pub mod brightness_sync;
pub mod compare_read;
pub mod edid;
pub mod local_file;
pub mod live;
pub mod simulation;
pub mod lab;
pub mod lab_store;
pub mod event_gate;
pub mod gatt;
pub mod hdr_policy;
pub mod picture;
pub const MAX_COMMAND: usize = 119;
pub const MAX_RESPONSE: usize = 512;
pub const SERVICE_UUID: &str = "7E3A0001-9B4C-4F12-A8D5-6C1E2B3A4D00";
pub const COMMAND_UUID: &str = "7E3A0002-9B4C-4F12-A8D5-6C1E2B3A4D00";
pub const RESPONSE_UUID: &str = "7E3A0003-9B4C-4F12-A8D5-6C1E2B3A4D00";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Source { Hdmi1 = 23, Hdmi2 = 24, Dp = 29, UsbC = 30 }

impl TryFrom<u8> for Source {
    type Error = EncodeError;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            23 => Ok(Self::Hdmi1), 24 => Ok(Self::Hdmi2),
            29 => Ok(Self::Dp), 30 => Ok(Self::UsbC),
            _ => Err(EncodeError::InvalidValue),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EncodeError { InvalidValue, InvalidToken, TooLong }

pub enum Command<'a> {
    Auth(&'a str), State, Source(Source), Volume(u8), Mute, Backlight(u8), Ping,
}

pub fn encode(command: Command<'_>) -> Result<Vec<u8>, EncodeError> {
    use Command::*;
    let line = match command {
        Auth(token) if !token.is_empty() && !token.bytes().any(|b| b < 32 || b == 127) =>
            format!("AUTH {token}\n"),
        Auth(_) => return Err(EncodeError::InvalidToken),
        State => "STATE\n".into(),
        Source(source) => format!("SOURCE {}\n", source as u8),
        Volume(value) if value <= 100 => format!("VOLUME {value}\n"),
        Backlight(value) if (1..=100).contains(&value) => format!("BACKLIGHT {value}\n"),
        Volume(_) | Backlight(_) => return Err(EncodeError::InvalidValue),
        Mute => "MUTE\n".into(),
        Ping => "PING\n".into(),
    };
    if line.len() > MAX_COMMAND { return Err(EncodeError::TooLong); }
    Ok(line.into_bytes())
}

#[derive(Debug, PartialEq, Eq)]
pub struct FrameError { pub valid_lines: Vec<Vec<u8>>, pub dropped: usize }

#[derive(Default)]
pub struct LineBuffer { pending: Vec<u8>, discarding: bool }

impl LineBuffer {
    /// Preserve valid adjacent lines even if an oversized frame was discarded.
    pub fn append(&mut self, mut fragment: &[u8]) -> Result<Vec<Vec<u8>>, FrameError> {
        let (mut lines, mut dropped) = (Vec::new(), 0);
        while !fragment.is_empty() {
            let end = fragment.iter().position(|&b| b == b'\n');
            let stop = end.unwrap_or(fragment.len());
            if !self.discarding {
                if stop > MAX_RESPONSE - self.pending.len() {
                    self.pending.clear();
                    self.discarding = true;
                    dropped += 1;
                } else {
                    self.pending.extend_from_slice(&fragment[..stop]);
                }
            }
            match end {
                None => break,
                Some(index) => {
                    if !self.discarding {
                        lines.push(std::mem::take(&mut self.pending));
                    }
                    self.discarding = false;
                    fragment = &fragment[index + 1..];
                }
            }
        }
        if dropped > 0 { Err(FrameError { valid_lines: lines, dropped }) } else { Ok(lines) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_numeric_values() {
        for v in 0..=100 {
            assert_eq!(encode(Command::Volume(v)).unwrap(), format!("VOLUME {v}\n").into_bytes());
        }
        for v in 1..=100 {
            assert_eq!(encode(Command::Backlight(v)).unwrap(), format!("BACKLIGHT {v}\n").into_bytes());
        }
        for v in 101..=255 {
            assert_eq!(encode(Command::Volume(v)), Err(EncodeError::InvalidValue));
            assert_eq!(encode(Command::Backlight(v)), Err(EncodeError::InvalidValue));
        }
        assert_eq!(encode(Command::Backlight(0)), Err(EncodeError::InvalidValue));
    }
    #[test]
    fn source_ids() {
        for id in 0..=255 {
            if [23, 24, 29, 30].contains(&id) {
                assert_eq!(encode(Command::Source(Source::try_from(id).unwrap())).unwrap(),
                           format!("SOURCE {id}\n").into_bytes());
            } else { assert!(Source::try_from(id).is_err()); }
        }
    }
    #[test]
    fn authentication() {
        assert_eq!(encode(Command::Auth(&"a".repeat(113))).unwrap().len(), 119);
        assert_eq!(encode(Command::Auth(&"a".repeat(114))), Err(EncodeError::TooLong));
        assert_eq!(encode(Command::Auth(&"中".repeat(37))).unwrap().len(), 117);
        assert_eq!(encode(Command::Auth(&"中".repeat(38))), Err(EncodeError::TooLong));
        for token in ["", "bad\n", "bad\r", "bad\0", "bad\t", "bad\x7f"] {
            assert_eq!(encode(Command::Auth(token)), Err(EncodeError::InvalidToken));
        }
    }
    #[test]
    fn simple_commands() {
        assert_eq!(encode(Command::State).unwrap(), b"STATE\n");
        assert_eq!(encode(Command::Mute).unwrap(), b"MUTE\n");
        assert_eq!(encode(Command::Ping).unwrap(), b"PING\n");
    }
    #[test]
    fn every_split() {
        let data = b"abc\ndef\n";
        for n in 0..=data.len() {
            let mut buf = LineBuffer::default();
            let mut out = buf.append(&data[..n]).unwrap();
            out.extend(buf.append(&data[n..]).unwrap());
            assert_eq!(out, vec![b"abc".to_vec(), b"def".to_vec()]);
        }
    }
    #[test]
    fn frame_boundary() {
        let mut buf = LineBuffer::default();
        let mut frame = vec![b'x'; MAX_RESPONSE];
        frame.push(b'\n');
        assert_eq!(buf.append(&frame).unwrap(), vec![vec![b'x'; MAX_RESPONSE]]);
    }
    #[test]
    fn oversized_and_adjacent() {
        let mut buf = LineBuffer::default();
        let mut input = b"good\n".to_vec();
        input.extend(vec![b'x'; 513]);
        input.extend_from_slice(b"\nnext\n");
        assert_eq!(buf.append(&input), Err(FrameError {
            valid_lines: vec![b"good".to_vec(), b"next".to_vec()], dropped: 1
        }));
    }
    #[test]
    fn discard_until_newline() {
        let mut buf = LineBuffer::default();
        assert_eq!(buf.append(&[b'x'; 513]).unwrap_err().dropped, 1);
        assert_eq!(buf.append(b"tail").unwrap(), Vec::<Vec<u8>>::new());
        assert_eq!(buf.append(b"\nnext\n").unwrap(), vec![b"next".to_vec()]);
    }
}

pub mod lan_remote;

pub mod agent_audio;
pub mod agent_read;
#[cfg(feature = "agent-client-proof")]
pub mod agent_client_proof;
#[cfg(feature = "agent-client-proof")]
pub mod agent_provider;
pub mod display_catalog;
pub mod source_switch;
pub mod shell_state;
pub mod agent_identity;
#[cfg(feature = "windows-agent-credential-source")]
pub mod windows_agent_credential_source;
pub mod ambient_light;
pub mod automation_supervisor;
pub mod agent_provision_lifecycle;
pub mod offline_overview;
pub mod agent_read_stream;
pub mod gaming;
pub mod shortcuts;
pub mod offline_update_policy;
pub mod media_key_policy;
pub mod connection_controller;
pub mod desktop_agent_dashboard;
pub mod preferences_policy;
pub mod preferences_store;
pub mod offline_control;
pub mod audio_workflow;
pub mod agent_trusted_session;
#[cfg(feature = "windows-display-inventory")]
pub mod windows_display_inventory;
pub mod fixture_session;
pub mod agent_control_request;
#[cfg(feature = "offline-agent-replay")]
pub mod offline_agent_replay;
#[cfg(feature = "fixture-command-roundtrip")]
pub mod fixture_command_roundtrip;
pub mod agent_deadline_channel;
pub mod windows_builtin_brightness;

#[cfg(any(test, feature = "windows-action-hotkeys"))]
pub mod windows_action_hotkeys;
