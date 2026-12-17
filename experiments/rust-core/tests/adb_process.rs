use redmi_wire_core::{adb::{Adb, AdbError, AdbSourceBackend}, control::{Backend, Controller, Profile, Setting}, Source};
use redmi_wire_core::live::LiveDevice;
use std::{path::PathBuf, process::Command, time::{Duration, Instant}};

#[test]
fn real_subprocess_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let exe = temp.path().join(format!("fake-adb{}", std::env::consts::EXE_SUFFIX));
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_adb.rs");
    let status = Command::new("rustc").arg(source).arg("-o").arg(&exe).status().unwrap();
    assert!(status.success());
    let adb = |address: &str, timeout: Duration| Adb::new(address, exe.clone(), timeout).unwrap();
    let long = Duration::from_secs(10);
    let discovered = redmi_wire_core::adb::discover(&exe,long).unwrap();
    assert_eq!(discovered.candidates.len(),3);
    assert!(discovered.candidates[0].mdns);
    assert_eq!(discovered.candidates[2].state,"advertised");
    let (reconnected, _) = LiveDevice::reconnect("192.0.2.1",exe.clone(),long).unwrap();
    assert!(reconnected.can_switch());
    let device = adb("192.0.2.1", long);
    assert_eq!(device.connect().unwrap(), "connected");
    let report = device.diagnose();
    assert_eq!(report.as_object().unwrap().len(), 9);
    assert_eq!(report["audio_pcm"]["value"], "模拟音频设备");
    assert_eq!(report["model"]["value"],"MiTV-MFFU1");
    assert_eq!(adb("192.0.2.9",long).diagnose(),report);
    assert_eq!(adb("192.0.2.10",long).diagnose()["graphics_4kui"]["value"],"");
    assert_eq!(device.profile("").unwrap(), Some(Profile::GPro2025));
    let mut controller = Controller::new(Profile::GPro2025, AdbSourceBackend::new(device, Profile::GPro2025));
    assert_eq!(controller.set(Setting::Source(Source::Dp)).unwrap().source, Some(Source::Dp));
    let mut wrong = AdbSourceBackend::new(adb("192.0.2.1", long), Profile::GPro2026);
    assert!(matches!(wrong.write(Setting::Source(Source::Dp)), Err(AdbError::Identity)));
    assert!(matches!(adb("192.0.2.3", long).connect(), Err(AdbError::Unavailable(_))));
    assert!(adb("192.0.2.4", long).connect().unwrap_err().to_string().contains("authorization denied"));
    assert!(adb("192.0.2.5", long).diagnose()["audio_pcm"]["error"].as_str().unwrap().contains("UTF-8"));
    assert!(adb("192.0.2.6", long).diagnose()["audio_pcm"]["error"].as_str().unwrap().contains("limit"));
    let start = Instant::now();
    assert!(matches!(adb("192.0.2.2", Duration::from_millis(250)).connect(), Err(AdbError::Timeout)));
    assert!(start.elapsed() < Duration::from_secs(4));
    let output = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"))
        .arg("192.0.2.1").arg("--adb").arg(&exe).output().unwrap();
    assert!(output.status.success());
    let actual: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual, report);
    let (live, live_report) = LiveDevice::connect("192.0.2.1", exe.clone(), long).unwrap();
    assert_eq!(live_report, report);
    assert!(live.can_switch());
    assert!(live.has_binding());
    assert_eq!(live.vendor_probe().unwrap()["mitv_service"]["present"],true);
    let evidence=live.picture_evidence(||true).unwrap();
    assert_eq!(evidence["profile"],"2025");
    assert_eq!(evidence["firmware"],"fixture/fingerprint");
    assert_eq!(evidence["values"]["picture_backlight"]["value"],65);
    assert_eq!(evidence["writable"],false);
    assert!(evidence.get("serial").is_none());
    assert!(live.picture_evidence(||false).is_err());
    let (changed,_)=LiveDevice::connect("192.0.2.11",exe.clone(),long).unwrap();
    assert!(changed.picture_evidence(||true).unwrap_err().contains("changed during capture"));
    let (unbound,_) = LiveDevice::connect("192.0.2.8",exe.clone(),long).unwrap();
    assert!(!unbound.has_binding());
    assert!(!unbound.can_switch());
    assert!(unbound.switch_source(29).is_err());
    assert!(unbound.vendor_probe().is_err());
    assert!(unbound.picture_evidence(||true).is_err());
    assert_eq!(live.switch_source(29).unwrap(), 29);
    assert!(live.switch_source_guarded(29,||false).unwrap_err().contains("expired"));
    // The first guard permits identity reads, the second revokes the session
    // before any source write. The fixture rejects HDMI 1 writes, so receiving
    // SessionExpired rather than Exit establishes that the write was not sent.
    let calls=std::sync::atomic::AtomicUsize::new(0);
    let mut guarded=AdbSourceBackend::bound(adb("192.0.2.1",long),Profile::GPro2025,"fixture-device-42".into(),"fixture/fingerprint".into())
        .with_guard(move||calls.fetch_add(1,std::sync::atomic::Ordering::Relaxed)==0);
    assert!(matches!(guarded.write(Setting::Source(Source::Hdmi1)),Err(AdbError::SessionExpired)));
    assert!(live.switch_source(30).is_err());
    assert!(live.switch_source(25).is_err());
    assert!(LiveDevice::connect("192.0.2.3", exe.clone(), long).is_err());
    let invalid = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core")).arg("invalid").output().unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid IPv4"));
}
