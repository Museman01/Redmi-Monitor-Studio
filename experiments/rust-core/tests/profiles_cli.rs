use std::{fs, path::Path, process::{Command, Output, Stdio}};

const SETTINGS: &str = r#"{"pictureMode":0,"lightSensor":false,"backlight":null,"brightness":31,"contrast":40,"saturation":50,"hue":50,"sharpness":99,"colorTemp":0,"localDimming":2,"dynamicDefinition":3,"responseTime":1,"colorSpace":7}"#;

fn profile(id: &str, settings: &str) -> String {
    format!(r#"{{"id":{id:?},"name":"SYNTHETIC-PRIVATE","updatedAt":0,"settings":{settings},"extension":"omit"}}"#)
}

fn library(profiles: &[String]) -> String {
    format!(r#"{{"profiles":[{}],"rules":[{{"id":"r","profileID":"  甲  ","window":{{"startMinute":120,"endMinute":130}},"enabled":true}}],"applicationIncomplete":false,"activeDeviceIdentity":"DO-NOT-EXPORT"}}"#, profiles.join(","))
}

fn command(source: &Path, id: &str, destination: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    cmd.args(["profiles", "--file"]).arg(source).args(["export", "--", id]).arg(destination);
    cmd
}

fn assert_failed(result: Output) {
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
}

#[test]
fn exports_only_approved_settings_and_preserves_exact_values() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("library.json");
    let output = dir.path().join("out.json");
    let big = "9".repeat(4300);
    let extra = format!(r#""hdrToneMapping":{big},"rgbGains":{{"red":-0,"green":-{big},"blue":1024,"private":true}},"freesync":true,"gamma":null,"gammaOffset":-4,"lowBlueLight":100,"blackStretch":3,"hdmiRgbRange":0,"extension":{{"text":"🔒","arr":[1.0,null]}}"#);
    let settings = format!("{},{extra}}}", &SETTINGS[..SETTINGS.len() - 1]);
    let data = library(&[profile("other", SETTINGS), profile("  甲  ", &settings)]);
    // Also exercise the shared UTF-16 decoder with the production CLI.
    let bytes: Vec<u8> = [255, 254].into_iter()
        .chain(data.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    fs::write(&input, &bytes).unwrap();
    let result = command(&input, "  甲  ", &output).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"{\"exported\": true}\n");
    assert!(result.stderr.is_empty());
    assert_eq!(fs::read(&input).unwrap(), bytes);
    let exported = fs::read_to_string(output).unwrap();
    assert_eq!(exported, format!(concat!(
        "{{\"backlight\": null, \"blackStretch\": 3, \"brightness\": 31, \"colorSpace\": 7, ",
        "\"colorTemp\": 0, \"contrast\": 40, \"dynamicDefinition\": 3, \"freesync\": true, ",
        "\"gamma\": null, \"gammaOffset\": -4, \"hdmiRgbRange\": 0, \"hdrToneMapping\": {0}, ",
        "\"hue\": 50, \"lightSensor\": false, \"localDimming\": 2, \"lowBlueLight\": 100, ",
        "\"pictureMode\": 0, \"responseTime\": 1, \"rgbGains\": {{\"blue\": 1024, \"green\": -{0}, ",
        "\"red\": 0}}, \"saturation\": 50, \"sharpness\": 99}}\n"
    ), big));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn nonexistent_ambiguous_or_malformed_sources_write_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("library");
    let output = dir.path().join("out");
    assert_failed(command(&input, "p", &output).output().unwrap());
    let base = profile("p", SETTINGS);
    for bad in [
        library(&[profile("other", SETTINGS)]),
        library(&[base.clone(), base.clone()]),
        library(&[base.clone(), profile("unselected", "{}")]),
        library(&[base.clone()]).replace(r#""extension":"omit""#, r#""extension":{"x":0,"\u0078":1}"#),
        library(&[base.clone()]).replace(r#""extension":"omit""#, r#""extension":1e999"#),
        library(&[base.clone()]).replace(r#""extension":"omit""#, r#""extension":"\ud800""#),
        format!("{}{}", library(&[base]), " ".repeat(1024 * 1024)),
    ] {
        fs::write(&input, &bad).unwrap();
        assert_failed(command(&input, "p", &output).output().unwrap());
        assert!(!output.exists());
        assert_eq!(fs::read(&input).unwrap(), bad.as_bytes());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn existing_paths_and_concurrent_writers_never_clobber() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("library");
    let output = dir.path().join("out");
    let data = library(&[profile("p", SETTINGS)]);
    fs::write(&input, &data).unwrap();
    assert_failed(command(&input, "p", &input).output().unwrap());
    assert_failed(command(&input, "p", dir.path()).output().unwrap());
    assert_failed(command(&input, "p", &dir.path().join("missing").join("file")).output().unwrap());
    assert_failed(command(&input, "p", Path::new("https://example.invalid/no")).output().unwrap());
    assert_failed(command(&input, "p", Path::new(r"\\server\share\out")).output().unwrap());
    fs::write(&output, b"existing").unwrap();
    assert_failed(command(&input, "p", &output).output().unwrap());
    assert_eq!(fs::read(&output).unwrap(), b"existing");
    fs::remove_file(&output).unwrap();
    #[cfg(unix)]
    {
        let missing = dir.path().join("not-created");
        std::os::unix::fs::symlink(&missing, &output).unwrap();
        assert_failed(command(&input, "p", &output).output().unwrap());
        assert_eq!(fs::read_link(&output).unwrap(), missing);
        assert!(!missing.exists());
        fs::remove_file(&output).unwrap();
        std::os::unix::fs::symlink(&input, &output).unwrap();
        assert_failed(command(&output, "p", &missing).output().unwrap());
        assert!(!missing.exists());
        fs::remove_file(&output).unwrap();
    }
    let workers: Vec<_> = (0..8).map(|_| {
        command(&input, "p", &output).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
    }).collect();
    let mut successful = 0;
    for worker in workers {
        let result = worker.wait_with_output().unwrap();
        if result.status.success() {
            successful += 1;
        } else {
            assert_failed(result);
        }
    }
    assert_eq!(successful, 1);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(saved, serde_json::from_str::<serde_json::Value>(SETTINGS).unwrap());
    assert_eq!(fs::read(&input).unwrap(), data.as_bytes());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}
