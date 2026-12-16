use redmi_wire_core::{control::Setting, simulation::{Event, Fault, Fleet, Rule}, Source};
fn main() {
    let mut fleet = Fleet::standard();
    let rules = [
        Rule { id: "hdr-light".into(), target: "virtual-2025".into(), enabled: true, priority: 10,
            trigger: Event::Hdr(true), action: Setting::Backlight(85) },
        Rule { id: "hdr-input".into(), target: "virtual-2026".into(), enabled: true, priority: 10,
            trigger: Event::Hdr(true), action: Setting::Source(Source::UsbC) },
    ];
    fleet.set_fault("virtual-2025", Fault::LostReadback).expect("virtual target");
    println!("Injected HDR event; no physical device is used.");
    for entry in fleet.dispatch(&Event::Hdr(true), &rules).expect("valid rules") { println!("{entry:?}"); }
    for (id, monitor) in fleet.devices() { println!("{id}: {:?}, writes={}", monitor.state(), monitor.writes()); }
}
