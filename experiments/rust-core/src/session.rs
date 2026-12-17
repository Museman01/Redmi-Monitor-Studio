//! Request/response association and fail-closed session lifecycle.
use crate::{encode, Command, EncodeError};
use crate::control::{Backend, Setting, State};
use crate::response::{decode, CommandName, DecodeError, Response};

/// Bound to one physical peripheral. Implementations must enforce timeouts,
/// strip framing, clear stale notifications on reconnect and never retry writes.
pub trait Exchange {
    type Error;
    fn exchange(&mut self, command: &[u8]) -> Result<Vec<u8>, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum SessionError<E> {
    NotAuthenticated, ResetRequired, Encode(EncodeError), Transport(E),
    Decode(DecodeError), UnexpectedReply, Rejected(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status { New, Ready, Invalid }

pub struct Session<T> { transport: T, status: Status }

impl<T: Exchange> Session<T> {
    pub fn new(transport: T) -> Self {
        Self { transport, status: Status::New }
    }

    pub fn is_ready(&self) -> bool { self.status == Status::Ready }

    fn request(&mut self, command: Command<'_>, expected: CommandName)
        -> Result<Response, SessionError<T::Error>> {
        if self.status == Status::Invalid { return Err(SessionError::ResetRequired); }
        let payload = encode(command).map_err(SessionError::Encode)?;
        let result = (|| {
            let reply = self.transport.exchange(&payload).map_err(SessionError::Transport)?;
            let r = decode(&reply).map_err(SessionError::Decode)?;
            if r.command != expected { return Err(SessionError::UnexpectedReply); }
            if !r.ok { return Err(SessionError::Rejected(r.error.unwrap_or_default())); }
            Ok(r)
        })();
        if result.is_err() { self.status = Status::Invalid; }
        result
    }

    pub fn authenticate(&mut self, token: &str) -> Result<(), SessionError<T::Error>> {
        self.request(Command::Auth(token), CommandName::Auth)?;
        self.status = Status::Ready;
        Ok(())
    }

    fn require_ready(&self) -> Result<(), SessionError<T::Error>> {
        match self.status {
            Status::Ready => Ok(()),
            Status::New => Err(SessionError::NotAuthenticated),
            Status::Invalid => Err(SessionError::ResetRequired),
        }
    }

    pub fn ping(&mut self) -> Result<(), SessionError<T::Error>> {
        self.require_ready()?;
        self.request(Command::Ping, CommandName::Ping).map(|_| ())
    }

    // Only the verified GATT change path should use this non-idempotent operation.
    pub(crate) fn toggle_mute(&mut self) -> Result<(), SessionError<T::Error>> {
        self.require_ready()?;
        self.request(Command::Mute, CommandName::Mute).map(|_| ())
    }

    /// The caller must reconnect and purge stale replies before constructing a new session.
    pub fn into_transport(self) -> T { self.transport }
}

impl<T: Exchange> Backend for Session<T> {
    type Error = SessionError<T::Error>;
    fn read_state(&mut self) -> Result<State, Self::Error> {
        self.require_ready()?;
        self.request(Command::State, CommandName::State).map(|r| r.state)
    }
    fn write(&mut self, setting: Setting) -> Result<(), Self::Error> {
        self.require_ready()?;
        let (cmd, expected) = match setting {
            Setting::Source(v) => (Command::Source(v), CommandName::Source),
            Setting::Volume(v) => (Command::Volume(v), CommandName::Volume),
            Setting::Backlight(v) => (Command::Backlight(v), CommandName::Backlight),
        };
        self.request(cmd, expected).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{Controller, Profile};
    use std::collections::VecDeque;

    struct Fake { replies: VecDeque<Result<Vec<u8>, &'static str>>, sent: Vec<Vec<u8>> }
    impl Exchange for Fake {
        type Error = &'static str;
        fn exchange(&mut self, command: &[u8]) -> Result<Vec<u8>, Self::Error> {
            self.sent.push(command.to_vec());
            self.replies.pop_front().unwrap_or(Err("no reply"))
        }
    }

    fn fake(replies: &[&str]) -> Fake {
        Fake { replies: replies.iter().map(|v| Ok(v.as_bytes().to_vec())).collect(), sent: vec![] }
    }
    const AUTH: &str = r#"{"ok":true,"cmd":"AUTH"}"#;
    const STATE20: &str = r#"{"ok":true,"cmd":"STATE","volume":20}"#;
    const STATE30: &str = r#"{"ok":true,"cmd":"STATE","volume":30}"#;
    const VOLUME: &str = r#"{"ok":true,"cmd":"VOLUME"}"#;

    #[test]
    fn requires_authentication() {
        let mut s = Session::new(fake(&[]));
        assert_eq!(s.read_state(), Err(SessionError::NotAuthenticated));
        assert!(s.into_transport().sent.is_empty());
    }
    #[test]
    fn controller_round_trip() {
        let mut s = Session::new(fake(&[AUTH, STATE20, VOLUME, STATE30, STATE30]));
        s.authenticate("test-token").unwrap();
        let mut c = Controller::new(Profile::GPro2025, s);
        assert_eq!(c.set(Setting::Volume(30)).unwrap().volume, Some(30));
        assert_eq!(c.set(Setting::Volume(30)).unwrap().volume, Some(30));
        let sent = c.into_backend().into_transport().sent;
        assert_eq!(sent, [b"AUTH test-token\n".to_vec(), b"STATE\n".to_vec(),
                         b"VOLUME 30\n".to_vec(), b"STATE\n".to_vec(), b"STATE\n".to_vec()]);
    }
    #[test]
    fn mismatch_requires_new_session() {
        let mut s = Session::new(fake(&[AUTH, VOLUME]));
        s.authenticate("token").unwrap();
        assert_eq!(s.read_state(), Err(SessionError::UnexpectedReply));
        assert!(!s.is_ready());
        assert_eq!(s.authenticate("token"), Err(SessionError::ResetRequired));
        assert_eq!(s.into_transport().sent.len(), 2);
    }
    #[test]
    fn timeout_never_replays() {
        let mut f = fake(&[AUTH]);
        f.replies.push_back(Err("timeout"));
        let mut s = Session::new(f);
        s.authenticate("token").unwrap();
        assert_eq!(s.write(Setting::Volume(30)), Err(SessionError::Transport("timeout")));
        assert_eq!(s.write(Setting::Volume(30)), Err(SessionError::ResetRequired));
        assert_eq!(s.into_transport().sent.len(), 2);
    }
    #[test]
    fn rejected_write_invalidates() {
        let mut s = Session::new(fake(&[AUTH, r#"{"ok":false,"cmd":"VOLUME","err":"not_applied"}"#]));
        s.authenticate("token").unwrap();
        assert_eq!(s.write(Setting::Volume(30)), Err(SessionError::Rejected("not_applied".into())));
        assert!(!s.is_ready());
    }
    #[test]
    fn malformed_reply_invalidates() {
        let mut s = Session::new(fake(&[AUTH, "{"]));
        s.authenticate("token").unwrap();
        assert_eq!(s.read_state(), Err(SessionError::Decode(DecodeError::Json)));
        assert!(!s.is_ready());
    }
    #[test]
    fn bad_argument_is_not_sent() {
        let mut s = Session::new(fake(&[AUTH]));
        assert_eq!(s.authenticate("bad\n"), Err(SessionError::Encode(EncodeError::InvalidToken)));
        s.authenticate("token").unwrap();
        assert_eq!(s.write(Setting::Backlight(0)), Err(SessionError::Encode(EncodeError::InvalidValue)));
        assert!(s.is_ready());
        assert_eq!(s.into_transport().sent.len(), 1);
    }
}
