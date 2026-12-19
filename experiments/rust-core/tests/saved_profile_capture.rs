use std::collections::BTreeMap;

use redmi_wire_core::{
    saved_profile_capture::{capture_saved_reads, capture_snapshot, CaptureError, CaptureSnapshot, SavedCapture, SavedRead},
    saved_profile_library::DecodeError,
    Source,
};
use serde_json::{json, Value};

const SOURCE: &str = "mitv.tvplayer.hdmi.last.source";
const TONE: &str = "g_video__vid_hdr_tone_mapping_mode";
const BLUE: &str = "g_video__clr_gain_b";

type Read = BTreeMap<String, String>;

fn read(pairs: &[(&str, &str)]) -> Read {
    pairs.iter().map(|&(k, v)| (k.into(), v.into())).collect()
}

struct Fixture {
    settings: Read,
    first: Read,
    extra: Read,
    end: Read,
}

impl Fixture {
    fn custom_hdr() -> Self {
        Self {
            settings: read(&[
                (SOURCE, "29"), ("picture_mode", "7"), ("picture_backlight", "75"),
                ("picture_brightness", "42"), ("picture_contrast", "51"),
                ("picture_saturation", "52"), ("picture_hue", "53"),
                ("picture_sharpness", "54"), ("picture_color_temperature", "2"),
                ("picture_local_dimming", "2"), ("picture_dynamic_definition", "1"),
                ("picture_response_time", "2"), ("tv_picture_video_color_space", "0"),
                ("tv_picture_light_sensor", "0"), ("settings_display_hdr_color_tone", "2"),
            ]),
            first: read(&[
                ("g_video__dp_adaptive_sync", "1"), ("g_video__clr_temp", "0"),
                ("g_video__picture_mode", "25"), ("g_video__vid_insert_black", "3"),
            ]),
            extra: read(&[
                (TONE, "5"), ("g_video__clr_gain_r", "600"), ("g_video__clr_gain_g", "700"),
                (BLUE, "800"),
            ]),
            end: read(&[(SOURCE, "29")]),
        }
    }

    fn saved(&self) -> SavedCapture<'_> {
        fn stamp(values: &Read) -> SavedRead<'_> {
            SavedRead { generation: Some(3), values }
        }
        SavedCapture {
            generation: 3,
            verified_jni_read_path: true,
            settings: stamp(&self.settings),
            initial_jni: stamp(&self.first),
            supplemental_jni: Some(stamp(&self.extra)),
            final_source: stamp(&self.end),
        }
    }
}

fn missing(fields: &[&'static str]) -> Result<Value, CaptureError> {
    Err(CaptureError::Incomplete(fields.to_vec()))
}

#[test]
fn matches_python_hdr_custom_fixture_exact_settings() {
    let f = Fixture::custom_hdr();
    let expected = json!({
        "pictureMode":15, "lightSensor":false, "brightness":42, "contrast":51,
        "saturation":52, "hue":53, "sharpness":54, "colorTemp":3,
        "localDimming":2, "dynamicDefinition":3, "responseTime":2, "colorSpace":0,
        "freesync":true, "rgbGains":{"red":600,"green":700,"blue":800},
        "hdrToneMapping":0
    });
    assert_eq!(capture_saved_reads(&f.saved(), Source::Dp, false), Ok(expected.clone()));
    let mut with_backlight = expected;
    with_backlight["backlight"] = json!(75);
    assert_eq!(capture_saved_reads(&f.saved(), Source::Dp, true), Ok(with_backlight));
}

#[test]
fn stage_evidence_and_no_mirror_tone_fallback() {
    let mut f = Fixture::custom_hdr();
    f.first.insert(TONE.into(), "2".into()); // Not requested at this stage.
    f.extra.remove(TONE);
    f.extra.remove(BLUE);
    assert_eq!(capture_saved_reads(&f.saved(), Source::Dp, false),
               missing(&["rgbGains.blue", "hdrToneMapping"]));
    let mut saved = f.saved();
    saved.verified_jni_read_path = false;
    assert_eq!(capture_saved_reads(&saved, Source::Dp, false), missing(&["verifiedJniReadPath"]));
    let mut saved = f.saved();
    saved.generation = 0;
    assert_eq!(capture_saved_reads(&saved, Source::Dp, false), missing(&["connectionGeneration"]));
    saved = f.saved();
    saved.initial_jni.generation = None;
    assert_eq!(capture_saved_reads(&saved, Source::Dp, false), missing(&["connectionGeneration"]));
    saved = f.saved();
    saved.supplemental_jni = None;
    assert_eq!(capture_saved_reads(&saved, Source::Dp, false), missing(&["supplementalJniRead"]));
    saved = f.saved();
    saved.supplemental_jni.as_mut().unwrap().generation = Some(4);
    assert_eq!(capture_saved_reads(&saved, Source::Dp, false), missing(&["connectionGeneration"]));
    saved = f.saved();
    saved.final_source.generation = Some(4);
    assert_eq!(capture_saved_reads(&saved, Source::Dp, false), missing(&["connectionGeneration"]));
    assert_eq!(capture_saved_reads(&f.saved(), Source::Hdmi1, false), missing(&["inputSource"]));
    f.end.insert(SOURCE.into(), "23".into());
    assert_eq!(capture_saved_reads(&f.saved(), Source::Dp, false), missing(&["inputSourceChanged"]));
}

#[test]
fn scoped_controls_and_optional_omissions() {
    let mut f = Fixture::custom_hdr();
    f.first = read(&[
        ("g_video__dp_adaptive_sync", "0"),
        ("g_video__freesync_switch", "3"),
        ("g_disp__disp_gamma", "5"),
        ("g_video__vid_gamma_mode", "257"),
        ("g_video__vid_black_stretch", "0"),
    ]);
    f.settings.insert("picture_backlight".into(), "0".into());
    f.settings.insert("xiaomi_picture_backlight".into(), "81".into());
    let mut saved = f.saved();
    saved.supplemental_jni.as_mut().unwrap().generation = Some(4); // Unrequested.
    let s = capture_saved_reads(&saved, Source::Dp, false).unwrap();
    assert_eq!(s["freesync"], false);
    assert_eq!(s["gammaOffset"], -3);
    assert_eq!(s["gamma"], 1);
    assert_eq!(s["blackStretch"], 0);
    for omit in ["hdrToneMapping", "rgbGains", "backlight", "hdmiRgbRange", "lowBlueLight"] {
        assert!(!s.as_object().unwrap().contains_key(omit), "{omit}");
    }
    assert_eq!(capture_saved_reads(&saved, Source::Dp, true), missing(&["backlight"]));
    f.settings.insert(SOURCE.into(), "24".into());
    f.end.insert(SOURCE.into(), "24".into());
    assert_eq!(capture_saved_reads(&f.saved(), Source::Hdmi2, false).unwrap()["freesync"], true);
    f.first.insert("g_video__freesync_switch".into(), "2".into());
    assert_eq!(capture_saved_reads(&f.saved(), Source::Hdmi2, false).unwrap()["freesync"], false);
    f.first.insert("g_video__freesync_switch".into(), "9".into());
    assert_eq!(capture_saved_reads(&f.saved(), Source::Hdmi2, false), missing(&["freesync"]));
}

#[test]
fn supplied_snapshot_rejects_invalid_applicable_fields_not_unused_values() {
    let mut s = CaptureSnapshot {
        input_source: Some(Source::UsbC), picture_mode: Some(0), light_sensor: Some(false),
        backlight: Some(0), brightness: Some(0), contrast: Some(100), saturation: Some(51),
        hue: Some(40), sharpness: Some(42), color_temp: Some(8), red_gain: Some(-1),
        local_dimming: Some(0), hdr_tone_mapping: Some(99), dynamic_definition: Some(0),
        response_time: Some(1), color_space: Some(7), freesync: Some(false),
        ..Default::default()
    };
    let valid = capture_snapshot(&s, Source::UsbC, false).unwrap();
    assert!(!valid.as_object().unwrap().contains_key("hdrToneMapping"));
    assert!(!valid.as_object().unwrap().contains_key("rgbGains"));
    assert_eq!(capture_snapshot(&s, Source::UsbC, true),
               Err(CaptureError::Invalid(DecodeError::InvalidField("backlight"))));
    s.gamma = Some(2);
    assert_eq!(capture_snapshot(&s, Source::UsbC, false),
               Err(CaptureError::Invalid(DecodeError::InvalidField("gamma"))));
    s.gamma = Some(0);
    s.color_temp = Some(3);
    assert_eq!(capture_snapshot(&s, Source::UsbC, false), missing(&["rgbGains.green", "rgbGains.blue"]));
    s.green_gain = Some(524);
    s.blue_gain = Some(1524);
    assert_eq!(capture_snapshot(&s, Source::UsbC, false),
               Err(CaptureError::Invalid(DecodeError::InvalidField("rgbGains"))));
    s.red_gain = Some(800);
    s.picture_mode = Some(24);
    assert_eq!(capture_snapshot(&s, Source::UsbC, false),
               Err(CaptureError::Invalid(DecodeError::InvalidField("hdrToneMapping"))));
}

#[test]
fn raw_jni_integer_overflow_cannot_fall_back_to_valid_mirror() {
    let mut f = Fixture::custom_hdr();
    f.first.insert("g_video__vid_insert_black".into(), "9223372036854775808".into());
    assert_eq!(capture_saved_reads(&f.saved(), Source::Dp, false),
               Err(CaptureError::Invalid(DecodeError::InvalidField("dynamicDefinition"))));
    f.first.insert("g_video__vid_insert_black".into(), "  ०_३  ".into());
    let valid = capture_saved_reads(&f.saved(), Source::Dp, false).unwrap();
    assert_eq!(valid["dynamicDefinition"], 3);
    f.extra.insert(BLUE.into(), "-9223372036854775809".into());
    f.settings.insert("picture_blue_gain".into(), "800".into());
    assert_eq!(capture_saved_reads(&f.saved(), Source::Dp, false),
               Err(CaptureError::Invalid(DecodeError::InvalidField("rgbGains"))));
}

#[test]
fn codec_strip_accepts_information_separators_but_reader_int_does_not() {
    for separator in '\u{001c}'..='\u{001f}' {
        let mut f = Fixture::custom_hdr();
        f.settings.insert(SOURCE.into(), format!("{separator}29{separator}"));
        f.end.insert(SOURCE.into(), format!("{separator}29{separator}"));
        f.settings.insert("picture_brightness".into(), format!("{separator}1{separator}"));
        f.first.insert("g_video__vid_local_dimming".into(), format!("{separator}3{separator}"));
        f.first.insert("g_video__vid_insert_black".into(), format!("{separator}3{separator}"));
        let result = capture_saved_reads(&f.saved(), Source::Dp, false).unwrap();
        assert_eq!(result["brightness"], 1);
        assert_eq!(result["localDimming"], 3); // Valid authoritative JNI override.
        assert_eq!(result["dynamicDefinition"], 1); // Direct int() rejects; keep mirror.
    }
}
