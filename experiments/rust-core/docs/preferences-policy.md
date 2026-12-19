# D22: portable app preferences and reconnect preview

The existing `preferences --path PATH show` still prints exactly the four
allowed app preferences. It uses the shared typed policy, keeps existing
read-only behavior, and does not report unrelated values. It is not an editor.
The public `AppPreferences::allowed_values` projection is deliberately **not**
a full settings document: it neither round-trips unrelated keys nor provides a
way to save, overwrite, or migrate an actual file. A missing/invalid individual
field has the existing Python default; absent login intent is not false. The
existing shell reducer continues to own startup reconciliation and window
behavior; that policy is not duplicated here.

`RestoreFixture::from_json` accepts only an explicitly supplied in-memory test
fixture up to 64 KiB. The root and nested attachment, observation, and saved
state nodes must be JSON objects, not positional arrays. Unknown or duplicate
typed fields, wrong types, out-of-range levels, malformed IDs and zero
generations are rejected. The public Serde implementations also require
map shapes; the field decoders are private. Use `from_json` for the byte limit
and domain validation, or `preview` for domain validation of a typed fixture.
An independently supplied selected device and
generation must match the fresh snapshot, and saved values have to belong to
the same device. No action is proposed when disabled/disconnected/unattached
or without saved values. The producer supplies attachment and ownership
evidence: it must not infer attachment from mere connectivity. Profile
ownership combines upstream busy/active-schedule/active-session inputs and
Follow means **active**, not just enabled. Missing, unavailable and known
current evidence are separate. A target requires known, unequal current
evidence; Follow or profile ownership suppresses backlight, not audio.
The mute guard suppresses volume if a setter may unmute and the saved device
was muted, or when mute evidence makes an incidental unmute unsafe. Matching
values are not targets. A preview contains decisions only, not commands or
execution order.

Synthetic fixture example:

```json
{
  "device_id": "fixture-A",
  "generation": 5,
  "restore_on_connect": true,
  "brightness_follow_active": true,
  "profile_owns_backlight": false,
  "volume_set_may_unmute": true,
  "attached": {
    "device_id": "fixture-A",
    "generation": 5,
    "connected": true,
    "attached": true,
    "state": {
      "backlight": {"known": 15},
      "volume": {"known": 10},
      "muted": "unavailable"
    }
  },
  "saved": {"device_id": "fixture-A", "backlight": 50, "volume": 32}
}
```

This previews Follow ownership, volume mute safety, and no saved mute value.
Use `"unknown"` or omit an observation to indicate missing evidence. This
fixture interface is library-only; the CLI does not accept restore payloads.

## Source pins and deliberate limits

- GProCopilot v1.0.6 at `6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`,
  copyright (c) 2026 silenceLee, MIT (see `third_party/gprocopilot/LICENSE`). `Infrastructure/Storage/AppPreferenceKey.swift`
  supplies keys, `App/AppAppearance.swift` supplies appearance choices and
  fallback, `Infrastructure/Storage/DeviceControlStateStore.swift` supplies
  per-device confirmed fields and restore precedence/mute rationale, and
  `App/AppState.swift` supplies restore preference initialization, generation
  guards and profile ownership conditions.
- Python `46e0193` `redmi_monitor/gpro_preferences.py` supplies typed JSON
  defaulting, the app preference key allowlist. Observed login status is not persisted here.
  Neither Python's guarded file replacement nor Swift's UserDefaults load/merge
  is ported. No login hooks, launch prompts, settings writes, platform probes,
  diagnostics, I/O on restore input, or live device control.
- Offline safety is intentionally stricter: local attachment is required for
  both brightness and audio; missing current readings are not replaced with
  defaults and do not become restore targets (Swift compares optionals).
  Mute-unknown/unavailable or not-to-be-restored mute state is not treated as
  permission for an implicit unmute. The Swift coordinator's once-per-generation
  scheduling/rechecks and write pipeline are not implemented; the preview is
  pure and repeatable. No Swift storage encoding or Windows/macOS setting
  compatibility is claimed.
