# 2025 REDMI G Pro 27U: production parity acceptance

This matrix tracks device control paths and how to verify each feature on the 2025 REDMI G Pro 27U.

| Simulated feature | Production path and acceptance |
| --- | --- |
| Backlight | Authenticated compatible BLE companion. Its reported brightness can be the firmware’s saved setting. Verify original menu before/after and visible brightness, then restore. |
| Monitor speaker volume | Authenticated BLE companion or opt-in stock LAN for small nearby targets. Verify readback and audible change, then restore. Not Windows master volume. |
| Mute | Authenticated BLE companion, explicit single toggle and readback. Verify audibly and restore. |
| DP / HDMI 1 / HDMI 2 | Existing bound ADB or compatible BLE path, no silent fallback. Verify the selected destination physically shows an image; restore the starting input. |
| USB-C | [The 2025 model](https://www.mi.com/redmi-monitors/g-pro-27u/specs) has two HDMI inputs and one DisplayPort input; USB serves built-in-system data. |
| Windows HDR | Per-output HDR-only Windows write, modern API only. Verify the selected display and restore; monitor-internal tone mapping is different. |
| MiniLED local dimming | Needs actual current-mode firmware capability, readback and matching visible change. |
| sRGB / DCI-P3 / Native gamut | Capture the firmware’s named gamut values and verify readback in the active picture mode. |
| Standard / warm / cool color temperature | Needs firmware-aware enumerated mapping and readback in the active mode. |
| 4K 160 Hz / FHD 320 Hz | Measure the Windows signal in each monitor mode. Use an independent way to restore the display when testing [1080p 320 Hz competition mode](https://www.mi.com/redmi-monitors/g-pro-27u). |
| VRR / FreeSync | Verify capabilities, state and link behavior for each input. |
| Game crosshair | Verify readback and inspect the monitor’s on-screen crosshair. |
| Dark enhancement | Identify the firmware control and verify the visible change and restoration. |
| Office / game / movie / custom picture presets | Validate every parameter before applying the preset, read back each operation and report partial completion. |
| Backlight/volume snapshot presets | Separate hardware-only preset path. Save the actual companion observation, validate every field against the selected target, stage changes, use the existing authorized read/write/verify path. No automatic writes or credentials saved with a preset. |
| Foreground app, HDR and local time triggers | Windows observers currently dispatch only to the virtual lab. Production acceptance requires explicitly armed hardware rules bound to one target, validated action capability, bounded execution, readback and stop on uncertainty. |
| Automation input/backlight/volume actions, rule CRUD/import/export, priorities, journal | Reuse existing validated rule semantics, but bind imports separately to a physical target, never promote virtual IDs implicitly. Test conflicts, disconnect/suspend, and partial failures. No startup auto-arming. |

A Windows test host passed the packaged read-only signal and local export test at **3840×2160 / 159.975 Hz over HDMI, 10-bit SDR**.

## Alternate transports checked against the 2025 target

- **Stock HyperOS remote:** [MonitorBar's transport](https://github.com/Binaryify/MonitorBar/blob/e2d307ce2de894a1a0aaa1600c3619e8f2f11f67/internal/mitv/mitv.go) is a separate path from ADB. On a Windows test host, ADB was unreachable but the stock remote returned the monitor name, HDMI 1 / HDMI 2 / DP, and a 0–100 volume report. The Windows test covered reads. This branch implements an explicit single step and a bounded, explicitly confirmed short-range volume target over that service. For competition mode, verify each OSD step and keep an independent recovery path.
- **MiDisplay BLE:** [technical notes](https://github.com/mokeryes/MiDisplay/blob/2abcee464ca0a43f74a7f5e24de1a6077ebc052a/docs/TECHNICAL.md) report a tested 2025 model but do not identify the tested firmware as OS3.0.109.0. Its APK implements local dimming and picture mode in addition to audio/backlight/input; these advanced controls are not listed as available in its own Windows client. Its local-dimming readback may return its last command or an Android settings cache rather than actual hardware state. Upstream uses a privileged device helper for certain controls.
- **Native Windows / DDC:** the Windows path controls host HDR. Track MCCS and vendor OSD capabilities separately.
- **Remaining picture features:** identify each control in the 2025 OSD, verify it through a documented interface and test restoration. Prepare an independent recovery path before source, VRR or 320 Hz tests.

## Real Windows event → confirmed BLE rule

A foreground, HDR or local-time event can stage an eligible rule for the selected BLE device for 45 seconds. Rule edits and observer changes clear pending events. Applying the rule requires confirmation and a fresh device observation; each write is followed by readback.

## 2025 model: hardware and review evidence

- [Xiaomi’s product notes](https://www.mi.com/redmi-monitors/g-pro-27u) place named gamut modes in the picture/color menu with precision local dimming off. Verify the same combination on the target firmware.
- Xiaomi lists 1080p 320 Hz as a monitor-side competitive mode and HDMI up to 4K 160 Hz. Record the connector, measured signal and recovery method for each test.
- OSD workflow references: [OSD review chapter at 13:55](https://www.youtube.com/watch?v=WoM0sTlYZOU&t=835s), [April 2025 OSD and measurements](https://www.bilibili.com/video/BV1zhLazjErY/) and [2025 picture settings](https://www.bilibili.com/video/BV1CRLqzNEcQ/).
- The [2025 device’s MIoT schema](https://home.miot-spec.com/spec/xiaomi.tv.rmonh1) lists audio and remote actions. See the [Xiaomi Home DP issue](https://github.com/XiaoMi/ha_xiaomi_home/issues/1646) for DisplayPort coverage.

The [MonitorSwitch companion](https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch/blob/244e1bc81e9948c7a91413be25c0b89a07ed07a4/android/src/com/monitorswitch/ble/MonitorController.java#L1158-L1202) reads backlight and source from saved settings and volume and mute from AudioManager. The desktop labels those as saved settings and system-audio readback respectively. Older untyped responses are labeled as matching device responses. The BLE operation log lasts for the current session. Stock ADB likewise reports the saved source. Use the monitor menu, panel or audible result to verify physical changes.

### Stock LAN volume targets and Windows rules

For a known REDMI G Pro 27U on a trusted LAN, the app now offers explicitly
confirmed volume targets within eight percentage points of the last observation.
The native transaction uses relative keys in one direction only, rechecks identity and volume before each,
and requires movement in the expected direction on readback. It has an eight
second operation budget, stops on ambiguity or overshoot, and never sends a
reverse key or replays a key. An interrupted result invalidates the on-screen
observation; any last-read figure is historical only.

A foreground, HDR or time event can stage one LAN volume action for the selected device. Apply it in the app after reviewing the target. Use a trusted LAN for this unauthenticated transport.
