use redmi_wire_core::desktop_agent_dashboard::{
    control::{Blocked, Control, ExternalInput, Observed, Outcome},
    control_replay::{run, Error, Scenario},
    ActiveInput,
};

#[test]
fn desktop_controls_confirm_only_an_independent_post_ack_readback() {
    for (intent, expected, baseline) in [
        (Control::Backlight(42), Observed::Backlight(42), Observed::Backlight(26)),
        (Control::Volume(28), Observed::Volume(28), Observed::Volume(15)),
        (Control::Input(ExternalInput::Hdmi2), Observed::Input(ActiveInput::Hdmi2), Observed::Input(ActiveInput::Dp)),
    ] {
        let applied = run(intent, Scenario::Apply).unwrap();
        assert_eq!(applied.baseline, baseline);
        assert_eq!(applied.outcome, Outcome::Confirmed(expected));
        assert!(applied.readback.is_some());

        let ignored = run(intent, Scenario::Ignore).unwrap();
        assert_eq!(ignored.outcome, Outcome::Mismatch(baseline));

        let lost = run(intent, Scenario::LoseReadback).unwrap();
        assert_eq!(lost.outcome, Outcome::Unknown);
        assert!(lost.readback.is_none());

        let rejected = run(intent, Scenario::Reject).unwrap();
        assert_eq!(rejected.outcome, Outcome::Rejected);
        assert!(rejected.readback.is_none());
    }
}

#[test]
fn virtual_display_does_not_accept_out_of_range_or_redundant_controls() {
    assert!(matches!(run(Control::Volume(61), Scenario::Apply), Err(Error::Blocked(Blocked::InvalidValue))));
    assert!(matches!(run(Control::Backlight(0), Scenario::Apply), Err(Error::Blocked(Blocked::InvalidValue))));
    assert!(matches!(run(Control::Backlight(26), Scenario::Apply), Err(Error::Blocked(Blocked::AlreadyObserved))));
    assert!(matches!(run(Control::Input(ExternalInput::Dp), Scenario::Apply), Err(Error::Blocked(Blocked::AlreadyObserved))));
    let volume = run(Control::Volume(15), Scenario::Apply).unwrap();
    assert_eq!(volume.outcome, Outcome::Confirmed(Observed::Volume(15)));
    assert_eq!(volume.readback.unwrap().muted, Some(false));
}
