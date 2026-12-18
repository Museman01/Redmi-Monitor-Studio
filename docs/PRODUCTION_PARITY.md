# 2025 REDMI G Pro 27U: production parity acceptance

Scope: all user-visible mock controls and modes. Production parity requires a real write path and verified readback on the 2025 monitor, where the simulated feature changes device state. Merely showing a control, writing a cached Android setting, or passing a fixture does not satisfy this. Synthetic targets, fault injection and mock event injection remain test tools, never production behavior.

| Simulated feature | Production path and acceptance |
| --- | --- |
| Backlight | Authenticated compatible BLE companion. Verify before/after readback and visible brightness, then restore. |
| Monitor speaker volume | Authenticated BLE companion. Verify readback and audible change, then restore. Not Windows master volume. |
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
