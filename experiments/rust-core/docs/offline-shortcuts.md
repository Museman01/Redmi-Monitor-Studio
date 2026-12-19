# D19: Portable shortcut model (offline only)

Source pins: GProCopilot `silence1422/GProCopilot@6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`
(MIT, copyright (c) 2026 silenceLee; see `third_party/gprocopilot/LICENSE`):
`KeyboardShortcutsCard.swift`, `ShortcutCaptureButton.swift`,
`GlobalShortcutRegistrar.swift`, `InputCoordinator.swift`, `AppState.swift`,
and `AppPreferenceKey.swift` as mapped by the reference Python branch
`46e0193` (`gpro_shortcut_policy.py`, `gpro_lighting_plan.py`,
`test_gpro_shortcut_policy.py`, `docs/GPROCOPILOT_PARITY.md`).
Behavior was compared with staged Python and parity evidence, not a live
Swift/Windows executable. No source code fetched or live adapter was added.

D18 tray controls are brightness/Follow, volume/mute and source. D19 custom
chords are only **local dimming toggle/cycle** and **ambient-light toggle/cycle**;
these are not hidden tray controls, and tray controls and media keys are not
shortcut actions. Dimming toggles off/high or cycles 0,1,2,3. Lighting toggles
off (4)/last confirmed non-off (default 0), or cycles numeric 0,1,2,3,4, not
the picker display order. HUD text here is an expected-success projection,
not a receipt or proof of an applied control.

`ShortcutModel` uses Codable-shaped JSON (`id`, `action`, `modifier`, `key`)
under the reference preference name `gpro.input.shortcuts`; sorted modifier
tokens, alias normalization and uppercase UUIDs/ANSI letters identify equal
chords. The disabled row is serialized as `无`/`无`. This is a string codec,
not a preference write. Invalid enabled chords, unknown actions and duplicate
IDs/chords fail the whole load; unlike Python, the Rust fixture does not
preserve invalid enabled entries or accept modifier substring matches.
Missing fixture light mode means off, but malformed modes are rejected.
Command intents additionally require current caller-supplied control availability,
preset idle and the corresponding capability; none carries a transport payload.

A successful edit invalidates the synthetic batch if it changes saved state.
Registration reports accept exactly one pending candidate within the current
batch and model, with no carryover across a retry. Editor focus is required
to begin capture; focus loss cancels it, and stale capture tokens cannot edit
new rows. Successful registrations remain usable when the editor is inactive;
actual capture inhibits activation.

Test: `cargo test --locked --offline --test shortcuts`. Linux fixture-only;
no desktop hooks, registration/unregistration, repeat/keyboard layout,
shortcut injection, OS settings, account, ADB, display writes, or physical HUD
behavior verified. A future adapter must separately own those side effects,
session freshness and outcome validation.
