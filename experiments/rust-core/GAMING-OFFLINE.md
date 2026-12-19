# Gaming controls (D09): offline view contract

`gaming::project` gives a shell adapter a read-only Gaming page view. Its
sources are the MIT GProCopilot v1.0.6 tree (commit
`6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`, GamingView, GamePreset,
ControlOptionCatalog, MonitorSnapshot and CrosshairStyleIcon) and the pinned
Python reference (`46e0193`, `redmi_monitor/gpro_game_plan.py` and
`tests/test_gpro_game_plan.py`). See `third_party/gprocopilot/LICENSE` at the
repository root.

- Supply one coherent snapshot from a single target/session/input. Clear stale
  facts and change the pending context when replacing any of these. This module
  does not read a source, invent capabilities, or infer a disconnected value.
- Preset choices carry MTK raw values, not UI scene IDs or preset ordinals.
  Send the normalized scene separately. A known signal HDR domain wins over
  scene inference; without either, no preset options are exposed. A current
  preset appears only in game mode. The non-game indication means assistance
  may not take effect, not that the upstream UI forbids configuring it.
  Known scenario fallback uses explicit MTK-to-scene entries only. Swift
  recognizes the same logical preset across HDR/SDR aliases; this scoped view
  preserves an opposite-domain raw value as outside-domain, not selected.
- Each control shows only documented values compatible with its negotiated
  minimum, maximum and step. A known unsupported capability is distinct from
  an unknown one. Unknown, unavailable, unsupported, unrecognized and
  out-of-domain observations do not synthesize a selection.
- A linked 320 Hz/FreeSync selection requires both members to be eligible and
  exposes only their shared options. The link is a local preference, not
  observed monitor state. No operation is emitted. Eligibility is display
  metadata, not authorization.
  Swift individually enables toggles on monitor control plus their own
  readback; the offline linked gate is deliberately conservative about
  extra peer prerequisites for a joint operation. A missing or unavailable
  linkage preference is not assumed to mean independent.
- Competitive readbacks accept only source-aware decoded booleans supplied by
  the adapter, never raw firmware integers. For example, pinned HDMI EDID
  values 1/5 mean Mode320 off/on, and HDMI FreeSync raw 3 means on. Other
  inputs have their own decoding; this module does not decode any of them.
  Competitive integer entries in the general maps have no effect; their
  separate capabilities describe logical off/on selection only.
- Crosshair styles are descriptors, not an icon renderer or an overlay.
  The pending descriptor is separately supplied by the caller, scoped to a
  session/input, and never replaces readback. Even matching values only
  describe the setting, not the monitor's rendered overlay. The caller owns
  pending request lifecycle; this module does not start, dispatch or confirm
  a request.

Run synthetic integration checks with
`cargo test --offline --locked --test gaming` from this crate. No live
monitor validation, link renegotiation, rendered crosshair, refresh/restore,
or timer behavior is claimed.
