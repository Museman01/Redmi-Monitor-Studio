# 2025 REDMI G Pro 27U: production parity acceptance

Scope: all user-visible mock controls and modes. Production parity requires a real write path and verified readback on the 2025 monitor, where the simulated feature changes device state. Merely showing a control, writing a cached Android setting, or passing a fixture does not satisfy this. Synthetic targets, fault injection and mock event injection remain test tools, never production behavior.

| Simulated feature | Production path and acceptance |
| --- | --- |
| Backlight | Authenticated compatible BLE companion. Its reported brightness can be the firmware’s saved setting. Verify original menu before/after and visible brightness, then restore. |
| Monitor speaker volume | Authenticated BLE companion or opt-in stock LAN for small nearby targets. Verify readback and audible change, then restore. Not Windows master volume. |
| Mute | Authenticated BLE companion, explicit single toggle and readback. Verify audibly and restore. |
| DP / HDMI 1 / HDMI 2 | Existing bound ADB or compatible BLE path, no silent fallback. Verify the selected destination physically shows an image; restore the starting input. |
| USB-C | Not applicable to the 2025 model: [Xiaomi lists two HDMI inputs and one DisplayPort input](https://www.mi.com/redmi-monitors/g-pro-27u/specs), with USB for built-in-system data only. Do not offer it to this model even if firmware reports a generic source code. |
| Windows HDR | Per-output HDR-only Windows write, modern API only. Verify the selected display and restore; monitor-internal tone mapping is different. |
| MiniLED local dimming | Needs actual current-mode firmware capability, readback and matching visible change. |
| sRGB / DCI-P3 / Native gamut | Needs actual firmware enumeration and readback. An upstream “Auto” enum is not proof of “Native”. |
| Standard / warm / cool color temperature | Needs firmware-aware enumerated mapping and readback in the active mode. |
| 4K 160 Hz / FHD 320 Hz | [Xiaomi documents a separate 1080p 320 Hz competition mode](https://www.mi.com/redmi-monitors/g-pro-27u). Device dual-mode and active Windows link are separate. Must verify both, with independent recovery if the display goes blank. Host 4K ~160 readback alone does not prove switching or 320 Hz. |
| VRR / FreeSync | Needs input-specific capabilities, state readback and link validation; don't use an HDMI mapping as a DP mapping or map Windows settings to firmware state. |
| Game crosshair | Needs readback and visible on-screen monitor overlay; don't substitute a Windows overlay. |
| Dark enhancement | Needs exact vendor capability and reversible validation; don't substitute desktop gamma or generic contrast. |
| Office / game / movie / custom picture presets | Requires every contained physical parameter. Preflight the entire preset; never silently skip unsupported fields. Read back each applied operation and make a partial failure visible. |
| Backlight/volume snapshot presets | Separate hardware-only preset path. Save the actual companion observation, validate every field against the selected target, stage changes, use the existing authorized read/write/verify path. No automatic writes or credentials saved with a preset. |
| Foreground app, HDR and local time triggers | Windows observers currently dispatch only to the virtual lab. Production acceptance requires explicitly armed hardware rules bound to one target, validated action capability, bounded execution, readback and stop on uncertainty. |
| Automation input/backlight/volume actions, rule CRUD/import/export, priorities, journal | Reuse existing validated rule semantics, but bind imports separately to a physical target, never promote virtual IDs implicitly. Test conflicts, disconnect/suspend, and partial failures. No startup auto-arming. |

A Windows test host already passed the packaged **read-only** signal and local export test at 3840×2160 / 159.975 Hz over HDMI, 10-bit SDR. This is not evidence for a physical write. The [upstream toolbox](https://github.com/YiHoooong/Mimonitor_Toolbox/blob/03768f0314438fa57067280b5721c5531185e1b7/mimonitor_toolbox/display_features.py) uses a device-side helper for several vendor controls; that is not a stock, verified API for this firmware. The [existing BLE companion](https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch/tree/244e1bc81e9948c7a91413be25c0b89a07ed07a4/android) does not establish coverage of those picture features.

## Alternate transports checked against the 2025 target

- **Stock HyperOS remote:** [MonitorBar's transport](https://github.com/Binaryify/MonitorBar/blob/e2d307ce2de894a1a0aaa1600c3619e8f2f11f67/internal/mitv/mitv.go) is a separate path from ADB. On a Windows test host, ADB was unreachable but the stock remote returned the monitor name, HDMI 1 / HDMI 2 / DP, and a 0–100 volume report. No settings were changed. This branch implements an explicit single step and a bounded, explicitly confirmed short-range volume target over that service; only reads have been verified on hardware. No auto-discovery, authentication assumptions, input writes, LAN port forwarding, or fallback write. Upstream's competitive-mode shortcut uses menu-position assumptions and was not demonstrated on this firmware; a guarded version would need a way to observe each OSD state and recover independently from a black screen.
- **MiDisplay BLE:** [technical notes](https://github.com/mokeryes/MiDisplay/blob/2abcee464ca0a43f74a7f5e24de1a6077ebc052a/docs/TECHNICAL.md) report a tested 2025 model but do not identify the tested firmware as OS3.0.109.0. Its APK implements local dimming and picture mode in addition to audio/backlight/input; these advanced controls are not listed as available in its own Windows client. Its local-dimming readback may return its last command or an Android settings cache rather than actual hardware state. Do not silently label either as physically verified. Upstream uses a privileged device helper for certain controls; this branch does not install, copy, or invoke it.
- **Native Windows / DDC:** the Windows HDR control is a host path, not a vendor OSD write. Standard MCCS support for the target has not been established, and it is not a complete path for MiniLED / game controls.
- **Path to remaining features:** verify the actual 2025 OSD exposes each target operation. Use the standard remote and observe reachable OSD states instead of issuing blind key macros. If the menus cannot be reliably observed, use a documented manufacturer or independently authorized companion interface with capabilities and real readback; do not substitute cache writes or generic privileged command execution. Recover using a separate control path before live source/VRR/320 Hz tests. Windows automation follows only after deterministic physical control and restoration are demonstrated.

## Real Windows event → confirmed BLE rule

The foreground application, HDR and local-time listeners now retain only the latest real event for a 45-second planning window. Manual synthetic dispatch cannot set this event. Rule edits or observer reconfiguration clear it. The real-device BLE panel only stages the explicitly selected rule group's winners, reusing the virtual lab's priorities and deterministic ordering. The group ID is never a device ID. Every requested value must be valid on the device's current observation or nothing is staged. Source changes are still standalone. The existing manual authorization, fresh per-device observation receipt and verified write remain mandatory; no background device changes or automatic mixed batches. This is a validated actual-device execution path after confirmation, not true unattended automation.

## 2025 model: hardware and review evidence

- Android reports `MiTV-MFFU1` on the 2025 target, and a [first-hand 2026 device report](https://github.com/pengchujin/aerial-tv/issues/115) shows the same model. Treat this as a family identifier, never proof of year. The model-only ADB path retains only common inputs. For generation-specific operations, independently bind the physical output/EDID to the selected transport; a Windows EDID from an unrelated display is not evidence about its peer.


- [Xiaomi's product notes](https://www.mi.com/redmi-monitors/g-pro-27u) document that the named gamut modes are chosen in the monitor's picture/color menu with precision local dimming turned off. Do not treat a demo preset containing both an explicit gamut and active local dimming as a valid real combination. Confirm that restriction in the target firmware and ask which setting has precedence instead of silently discarding one.
- Xiaomi also describes the monitor-side 1080p 320 Hz competitive mode and states HDMI takes 4K up to 160 Hz. Do not infer that an HDMI link which reports 4K160 can negotiate 320 Hz without changing the device mode. Test and document the connector used, the actual Windows signal, and independent recovery.
- [OSD review chapter at 13:55](https://www.youtube.com/watch?v=WoM0sTlYZOU&t=835s), [April 2025 review with OSD/measurement chapters](https://www.bilibili.com/video/BV1zhLazjErY/), and [2025 picture adjustment video](https://www.bilibili.com/video/BV1CRLqzNEcQ/) are references for the on-screen workflow. Public descriptions and chapter listings do not establish a programmatic interface or the target's installed firmware.
- The 2025 device's [MIoT schema mirror](https://home.miot-spec.com/spec/xiaomi.tv.rmonh1) lists audio and remote actions, but no full advanced-picture control. The [official Xiaomi Home integration repository's DP issue](https://github.com/XiaoMi/ha_xiaomi_home/issues/1646) confirms the schema omission for DisplayPort. MIoT is therefore not a replacement for the stock LAN/BLE path and does not justify adding a cloud dependency to ship this feature.


The [MonitorSwitch companion state implementation](https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch/blob/244e1bc81e9948c7a91413be25c0b89a07ed07a4/android/src/com/monitorswitch/ble/MonitorController.java#L1158-L1202)
reads backlight and source from stored settings; only volume/mute are sourced
from AudioManager. A fresh BLE response is therefore not independent panel
evidence for backlight or source. The visual/original-menu gate applies to
those paths as well, even when the returned number matches the request.

The desktop now classifies that companion's backlight/source responses as saved
records, with a separate panel-verification requirement. AudioManager-backed
responses are described as system-audio readback, not an audible test. An
untyped/older audio response is described only as a matching device response.
The per-session BLE operation log records those distinctions and uncertain
outcomes; it does not persist, store credentials, or attest physical acceptance. Stock ADB input
selection also reads a stored source value; its UI makes the same distinction.
Fixture responses are not measurements.


### Stock LAN volume targets and Windows rules

For a known REDMI G Pro 27U on a trusted LAN, the app now offers explicitly
confirmed volume targets within eight percentage points of the last observation.
This is not an undocumented absolute-set API: the native transaction sends
relative keys in one direction only, rechecks identity and volume before each,
and requires movement in the expected direction on readback. It has an eight
second operation budget, stops on ambiguity or overshoot, and never sends a
reverse key or replays a key. An interrupted result invalidates the on-screen
observation; any last-read figure is historical only.

A real foreground/HDR/time event may stage a rule containing a single volume
action on the selected LAN device, which still requires an explicit click to
apply. Mixed plans are not partially applied. This transport is not
authenticated and is not used for unattended actions or failover. Real
hardware validation for the bounded sequence and audible outcome is pending.


### Separate production LAN volume rules

Windows users can create, edit, disable or delete volume-only production rules
directly inside the LAN remote UI without switching into the simulation. The
native store is separate from virtual rules and persists only the condition,
volume, name, enabled flag and priority. It never persists IP addresses, a device
binding, or any event. Event listeners can be configured in that same panel,
do not send changes, and do not start automatically from a rule. Only a native
recent event can yield a plan. Highest priority wins, then name for ties; saving
a rule or changing listeners invalidates stale evidence. The target and small
volume operation still require explicit confirmation and native readback. Old
virtual-group rules remain available separately, not imported automatically.

A planned production rule now carries a single-use in-memory ticket tied to
the explicitly selected LAN device, starting volume and target value. Native
validation consumes it before any network keys. A newer Windows event, edit,
expired event, system power-state change, altered target, or replay invalidates the plan. Manual adjustments
still use the independent explicit-confirmation path.

The LAN volume path is also exercised against an in-process TCP fixture:
the real HTTP client sends the allowlisted keys and checks each device response;
a truncated post-key read produces an uncertain stop, with no further key.
An expired or cancelled request does not open a socket. The eight-second
sequence budget now also caps each individual connect/read/write deadline;
passing this fixture still does not count as physical-panel validation.

### Two-minute recovery gate for changes that can blank the picture

The Rust core includes a fail-closed trial protocol. It requires a current
device/input binding, complete applied-state observation, and acknowledgement
from a separate 120-second watchdog before one write. No successful readback
counts as consent. Missing/late confirmation leaves restoration scheduled;
failed or uncertain application stops without a retry. Restoration is only
reported as verified when the original binding and full state read back.

There is **no production watchdog adapter** for the 2025 monitor yet. Lab
fixtures validate the protocol only. Do not enable VRR/320 Hz/source trial
buttons from this alone: qualify a recovery path that survives a blank video
link and app exit, and obtain permission before touching hardware.

### 2025 color-space preset ordering

The picture transaction now rejects a preset that requests a color space
while retaining precision local dimming. The adapter must prove the actual
firmware value for "off"; no magic constant or saved preference counts. A
preset may explicitly include disabling dimming, which is read back before
color space can be changed. The transaction does not insert that change on
its own and stops if dimming reactivates. This is tested behavior of the
Rust transaction, not an enabled panel backend. Generic VRR picture writes
are disallowed; they must use an independently recoverable transaction.

[Microsoft's Windows display configuration API](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setdisplayconfig)
can validate and temporarily apply a host configuration without persisting
it. Reapplying the saved configuration is not necessarily restoring the
original live configuration, and neither operation resets monitor firmware.
A host-only watchdog is not proof that it can undo a Xiaomi OSD change.

### Manual OEM menu access without ADB

[MiTVRoteForPC's button mapping](https://github.com/ocx00/MiTVRoteForPC/blob/a8ab84cef60a9d0c27a73540b89ef0a87d3f3a22/windows/MiTVRoteForPC/MainForm.cs#L628-L668)
and [stock key client](https://github.com/ocx00/MiTVRoteForPC/blob/a8ab84cef60a9d0c27a73540b89ef0a87d3f3a22/windows/MiTVRoteForPC/MiTvClient.cs#L123-L126)
provide independent evidence for ordinary menu/direction/select/back buttons.
The desktop now offers these as explicit individual remote presses on the
selected private-LAN endpoint, with fresh name/input-list checks before any
key. This is a compatibility check, not authenticated device identity.
No power/source buttons, shortcut macro, background actions, or retries.
Seeing a successful HTTP response is not seeing the original menu state.
This can help the person reach real picture controls; it does not turn
firmware settings into program-controlled presets. Real 2025 menu behavior
remains unverified. The 2026 blind 320 Hz sequence is not used.

The Windows HDR confirmation and LAN menu receipt are scoped to the host's
observed power epoch. After suspend/resume, the user must refresh the target.
The HDR path separately rechecks the selected output before submission and
during readback; if the power epoch changes after submission, the result is
unverified and never replayed. The LAN receipt binds only the observed
address, name, and input list; it does not authenticate the device.

### Stock LAN volume snapshots

The real remote panel can save a volume reported by the stock service locally
under a user-selected name. It saves no target, IP, credential or rule. Loading
the value stages it for the currently read target; selecting a preset neither
contacts the device nor applies it. The ordinary explicit confirmation and
bounded short-range, per-step readback path is still used. This adds a real
audio option, not a full firmware picture preset.
