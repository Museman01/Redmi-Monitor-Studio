# Firmware-scoped picture controls

The independent Rust contract models backlight, local dimming, contrast, brightness, saturation, sharpness, color temperature/gamut, HDR tone mapping, RGB gains, VRR and MEMC. These are logical parameter identifiers, not assumed register IDs or universal value ranges.

A backend must provide an independently verified physical device binding, exact firmware fingerprint, current source/dynamic range/picture slot and runtime capabilities for that context. Capabilities specify min/max/step/read-only state. The session validates the whole batch before I/O, checks identity and context before/after readback, avoids redundant writes, and stops at the first ambiguous result. Completed operations are reported separately; no rollback or replay. The backend must enforce context at write execution; host checks alone cannot eliminate a race.

Upstream interface research:
- https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch — reported backlight helper uses g_disp__disp_back_light and display-pipeline refresh.
- https://github.com/YiHoooong/Mimonitor_Toolbox — reported g_video__vid_local_dimming, runtime get/min-max and per-picture-mode configuration; hardware coverage differs by firmware.
- The referenced names are evidence for further investigation, not executable register mappings. No upstream binary, shell invocation, privileged deployment or unlicensed source is copied.

Seven pure Rust tests exercise independent SDR/HDR slots, runtime ranges and steps, unsupported/read-only controls, batch preflight, deduplication, partial completion, identity change, context change, and invalid readback. Test fixtures use synthetic ranges and slots.

Next: authorized read-only firmware capability capture, verify helper provenance/license and source-specific HDR slot mappings, then implement a concrete vendor backend with runtime capability negotiation and context-aware operations. Physical write enablement is intentionally deferred.

## Read-only picture evidence (model-independent)

The bound ADB session can explicitly capture eleven allowlisted Android Settings.Global entries plus the recorded source and picture mode, using one fixed read-only shell sequence. The names are documented in Mimonitor_Toolbox core.py at commit 1aa4b25ea737a72ff6d4c94442021f0942293ab5 (https://github.com/YiHoooong/Mimonitor_Toolbox/blob/1aa4b25ea737a72ff6d4c94442021f0942293ab5/mimonitor_toolbox/core.py). No upstream implementation or value ranges are imported. The parser rejects malformed frames and source/mode changes, distinguishes missing/invalid values, and preserves conflicting backlight aliases separately. Model, firmware, serial and lifecycle are checked around capture. Exported JSON includes firmware fingerprint and raw allowlisted numeric observations, not serial, network address, credentials or arbitrary settings. The values describe the Settings cache. Active input, HDR range, picture slot, physical values and runtime ranges are separate observations. All values are read-only and runtimeCapabilities is null. Unknown models may capture the same allowlisted settings after exact model, firmware, serial and lifecycle checks. Missing keys are not capabilities. The model name is included in exported evidence; the optional known profile is metadata only. An unknown model may have no applicable records; no write adapter is inferred. No helper deployment, vendor register access, Settings writes or automatic polling.

## Capability-driven live sessions

The native session reports an explicit source-control status and allowed inputs, plus independent platform-probe and picture-evidence eligibility. The UI does not choose a live adapter by model year. Unknown Android models are accepted for generic diagnostics and identity-bound read-only settings capture. Source control remains restricted to the existing verified protocol mapping and requires explicit authorization; a known source value alone cannot authorize an unknown device. No 2026 or future model is automatically classified from an arbitrary Android model string. Demo profiles remain separate synthetic fixtures. The capability list applies to the current session. A physical MTK adapter needs device-specific capability negotiation.
