//! Standard ADB process transport. No shell interpolation or automatic retries.
use crate::control::{Backend, Profile, Setting, State};
use crate::Source;
use serde_json::{json, Value};
use serde::Serialize;
use std::collections::BTreeMap;
use std::{fmt, io::{Read, Seek, SeekFrom}, net::Ipv4Addr, path::{Path, PathBuf},
          process::{Command, Stdio}, thread, time::{Duration, Instant}};

const MAX_OUTPUT: u64 = 2 * 1024 * 1024;

#[derive(Debug)]
pub enum AdbError {
    Address, Io(std::io::Error), Timeout, OutputLimit, InvalidUtf8,
    Exit { code: Option<i32>, detail: String }, Unavailable(String),
    Identity, SessionExpired, Unsupported, InvalidSource, CommandRejected(String),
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
            Self::SessionExpired => f.write_str("ADB session expired; reconnect"),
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

// A Windows process handle signals immediately on exit. Keep a bounded
// timeout slice for output-size checks while avoiding periodic 10 ms wakeups.
#[cfg(windows)]
fn wait_slice(child: &std::process::Child, remaining: Duration) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT}, System::Threading::WaitForSingleObject};
    let millis=remaining.as_millis().min(50) as u32;
    match unsafe { WaitForSingleObject(child.as_raw_handle(), millis.max(1)) } {
        WAIT_OBJECT_0 | WAIT_TIMEOUT => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}
#[cfg(not(windows))]
fn wait_slice(_child: &std::process::Child, remaining: Duration) -> std::io::Result<()> {
    thread::sleep(remaining.min(Duration::from_millis(10)));
    Ok(())
}
fn run(executable: &Path, args: &[&str], timeout: Duration) -> Result<String, AdbError> {
    // Temporary files avoid pipe deadlock when adb starts a persistent server.
    let out = tempfile::tempfile()?;
    let err = tempfile::tempfile()?;
    let mut command = Command::new(executable);
    command.args(args).stdin(Stdio::null())
        .stdout(Stdio::from(out.try_clone()?)).stderr(Stdio::from(err.try_clone()?));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let start = Instant::now();
    let status = loop {
        let status = child.try_wait();
        match status {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => {
                match (out.metadata(), err.metadata()) {
                    (Ok(a), Ok(b)) if a.len() <= MAX_OUTPUT && b.len() <= MAX_OUTPUT => {
                        if let Err(e)=wait_slice(&child,timeout.saturating_sub(start.elapsed())) {
                            let _=child.kill();let _=child.wait();return Err(e.into());
                        }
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

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Candidate {
    pub address: String,
    pub state: String,
    pub model: Option<String>,
    pub mdns: bool,
}
#[derive(Debug, Serialize)]
pub struct Discovery {
    pub candidates: Vec<Candidate>,
    pub warning: Option<String>,
}
const MAX_CANDIDATES: usize = 128;
fn endpoint(raw: &str) -> Option<String> {
    // Do not treat USB serials or bare IPv4 strings as connected TCP devices.
    raw.contains(':').then(|| normalize_address(raw).ok()).flatten()
}
fn parse_candidates(devices: &str, mdns: &str) -> Vec<Candidate> {
    let mut out = BTreeMap::<String, Candidate>::new();
    for line in devices.lines() {
        let mut parts = line.split_whitespace();
        let Some(address) = parts.next().and_then(endpoint) else { continue };
        let Some(state) = parts.next() else { continue };
        let state = match state { "device" | "offline" | "unauthorized" => state, _ => "unknown" };
        let model = parts.find_map(|p| p.strip_prefix("model:")).filter(|v| v.len() <= 128 && !v.chars().any(char::is_control)).map(str::to_owned);
        if let Some(old) = out.get_mut(&address) {
            if old.state != state || old.model != model { old.state = "unknown".into(); old.model = None; }
        } else if out.len() < MAX_CANDIDATES {
            out.insert(address.clone(), Candidate {address,state:state.into(),model,mdns:false});
        }
    }
    for line in mdns.lines() {
        let parts: Vec<_> = line.split_whitespace().take(4).collect();
        if parts.len() != 3 || !matches!(parts[1].trim_end_matches('.'), "_adb._tcp" | "_adb-tls-connect._tcp") { continue; }
        let Some(address) = endpoint(parts[2]) else { continue };
        if let Some(c) = out.get_mut(&address) { c.mdns = true; }
        else if out.len() < MAX_CANDIDATES { out.insert(address.clone(), Candidate {address,state:"advertised".into(),model:None,mdns:true}); }
    }
    out.into_values().collect()
}
/// Only inspect existing ADB entries and advertised mDNS services.
/// Never pair, scan a subnet, or issue an explicit connect to discovered addresses.
pub fn discover(executable: &Path, timeout: Duration) -> Result<Discovery, AdbError> {
    let devices = run(executable, &["devices","-l"], timeout)?;
    let (mdns, warning) = match run(executable, &["mdns","services"], timeout) {
        Ok(value) => (value,None),
        Err(e) => (String::new(),Some(format!("mDNS unavailable: {e}"))),
    };
    Ok(Discovery {candidates:parse_candidates(&devices,&mdns),warning})
}

/// Retry only a user-initiated, read-only connection handshake.
/// Unauthorized/unknown errors never retry; no command writes are accepted.
fn retry_connect(mut connect: impl FnMut() -> Result<String, AdbError>, mut pause: impl FnMut(Duration)) -> Result<String, AdbError> {
    for attempt in 0..3 {
        match connect() {
            Ok(value) => return Ok(value),
            Err(e) => {
                let retry = matches!(&e, AdbError::Timeout) || matches!(&e, AdbError::Unavailable(state) if state == "offline");
                if !retry || attempt == 2 { return Err(e); }
                pause(Duration::from_millis(250 * (1 << attempt)));
            }
        }
    }
    unreachable!()
}

// Fixed settings-provider observations, not MTK register addresses or ranges.
const PICTURE_KEYS:[&str;11]=[
    "picture_backlight","xiaomi_picture_backlight","picture_brightness","picture_contrast",
    "picture_saturation","picture_sharpness","picture_hue","picture_red_gain",
    "picture_green_gain","picture_blue_gain","picture_content_adaptive",
];
const SOURCE_KEY:&str="mitv.tvplayer.hdmi.last.source";
const MODE_KEY:&str="picture_mode";
fn cache_value(s:&str)->Value{
    if s=="null"||s.is_empty(){return json!({"status":"missing","value":null})}
    if s.len()<=12&&s.parse::<i32>().is_ok(){
        return json!({"status":"present","value":s.parse::<i32>().unwrap()})
    }
    json!({"status":"invalid","value":null})
}
fn parse_picture_cache(output:&str)->Result<Value,AdbError>{
    let lines:Vec<_>=output.lines().collect();
    if lines.len()!=PICTURE_KEYS.len()+6||lines.first()!=Some(&"RMS-PICTURE-1")||
        lines.last()!=Some(&"RMS-PICTURE-END")||lines.iter().any(|s|s.len()>128||s.chars().any(char::is_control)){
        return Err(AdbError::CommandRejected("Invalid picture cache response".into()))
    }
    let end=3+PICTURE_KEYS.len();
    if lines[1]!=lines[end]||lines[2]!=lines[end+1]{
        return Err(AdbError::CommandRejected("Recorded source or picture mode changed during capture".into()))
    }
    let source=cache_value(lines[1]);let mode=cache_value(lines[2]);
    let context=if source["status"]=="present"&&mode["status"]=="present"{"stable_cache"}else{"unknown"};
    let values:serde_json::Map<String,Value>=PICTURE_KEYS.iter().zip(&lines[3..end])
        .map(|(key,value)|(key.to_string(),cache_value(value))).collect();
    let present=values.values().filter(|v|v["status"]=="present").count();
    let invalid=values.values().filter(|v|v["status"]=="invalid").count();
    Ok(json!({"schema":1,"evidence":"android_global_cache","context":context,
        "source":source,"pictureMode":mode,"values":values,"presentCount":present,"invalidCount":invalid,
        "runtimeCapabilities":null,"writable":false}))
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
    pub fn reconnect(&self) -> Result<String, AdbError> { retry_connect(|| self.connect(), thread::sleep) }
    fn shell(&self, args: &[&str]) -> Result<String, AdbError> {
        let mut command = vec!["-s", &self.address, "shell"];
        command.extend_from_slice(args);
        self.run(&command)
    }
    pub fn model(&self)->Result<String,AdbError>{
        self.shell(&["getprop","ro.product.model"])
    }
    pub fn profile(&self, edid: &str) -> Result<Option<Profile>, AdbError> {
        Ok(Profile::identify(edid, &self.model()?))
    }
    /// Local-only binding evidence. A vendor property is not cryptographic identity.
    pub fn serial(&self) -> Result<String, AdbError> {
        let serial = self.shell(&["getprop","ro.serialno"])?;
        let lower = serial.to_ascii_lowercase();
        if serial.len()<4 || serial.len()>128 || !serial.bytes().all(|b|b.is_ascii_alphanumeric() || b==b'-' || b==b'_')
            || ["unknown","null","none","0123456789","1234567890","123456789abcdef","android"].contains(&lower.as_str())
            || serial.bytes().all(|b|b==serial.as_bytes()[0]) {
            return Err(AdbError::Identity)
        }
        Ok(serial)
    }
    pub fn vendor_probe(&self) -> Value {
        // Package presence and properties only, no app launch or helper deployment.
        let queries:[(&str,&[&str]);3]=[
            ("hardware",&["getprop","ro.hardware"]),
            ("board",&["getprop","ro.board.platform"]),
            ("mitv_service",&["pm","path","mitv.service"]),
        ];
        Value::Object(queries.into_iter().map(|(key,args)|{
            (key.into(),match self.shell(args){
                Ok(value) if key=="mitv_service"=>json!({"present":value.lines().any(|line|line.starts_with("package:") && line.len()>8)}),
                Ok(value)=>json!({"value":value}),
                Err(_)=>json!({"error":"Read unavailable"}),
            })
        }).collect())
    }
    /// One bounded, read-only shell invocation using only constant setting names.
    /// Cache context is checked twice; equality does not prove real active mode.
    pub fn picture_cache(&self)->Result<Value,AdbError>{
        let mut query=String::from("printf 'RMS-PICTURE-1\\n'");
        for key in [SOURCE_KEY,MODE_KEY].into_iter().chain(PICTURE_KEYS).chain([SOURCE_KEY,MODE_KEY]){
            query.push_str(" && settings get global ");query.push_str(key);
        }
        query.push_str(" && printf 'RMS-PICTURE-END\\n'");
        parse_picture_cache(&self.shell(&[&query])?)
    }
    pub fn fingerprint(&self) -> Result<String, AdbError> {
        self.shell(&["getprop", "ro.build.fingerprint"])
    }
    fn diagnostic_properties(&self) -> Option<[String;4]> {
        const QUERY:&str="printf 'RMS-PROPS-1\\n'; getprop ro.product.model && getprop ro.build.fingerprint && getprop ro.build.version.release && getprop ro.feature.graphics_4kui && printf 'RMS-END\\n'";
        let output=self.shell(&[QUERY]).ok()?;
        let lines:Vec<_>=output.lines().collect();
        if lines.len()!=6||lines[0]!="RMS-PROPS-1"||lines[5]!="RMS-END"||
            lines[1..5].iter().any(|v|v.len()>1024||v.chars().any(char::is_control)){
            return None
        }
        Some(std::array::from_fn(|i|lines[i+1].to_owned()))
    }
    pub fn diagnose(&self) -> Value {
        let properties=self.diagnostic_properties();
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
            let batch_index=match key{
                "model"=>Some(0),"fingerprint"=>Some(1),"android"=>Some(2),"graphics_4kui"=>Some(3),_=>None,
            };
            if let Some(value)=batch_index.and_then(|i|properties.as_ref().map(|p|&p[i])){
                return (key.to_owned(),json!({"value":value}));
            }
            (key.to_owned(), match self.shell(cmd) {
                Ok(value) => json!({"value":value}),
                Err(error) => json!({"error":error.to_string()}),
            })
        }).collect())
    }
}

/// Source-only backend. Last-source settings do not establish visual success.
/// Android family identification permits only the existing common inputs.
/// It never authorizes generation-specific settings or USB-C.
pub struct AdbSourceBackend {
    adb: Adb, profile: Profile, binding: Option<(String,String)>,
    guard: Option<Box<dyn Fn()->bool + Send + Sync>>,
}

impl AdbSourceBackend {
    pub fn new(adb: Adb, profile: Profile) -> Self { Self { adb, profile, binding:None, guard:None } }
    pub fn bound(adb:Adb,profile:Profile,serial:String,fingerprint:String)->Self{
        Self{adb,profile,binding:Some((serial,fingerprint)),guard:None}
    }
    /// A host lifecycle guard is checked before and after identity reads and
    /// each control subprocess. It does not undo an already transmitted write.
    pub fn with_guard(mut self, guard:impl Fn()->bool+Send+Sync+'static)->Self{
        self.guard=Some(Box::new(guard));self
    }
    fn check_guard(&self)->Result<(),AdbError>{
        if self.guard.as_ref().is_some_and(|g|!g()){Err(AdbError::SessionExpired)}else{Ok(())}
    }
    fn check_identity(&self) -> Result<(), AdbError> {
        self.check_guard()?;
        if self.adb.profile("")? != Some(self.profile) { return Err(AdbError::Identity); }
        if let Some((serial,fingerprint))=&self.binding {
            if self.adb.serial()? != *serial || self.adb.fingerprint()? != *fingerprint {return Err(AdbError::Identity);}
        }
        self.check_guard()
    }
}

impl Backend for AdbSourceBackend {
    type Error = AdbError;
    fn read_state(&mut self) -> Result<State, AdbError> {
        self.check_identity()?;
        let raw = self.adb.shell(&["settings", "get", "global", "mitv.tvplayer.hdmi.last.source"])?;
        self.check_guard()?;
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
        self.check_guard()?;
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
    fn picture_cache_is_bounded_read_only_and_context_checked(){
        let fixture=["RMS-PICTURE-1","29","14","65","66","50","51","52","53","null","-5","0","bad","1","29","14","RMS-PICTURE-END"].join("\n");
        let report=parse_picture_cache(&fixture).unwrap();
        assert_eq!(report["context"],"stable_cache");
        assert_eq!(report["values"]["picture_backlight"]["value"],65);
        assert_eq!(report["values"]["xiaomi_picture_backlight"]["value"],66);
        assert_eq!(report["values"]["picture_hue"]["status"],"missing");
        assert_eq!(report["values"]["picture_red_gain"]["value"],-5);
        assert_eq!(report["values"]["picture_blue_gain"]["status"],"invalid");
        assert_eq!(report["writable"],false);
        assert!(report["runtimeCapabilities"].is_null());
        assert!(parse_picture_cache(&fixture.replace("\n29\n14\nRMS-PICTURE-END","\n23\n14\nRMS-PICTURE-END")).is_err());
        assert!(parse_picture_cache(&format!("{fixture}\nextra")).is_err());
        assert!(parse_picture_cache(&fixture.replace("\n65\n","\n65\n66\n")).is_err());
        assert_eq!(parse_picture_cache(&fixture.replace("\n29\n14\n","\nnull\n14\n")).unwrap()["context"],"unknown");
    }
    #[test]
    fn discovery_filters_and_merges() {
        let d = parse_candidates("List of devices attached\n192.0.2.1:5555 device model:MiTV-MFFU1 transport_id:1\n192.0.2.2:5555 unauthorized\nusb123 device model:phone\n192.0.2.3:5555 offline\n192.0.2.3:5555 device",
            "List of discovered mdns services\nname _adb._tcp. 192.0.2.1:5555\nname2 _adb-tls-connect._tcp 192.0.2.4:37777\npair _adb-tls-pairing._tcp 192.0.2.5:5555\nbad _adb._tcp 192.0.2.999:5555");
        assert_eq!(d.len(),4);
        assert_eq!(d[0].model.as_deref(),Some("MiTV-MFFU1"));assert!(d[0].mdns);
        assert_eq!(d[1].state,"unauthorized");assert_eq!(d[2].state,"unknown");assert_eq!(d[3].state,"advertised");
        let many=(1..=200).map(|i|format!("192.0.2.{i}:5555 device")).collect::<Vec<_>>().join("\n");
        assert_eq!(parse_candidates(&many,"").len(),MAX_CANDIDATES);
    }
    #[test]
    fn bounded_reconnect_no_auth_retry() {
        let mut calls=0;
        let mut pauses=Vec::new();
        let result=retry_connect(||{calls+=1;if calls<3{Err(AdbError::Unavailable("offline".into()))}else{Ok("connected".into())}},|d|pauses.push(d));
        assert_eq!(result.unwrap(),"connected");assert_eq!(calls,3);
        assert_eq!(pauses,[Duration::from_millis(250),Duration::from_millis(500)]);
        calls=0;
        assert!(retry_connect(||{calls+=1;Err(AdbError::Unavailable("unauthorized".into()))},|_|panic!("must not retry")).is_err());
        assert_eq!(calls,1);
        calls=0;
        assert!(retry_connect(||{calls+=1;Err(AdbError::Timeout)},|_|{}).is_err());assert_eq!(calls,3);
    }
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
