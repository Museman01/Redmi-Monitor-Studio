# Firmware-scoped picture controls

The independent Rust contract models backlight, local dimming, contrast, brightness, saturation, sharpness, color temperature/gamut, HDR tone mapping, RGB gains, VRR and MEMC. These are logical parameter identifiers, not assumed register IDs or universal value ranges.

A backend must provide an independently verified physical device binding, exact firmware fingerprint, current source/dynamic range/picture slot and runtime capabilities for that context. Capabilities specify min/max/step/read-only state. The session validates the whole batch before I/O, checks identity and context before/after readback, avoids redundant writes, and stops at the first ambiguous result. Completed operations are reported separately; no rollback or replay. The backend must enforce context at write execution; host checks alone cannot eliminate a race.

Upstream interface research:
- https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch — reported backlight helper uses g_disp__disp_back_light and display-pipeline refresh.
- https://github.com/YiHoooong/Mimonitor_Toolbox — reported g_video__vid_local_dimming, runtime get/min-max and per-picture-mode configuration; hardware coverage differs by firmware.
- The referenced names are evidence for further investigation, not executable register mappings. No upstream binary, shell invocation, privileged deployment or unlicensed source is copied.

Seven pure Rust tests exercise independent SDR/HDR slots, runtime ranges and steps, unsupported/read-only controls, batch preflight, deduplication, partial completion, identity change, context change, and invalid readback. No physical backend is wired yet. The numeric ranges and slots in test fixtures are synthetic and MUST NOT be interpreted as real MTK firmware mappings.

Next: authorized read-only firmware capability capture, verify helper provenance/license and source-specific HDR slot mappings, then implement a concrete vendor backend with runtime capability negotiation and context-aware operations. Physical write enablement is intentionally deferred.

## Read-only picture evidence (2025)

The bound ADB session can explicitly capture eleven allowlisted Android Settings.Global entries plus the recorded source and picture mode, using one fixed read-only shell sequence. The names are documented in Mimonitor_Toolbox core.py at commit 1aa4b25ea737a72ff6d4c94442021f0942293ab5 (https://github.com/YiHoooong/Mimonitor_Toolbox/blob/1aa4b25ea737a72ff6d4c94442021f0942293ab5/mimonitor_toolbox/core.py). No upstream implementation or value ranges are imported. The parser rejects malformed frames and source/mode changes, distinguishes missing/invalid values, and preserves conflicting backlight aliases separately. Model, firmware, serial and lifecycle are checked around capture. Exported JSON includes firmware fingerprint and raw allowlisted numeric observations, not serial, network address, credentials or arbitrary settings. A stable cache observation does not establish active input, HDR range, picture slot, physical value or runtime range. All values are read-only and runtimeCapabilities is null. 2026 Android model mapping is unverified, so capture is not enabled for it. No helper deployment, vendor register access, Settings writes or automatic polling. Actual capture on hardware remains pending.
