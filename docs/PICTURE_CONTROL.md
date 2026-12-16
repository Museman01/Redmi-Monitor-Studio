# Firmware-scoped picture controls

The independent Rust contract models backlight, local dimming, contrast, brightness, saturation, sharpness, color temperature/gamut, HDR tone mapping, RGB gains, VRR and MEMC. These are logical parameter identifiers, not assumed register IDs or universal value ranges.

A backend must provide an independently verified physical device binding, exact firmware fingerprint, current source/dynamic range/picture slot and runtime capabilities for that context. Capabilities specify min/max/step/read-only state. The session validates the whole batch before I/O, checks identity and context before/after readback, avoids redundant writes, and stops at the first ambiguous result. Completed operations are reported separately; no rollback or replay. The backend must enforce context at write execution; host checks alone cannot eliminate a race.

Upstream interface research:
- https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch — reported backlight helper uses g_disp__disp_back_light and display-pipeline refresh.
- https://github.com/YiHoooong/Mimonitor_Toolbox — reported g_video__vid_local_dimming, runtime get/min-max and per-picture-mode configuration; hardware coverage differs by firmware.
- The referenced names are evidence for further investigation, not executable register mappings. No upstream binary, shell invocation, privileged deployment or unlicensed source is copied.

Seven pure Rust tests exercise independent SDR/HDR slots, runtime ranges and steps, unsupported/read-only controls, batch preflight, deduplication, partial completion, identity change, context change, and invalid readback. No physical backend is wired yet. The numeric ranges and slots in test fixtures are synthetic and MUST NOT be interpreted as real MTK firmware mappings.

Next: authorized read-only firmware capability capture, verify helper provenance/license and source-specific HDR slot mappings, then implement a concrete vendor backend with runtime capability negotiation and context-aware operations. Physical write enablement is intentionally deferred.
