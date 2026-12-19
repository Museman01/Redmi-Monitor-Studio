//! Fixed argv adapter for a separately verified, isolated ADB subprocess
//! supervisor. This module does not open files, sockets or processes itself.

use super::{AuthorizedRoute, InstallDriver, InstallMode, InstallRequest, Installed, ToolReport, ToolStatus};
use std::ffi::OsString;
use std::num::NonZeroU16;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

const STAGED_APK_NAME: &str = "agent-v2.apk";
const MAX_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_CAPTURE: usize = 8192;

/// Selected local native executable and its approved artifact digest. The
/// supervisor must verify the image about to execute and its loader/dependency
/// environment; constructing this value performs no verification or I/O.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdbArtifact {
    executable: PathBuf,
    sha256: [u8; 32],
}

impl AdbArtifact {
    pub fn from_approved_path(executable: PathBuf, sha256: [u8; 32]) -> Option<Self> {
        if !executable.is_absolute()
            || !crate::local_file::is_explicit_local_path(executable.as_os_str())
            || executable.components().any(|part| matches!(part, Component::ParentDir))
        {
            return None;
        }
        let name = executable.file_name()?.to_str()?;
        #[cfg(windows)]
        if !name.eq_ignore_ascii_case("adb.exe") { return None; }
        #[cfg(not(windows))]
        if name != "adb" { return None; }
        Some(Self { executable, sha256 })
    }

    pub fn executable(&self) -> &Path {
        &self.executable
    }

    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }
}

/// A host-verified binding. A trusted supervisor must fail closed when it
/// cannot hold image, daemon-generation, selection and staging integrity
/// across the command. An ordinary shared daemon is not this capability.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Binding {
    pub artifact: AdbArtifact,
    pub route: AuthorizedRoute,
    pub installed: Installed,
    pub isolated_server_port: NonZeroU16,
}

/// An exclusive app-owned daemon and transport reservation. Acquire must
/// revalidate the current owner, route and installed baseline and prove the
/// daemon/client match. The reservation must ensure this cannot turn into a
/// different daemon or selected device while the process runs, and prevent
/// auto-start/replacement or other unauthorized ADB server side effects.
pub trait Supervisor {
    type Lease<'a>: InstallLease where Self: 'a;

    fn acquire(&mut self, requested: &Binding) -> Option<Self::Lease<'_>>;
}

pub trait InstallLease {
    fn verified_binding(&self) -> &Binding;

    /// Run exactly once without a shell, inherited ADB routing/loader
    /// overrides, or fallback. Stage the supplied bytes as the fixed file
    /// leaf in a private local working directory, hold that exact file
    /// immutable through ADB's open/read, and remove it after completion.
    /// The process must use the verified image, not reopen an untrusted
    /// substitute. Bound both output streams and the execution lifetime;
    /// timeout/capture overflow must terminate and supervise cleanup.
    fn stage_and_run(self, request: ProcessRequest<'_>) -> Capture;
}

pub struct ProcessRequest<'a> {
    args: Vec<OsString>,
    apk: &'a [u8],
    timeout: Duration,
    max_output: usize,
}

impl ProcessRequest<'_> {
    pub fn argv(&self) -> &[OsString] { &self.args }
    pub fn bytes(&self) -> &[u8] { self.apk }
    pub fn staged_leaf(&self) -> &'static str { STAGED_APK_NAME }
    pub fn timeout(&self) -> Duration { self.timeout }
    pub fn max_output(&self) -> usize { self.max_output }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum End {
    Exited(i32),
    Timeout,
    OutputLimit,
    NotStarted,
    RouteLost,
    Interrupted,
}

pub struct Capture {
    pub end: End,
    pub stdout: Vec<u8>,
    /// Count of stderr bytes, not its potentially sensitive contents.
    pub stderr_bytes: usize,
}

pub struct AdbInstallAdapter<'a, S> {
    supervisor: &'a mut S,
    artifact: AdbArtifact,
    isolated_server_port: NonZeroU16,
    timeout: Duration,
    used: bool,
}

impl<'a, S> AdbInstallAdapter<'a, S> {
    pub fn new(
        supervisor: &'a mut S,
        artifact: AdbArtifact,
        isolated_server_port: NonZeroU16,
        timeout: Duration,
    ) -> Option<Self> {
        // Never select the conventional shared/default daemon by accident.
        if isolated_server_port.get() == 5037 || timeout.is_zero() || timeout > MAX_TIMEOUT {
            return None;
        }
        Some(Self { supervisor, artifact, isolated_server_port, timeout, used: false })
    }
}

fn unknown() -> ToolReport { ToolReport { status: ToolStatus::Unknown, stdout: Vec::new() } }

impl<S: Supervisor> InstallDriver for AdbInstallAdapter<'_, S> {
    fn install_once(&mut self, request: InstallRequest<'_>, max_output: usize) -> ToolReport {
        if self.used {
            return unknown();
        }
        self.used = true;
        if max_output == 0 || max_output > MAX_CAPTURE {
            return unknown();
        }
        let wanted = Binding {
            artifact: self.artifact.clone(),
            route: request.route().clone(),
            installed: request.installed(),
            isolated_server_port: self.isolated_server_port,
        };
        let Some(lease) = self.supervisor.acquire(&wanted) else { return unknown() };
        if lease.verified_binding() != &wanted {
            return unknown();
        }
        let mut args = vec![
            OsString::from("-H"), OsString::from("127.0.0.1"),
            OsString::from("-P"), OsString::from(wanted.isolated_server_port.to_string()),
            OsString::from("-t"), OsString::from(wanted.route.transport_id.to_string()),
            OsString::from("install"), OsString::from("--streaming"),
        ];
        if request.mode() == InstallMode::Upgrade {
            args.push(OsString::from("-r"));
        }
        args.push(OsString::from(STAGED_APK_NAME));

        let capture = lease.stage_and_run(ProcessRequest {
            args, apk: request.apk(), timeout: self.timeout, max_output,
        });
        if capture.stdout.len().saturating_add(capture.stderr_bytes) > max_output {
            return unknown();
        }
        match capture.end {
            End::Exited(0) if capture.stderr_bytes == 0 => {
                // Forward only the known normal report, never arbitrary tool text.
                match capture.stdout.as_slice() {
                    b"Success\n" | b"Success\r\n" |
                    b"Performing Streamed Install\nSuccess\n" |
                    b"Performing Streamed Install\r\nSuccess\r\n" => {
                        ToolReport { status: ToolStatus::Success, stdout: capture.stdout }
                    }
                    _ => unknown(),
                }
            }
            End::Exited(code) if code != 0 => ToolReport { status: ToolStatus::Failed, stdout: Vec::new() },
            _ => unknown(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_identity::{AgentDeviceId, DeviceScope, Endpoint};
    use std::num::NonZeroU32;

    fn artifact() -> AdbArtifact {
        #[cfg(windows)]
        let path = PathBuf::from(r"C:\fixture\sdk\adb.exe");
        #[cfg(not(windows))]
        let path = PathBuf::from("/fixture/sdk/adb");
        AdbArtifact::from_approved_path(path, [7; 32]).unwrap()
    }

    fn route() -> AuthorizedRoute {
        AuthorizedRoute {
            scope: DeviceScope {
                endpoint: Endpoint::new("fixture.invalid", 45800).unwrap(),
                device_id: AgentDeviceId::new("0123456789abcdef0123456789abcdef").unwrap(),
            },
            generation: 71,
            transport_id: NonZeroU32::new(8).unwrap(),
        }
    }

    struct Fake {
        acquisitions: usize,
        runs: usize,
        refuse: bool,
        stale: bool,
        argv: Vec<OsString>,
        end: End,
        output: Vec<u8>,
        stderr_bytes: usize,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self {
                acquisitions: 0, runs: 0, refuse: false, stale: false, argv: Vec::new(),
                end: End::Exited(0), output: b"Success\n".to_vec(), stderr_bytes: 0,
            }
        }
    }

    struct Lease<'a>(&'a mut Fake, Binding);

    impl InstallLease for Lease<'_> {
        fn verified_binding(&self) -> &Binding { &self.1 }
        fn stage_and_run(self, request: ProcessRequest<'_>) -> Capture {
            self.0.runs += 1;
            assert_eq!(request.bytes(), b"fake APK bytes");
            assert_eq!(request.staged_leaf(), STAGED_APK_NAME);
            assert_eq!(request.timeout(), STEADY);
            assert_eq!(request.max_output(), MAX_CAPTURE);
            self.0.argv = request.argv().to_vec();
            Capture {
                end: self.0.end, stdout: std::mem::take(&mut self.0.output),
                stderr_bytes: self.0.stderr_bytes,
            }
        }
    }

    impl Supervisor for Fake {
        type Lease<'a> = Lease<'a>;
        fn acquire(&mut self, requested: &Binding) -> Option<Lease<'_>> {
            self.acquisitions += 1;
            assert_eq!(requested.artifact, artifact());
            assert_eq!(requested.isolated_server_port.get(), 59031);
            assert_eq!(requested.route, route());
            if self.refuse {
                return None;
            }
            let mut observed = requested.clone();
            if self.stale {
                observed.route.generation += 1;
            }
            Some(Lease(self, observed))
        }
    }

    const STEADY: Duration = Duration::from_secs(8);

    fn adapter(fake: &mut Fake) -> AdbInstallAdapter<'_, Fake> {
        AdbInstallAdapter::new(fake, artifact(), NonZeroU16::new(59031).unwrap(), STEADY).unwrap()
    }

    fn request(route: &AuthorizedRoute, mode: InstallMode) -> InstallRequest<'_> {
        InstallRequest {
            route, mode, installed: match mode {
                InstallMode::Fresh => Installed::Absent,
                InstallMode::Upgrade => Installed::Version(NonZeroU32::new(11).unwrap()),
            }, bytes: b"fake APK bytes",
        }
    }

    #[test]
    fn exact_private_argv_one_invocation_and_upgrade_only_has_replace_flag() {
        for mode in [InstallMode::Fresh, InstallMode::Upgrade] {
            let mut fake = Fake::default();
            let route = route();
            let mut install = adapter(&mut fake);
            let result = install.install_once(request(&route, mode), MAX_CAPTURE);
            assert_eq!(result.status, ToolStatus::Success);
            assert_eq!(install.install_once(request(&route, mode), MAX_CAPTURE).status, ToolStatus::Unknown);
            let mut expected = vec!["-H", "127.0.0.1", "-P", "59031", "-t", "8", "install", "--streaming"];
            if mode == InstallMode::Upgrade {
                expected.push("-r");
            }
            expected.push(STAGED_APK_NAME);
            assert_eq!(fake.argv, expected.into_iter().map(OsString::from).collect::<Vec<_>>());
            assert_eq!((fake.acquisitions, fake.runs), (1, 1));
        }
    }

    #[test]
    fn shared_port_relative_executable_missing_or_stale_lease_fail_closed() {
        assert!(AdbArtifact::from_approved_path(PathBuf::from("adb"), [7; 32]).is_none());
        assert!(AdbInstallAdapter::new(&mut Fake::default(), artifact(), NonZeroU16::new(5037).unwrap(), STEADY).is_none());
        for mut fake in [
            Fake { stale: true, ..Fake::default() }, Fake { refuse: true, ..Fake::default() },
        ] {
            let route = route();
            let mut install = adapter(&mut fake);
            for _ in 0..2 {
                assert_eq!(install.install_once(request(&route, InstallMode::Fresh), MAX_CAPTURE).status,
                    ToolStatus::Unknown);
            }
            assert_eq!((fake.acquisitions, fake.runs), (1, 0));
        }
    }

    #[test]
    fn terminal_errors_and_unrecognized_text_expose_no_raw_diagnostics() {
        for (end, output, stderr, status) in [
            (End::Timeout, b"Success\n".as_slice(), 0, ToolStatus::Unknown),
            (End::RouteLost, b"Success\n".as_slice(), 0, ToolStatus::Unknown),
            (End::Exited(0), b"Success\n".as_slice(), MAX_CAPTURE, ToolStatus::Unknown),
            (End::Exited(0), b"private tool details\n".as_slice(), 0, ToolStatus::Unknown),
            (End::Exited(1), b"private tool details\n".as_slice(), 0, ToolStatus::Failed),
        ] {
            let mut fake = Fake { end, output: output.to_vec(), stderr_bytes: stderr, ..Fake::default() };
            let route = route();
            let result = adapter(&mut fake).install_once(request(&route, InstallMode::Fresh), MAX_CAPTURE);
            assert_eq!(result.status, status);
            assert!(result.stdout.is_empty());
            assert_eq!(fake.runs, 1);
        }
    }
}
