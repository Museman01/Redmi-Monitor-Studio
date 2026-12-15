//! Standard ADB process transport. No shell interpolation or automatic retries.
use crate::control::{Backend, Profile, Setting, State};
use crate::Source;
use serde_json::{json, Value};
use std::{fmt, io::{Read, Seek, SeekFrom}, net::Ipv4Addr, path::{Path, PathBuf},
          process::{Command, Stdio}, thread, time::{Duration, Instant}};

const MAX_OUTPUT: u64 = 2 * 1024 * 1024;

#[derive(Debug)]
pub enum AdbError {
    Address, Io(std::io::Error), Timeout, OutputLimit, InvalidUtf8,
    Exit { code: Option<i32>, detail: String }, Unavailable(String),
    Identity, Unsupported, InvalidSource, CommandRejected(String),
}
impl From<std::io::Error> for AdbError {
    fn from(e: std::io::Error) -> Self { Self::Io(e) }
}
impl fmt::Display for AdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address => f.write_str("invalid IPv4 address or port"),
            Self::Io(e) => write!(f, "{e}"),
            Self::Timeout => f.write_str("ADB command timed out; operation outcome may be unknown"),
            Self::OutputLimit => f.write_str("ADB output exceeded limit"),
            Self::InvalidUtf8 => f.write_str("ADB output is not valid UTF-8"),
            Self::Exit { code, detail } => write!(f, "ADB exited {code:?}: {detail}"),
            Self::Unavailable(s) => write!(f, "ADB device unavailable: {s}"),
            Self::Identity => f.write_str("ADB device identity not independently verified"),
            Self::Unsupported => f.write_str("unsupported ADB operation"),
            Self::InvalidSource => f.write_str("unknown or unsupported source"),
            Self::CommandRejected(s) => write!(f, "ADB command rejected: {s}"),
        }
    }
}
impl std::error::Error for AdbError {}

pub fn normalize_address(raw: &str) -> Result<String, AdbError> {
    let raw = raw.trim();
    let (host, port) = raw.split_once(':').unwrap_or((raw, "5555"));
    let addr: Ipv4Addr = host.parse().map_err(|_| AdbError::Address)?;
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) { return Err(AdbError::Address); }
    let port: u16 = port.parse().map_err(|_| AdbError::Address)?;
    if port == 0 { return Err(AdbError::Address); }
    Ok(format!("{addr}:{port}"))
}

fn read_bounded(mut file: std::fs::File) -> Result<Vec<u8>, AdbError> {
    file.seek(SeekFrom::Start(0))?;
    let mut data = Vec::new();
    file.take(MAX_OUTPUT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_OUTPUT { Err(AdbError::OutputLimit) } else { Ok(data) }
}

fn run(executable: &Path, args: &[&str], timeout: Duration) -> Result<String, AdbError> {
    // Temporary files avoid pipe deadlock when adb starts a persistent server.
    let out = tempfile::tempfile()?;
    let err = tempfile::tempfile()?;
    let mut child = Command::new(executable).args(args).stdin(Stdio::null())
        .stdout(Stdio::from(out.try_clone()?)).stderr(Stdio::from(err.try_clone()?)).spawn()?;
    let start = Instant::now();
    let status = loop {
        let status = child.try_wait();
        match status {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => {
                match (out.metadata(), err.metadata()) {
                    (Ok(a), Ok(b)) if a.len() <= MAX_OUTPUT && b.len() <= MAX_OUTPUT => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    (Ok(_), Ok(_)) => {
                        let _ = child.kill(); let _ = child.wait();
                        return Err(AdbError::OutputLimit);
                    }
                    (Err(e), _) | (_, Err(e)) => {
                        let _ = child.kill(); let _ = child.wait();
                        return Err(e.into());
                    }
                }
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match other { Err(e) => e.into(), _ => AdbError::Timeout });
            }
        }
    };
    let stdout = read_bounded(out)?;
    let stderr = read_bounded(err)?;
    if !status.success() {
        let detail = if stderr.is_empty() { &stdout } else { &stderr };
        return Err(AdbError::Exit { code: status.code(), detail: String::from_utf8_lossy(detail).trim().to_owned() });
    }
    String::from_utf8(stdout).map(|s| s.trim().to_owned()).map_err(|_| AdbError::InvalidUtf8)
}

pub struct Adb { address: String, executable: PathBuf, timeout: Duration }

impl Adb {
    pub fn new(address: &str, executable: impl Into<PathBuf>, timeout: Duration) -> Result<Self, AdbError> {
        Ok(Self { address: normalize_address(address)?, executable: executable.into(), timeout })
    }
    fn run(&self, args: &[&str]) -> Result<String, AdbError> { run(&self.executable, args, self.timeout) }
    pub fn connect(&self) -> Result<String, AdbError> {
        let result = self.run(&["connect", &self.address])?;
        let state = self.run(&["-s", &self.address, "get-state"])?;
        if state != "device" { return Err(AdbError::Unavailable(state)); }
        Ok(result)
    }
    fn shell(&self, args: &[&str]) -> Result<String, AdbError> {
        let mut command = vec!["-s", &self.address, "shell"];
        command.extend_from_slice(args);
        self.run(&command)
    }
    pub fn profile(&self, edid: &str) -> Result<Option<Profile>, AdbError> {
        Ok(Profile::identify(edid, &self.shell(&["getprop", "ro.product.model"])?))
    }
    pub fn fingerprint(&self) -> Result<String, AdbError> {
        self.shell(&["getprop", "ro.build.fingerprint"])
    }
    pub fn diagnose(&self) -> Value {
        let commands: [(&str, &[&str]); 9] = [
            ("model", &["getprop", "ro.product.model"]),
            ("fingerprint", &["getprop", "ro.build.fingerprint"]),
            ("android", &["getprop", "ro.build.version.release"]),
            ("kernel", &["uname", "-r"]),
            ("size", &["wm", "size"]),
            ("density", &["wm", "density"]),
            ("graphics_4kui", &["getprop", "ro.feature.graphics_4kui"]),
            ("source", &["settings", "get", "global", "mitv.tvplayer.hdmi.last.source"]),
            ("audio_pcm", &["cat", "/proc/asound/pcm"]),
        ];
        Value::Object(commands.into_iter().map(|(key, cmd)| {
            (key.to_owned(), match self.shell(cmd) {
                Ok(value) => json!({"value":value}),
                Err(error) => json!({"error":error.to_string()}),
            })
        }).collect())
    }
}

/// Source-only backend. Last-source settings do not establish visual success.
/// No 2026 device writes until its independent Android model is confirmed.
pub struct AdbSourceBackend { adb: Adb, profile: Profile }

impl AdbSourceBackend {
    pub fn new(adb: Adb, profile: Profile) -> Self { Self { adb, profile } }
    fn check_identity(&self) -> Result<(), AdbError> {
        if self.adb.profile("")? != Some(self.profile) { Err(AdbError::Identity) } else { Ok(()) }
    }
}

impl Backend for AdbSourceBackend {
    type Error = AdbError;
    fn read_state(&mut self) -> Result<State, AdbError> {
        self.check_identity()?;
        let raw = self.adb.shell(&["settings", "get", "global", "mitv.tvplayer.hdmi.last.source"])?;
        let source = raw.parse::<u8>().ok().and_then(|v| Source::try_from(v).ok())
            .ok_or(AdbError::InvalidSource)?;
        Ok(State { source: Some(source), ..State::default() })
    }
    fn write(&mut self, setting: Setting) -> Result<(), AdbError> {
        let Setting::Source(source) = setting else { return Err(AdbError::Unsupported); };
        if !self.profile.supports(source) { return Err(AdbError::InvalidSource); }
        self.check_identity()?;
        let id = (source as u8).to_string();
        let output = self.adb.shell(&["am", "start", "-a", "com.xiaomi.mitv.tvplayer.EXTSRC_PLAY",
            "-n", "com.xiaomi.mitv.tvplayer/.ExternalSourceActivity", "--ei", "input", &id,
            "-f", "0x10000000"])?;
        let lower = output.to_ascii_lowercase();
        if ["error:", "exception", "permission denial"].iter().any(|s| lower.contains(*s)) {
            return Err(AdbError::CommandRejected(output));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        assert_eq!(normalize_address(" 192.0.2.1 ").unwrap(), "192.0.2.1:5555");
        assert_eq!(normalize_address("192.0.2.1:00080").unwrap(), "192.0.2.1:80");
        for s in ["localhost", "192.0.2.1:0", "192.0.2.1:65536", "192.0.2.256",
                  "192.0.2.1:5555;test", "192.0.2.1:", "192.0.2.1:+1"] {
            assert!(normalize_address(s).is_err(), "{s}");
        }
    }
}
