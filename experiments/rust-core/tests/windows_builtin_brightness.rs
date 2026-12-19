use redmi_wire_core::brightness_curve::Curve;
use redmi_wire_core::brightness_sync::{tick_decision, SyncInputs, SyncMemory};
use redmi_wire_core::windows_builtin_brightness::*;
use std::time::{Duration, Instant};

fn row(t: Instant) -> (Selection<'static>, Capture<'static>) {
    let panel = PanelContext {
        provider_identity: b"fictional-panel-A",
        epoch: 1.try_into().unwrap(),
        source: Source::Fixture,
        kind: PanelKind::BuiltIn,
    };
    (
        Selection { panel, domain: Domain::IntegerPercent },
        Capture { panel, started_at: t, level: Level::IntegerPercent(50) },
    )
}

#[test]
fn approved_reading_is_a_pure_input_not_an_enable_switch() {
    let t = Instant::now();
    let (selection, capture) = row(t);
    let read = admit(Some(selection), Evidence::Captured(capture), t).unwrap().sync_input();
    assert_eq!(read, Some(0.5));

    let inputs = SyncInputs::default();
    let memory = SyncMemory::default();
    let curve = Curve::default();
    let enabled = tick_decision(memory, inputs, 1.0, read, &curve).unwrap();
    assert_eq!(enabled.target, Some(42));
    let disabled = tick_decision(memory, SyncInputs { enabled: false, ..inputs }, 1.0, read, &curve).unwrap();
    assert!(!disabled.propose_write);
    assert_eq!(disabled.target, None);
}

#[test]
fn failures_remain_distinct_and_never_supply_a_sync_input() {
    let t = Instant::now();
    let (s, c) = row(t);
    for (evidence, expected) in [
        (Evidence::Unsupported, NotAdmitted::Unsupported),
        (Evidence::Missing, NotAdmitted::Missing),
        (Evidence::Invalid, NotAdmitted::Invalid),
        (Evidence::Unknown, NotAdmitted::Unknown),
    ] {
        let rejected = admit(Some(s), evidence, t);
        assert_eq!(rejected, Err(expected));
        let read = rejected.ok().and_then(AdmittedBrightness::sync_input);
        let held = tick_decision(SyncMemory::default(), SyncInputs::default(), 1.0, read, &Curve::default()).unwrap();
        assert!(!held.propose_write);
        assert_eq!(held.target, None);
    }
    assert_eq!(admit(None, Evidence::Captured(c), t), Err(NotAdmitted::NoSelection));
}

#[test]
fn provenance_and_classification_require_both_sides_to_match() {
    let t = Instant::now();
    let (s, c) = row(t);
    let wrong_id = PanelContext { provider_identity: b"fictional-panel-a", ..c.panel };
    let wrong_epoch = PanelContext { epoch: 2.try_into().unwrap(), ..c.panel };
    let wrong_source = PanelContext { source: Source::WindowsBuiltinProvider, ..c.panel };
    let external = PanelContext { kind: PanelKind::External, ..c.panel };
    let unknown = PanelContext { kind: PanelKind::Unknown, ..c.panel };
    let empty = PanelContext { provider_identity: b"", ..c.panel };
    let oversized = PanelContext { provider_identity: &[b'A'; 513], ..c.panel };
    for (panel, error) in [
        (wrong_id, NotAdmitted::WrongIdentity),
        (wrong_epoch, NotAdmitted::WrongEpoch),
        (wrong_source, NotAdmitted::WrongSource),
        (external, NotAdmitted::ExternalPanel),
        (unknown, NotAdmitted::Unknown),
        (empty, NotAdmitted::InvalidIdentity),
        (oversized, NotAdmitted::InvalidIdentity),
    ] {
        assert_eq!(admit(Some(s), Evidence::Captured(Capture { panel, ..c }), t), Err(error));
        assert_eq!(admit(Some(Selection { panel, ..s }), Evidence::Captured(c), t), Err(error));
    }
}

#[test]
fn sample_never_admits_future_or_stale_acquisitions() {
    let t = Instant::now();
    // A one-nanosecond Instant offset can round to zero on Windows.
    let tick = Duration::from_millis(1);
    let (s, c) = row(t + tick);
    assert!(c.started_at > t);
    assert_eq!(admit(Some(s), Evidence::Captured(c), t), Err(NotAdmitted::FutureCapture));
    let boundary = c.started_at + Duration::from_secs(1);
    let stale = boundary + tick;
    assert!(stale > boundary);
    assert!(admit(Some(s), Evidence::Captured(c), boundary).is_ok());
    assert_eq!(admit(Some(s), Evidence::Captured(c), stale), Err(NotAdmitted::StaleCapture));
}

#[test]
fn domain_and_range_are_validated_without_clamping() {
    let t = Instant::now();
    let (s, c) = row(t);
    let check = |selection, level| admit(Some(selection), Evidence::Captured(Capture { level, ..c }), t).map(AdmittedBrightness::sync_input);
    assert_eq!(check(s, Level::Fraction(0.5)), Err(NotAdmitted::WrongDomain));
    assert_eq!(check(s, Level::IntegerPercent(0)), Ok(Some(0.0)));
    assert_eq!(check(s, Level::IntegerPercent(100)), Ok(Some(1.0)));
    assert_eq!(check(s, Level::IntegerPercent(101)), Err(NotAdmitted::InvalidLevel));
    let fraction = Selection { domain: Domain::Fraction, ..s };
    assert_eq!(check(fraction, Level::IntegerPercent(1)), Err(NotAdmitted::WrongDomain));
    for value in [0.0, 0.42, 1.0] {
        assert_eq!(check(fraction, Level::Fraction(value)), Ok(Some(value)));
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01, 1.0001] {
        assert_eq!(check(fraction, Level::Fraction(value)), Err(NotAdmitted::InvalidLevel));
    }
}
