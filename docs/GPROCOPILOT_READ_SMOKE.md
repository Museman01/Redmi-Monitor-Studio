# First monitor read: already-paired device

This is a separate acceptance checkpoint for the Python port, not a write trial. It only applies when an operator knowingly chooses a monitor that already has working pairing on their trusted LAN.

1. In the repository, run `python -m redmi_monitor.gpro_live_read`. Use the normal window, not `--smoke-fixture`.
2. Enter the known private IPv4, Agent port, expected device ID and existing token directly in the local application. Keep the token, address and ID out of chat, screenshots, issue reports and shell arguments.
3. Confirm the input and signal mode on the display's own status page without changing them. Connect once, then visit Overview, Display, Audio, Gaming and Ambient Light. Compare observable fields against the monitor status. Mark unsupported or missing values as unknown.
4. Disconnect. Confirm old readings disappear. Close the window. If pairing, identity, disconnect, or any required value is uncertain, record where it stopped rather than improvising a new pairing or retrying against a different address.

## Record

The read screen offers **导出脱敏读数** after a successful scoped read. Clicking it lets you pick a new local JSON file; disconnects and page changes clear the available export. It does not send a report or overwrite files. To complete an operator comparison, save only the tested commit, model identifier, firmware, current input/signal, compared fields with pass/unknown/mismatch, and whether disconnect was observed. No serial number, pairing data, local endpoint, or raw logs. Matching Agent ID and an accepted session aren't independent evidence of the physical model.

- **XMI27B3 (2025):** record read-only results for the tested unit and firmware. Do not infer write compatibility.
- **XMI3009 (2026), firmware 1.0.1.33:** upstream reference for a later separately authorized write trial. This checkpoint is read-only on this model too.
- **Other or unconfirmed revisions:** stop before treating the device as supported. A successful `--smoke-fixture` is offline evidence only.

The fuller project gates are in [acceptance criteria](GPROCOPILOT_ACCEPTANCE.md).

## Use the terminal if Tk is unavailable

On the authorized monitor's LAN, run
`gpro-copilot inspect --host PRIVATE_IPV4 --evidence audio`.
Enter the already paired 32-character lowercase hexadecimal device ID, then
the token, at the hidden local prompts. The ID and token do not go into the
command line or report. If hidden input is unavailable, use an interactive
terminal or the desktop window; the inspector will not accept echoed input.
The legacy `--device-id` option still works, but puts the ID into the command
line. The terminal command still takes the private address as an argument; use
the desktop window if you also want to keep that address out of command history.
This does one scoped read and prints an allowlisted v1 report for the comparison
below; it does not discover, pair, change settings, or verify the physical
device independently. Save only the report as a UTF-8 JSON file if needed.

## Compare a saved snapshot offline

When an operator has already saved the read-only report and independently
noted displayed values, save those observations as a plain local JSON object
(for example, `{"volume": 40, "muted": false}` for Overview or Audio). Use one
of the selectable fields in the saved report and preserve JSON types; skip
values the operator could not observe independently.

```sh
gpro-copilot compare-read --report read-report.json --expected manual-observations.json
```

The command compares only the explicit fields without modifying either input.
The JSON `comparison` field is `mismatch`, `pass`, or `unknown`. Exit 0
means the comparison ran, not that values agreed; exit 2 means invalid input. Agreement is not hardware proof:
the command accepts saved files and cannot establish their origin, physical
identity, or that the operator observed the values on the display. Use files
on a local drive. No connection, discovery, or write is made to a monitor.

The Display page shows hue, sharpness, dynamic definition and the configured
gray-to-gray response-time mode when the Agent returns values in the original
option ranges. A response-time mode is not a measured response latency.

The Ambient Light page shows the monitor's operator brightness levels 1–15.
V1 comparison files still use the original Agent value 0–14; subtract one
from a separately observed level if recording it as an expected value.
Unavailable or out-of-range dependent values are not shown or inferred.

Overview and Audio can show the native volume scale's reported maximum, not
a percentage. Overview can compare the two backlight settings from the same
Agent state response; matching values are not proof of actual screen brightness.
If either side is unavailable, it does not substitute a value from a different
read. These diagnostics are not included in the v1 evidence report.

Audio distinguishes an Agent that did not advertise sound-effect reads from
an advertised sound-effect read that failed or was incomplete. Basic volume
and mute can still be shown. No sound-effect command is sent without the
capability, and the distinction does not change v1 evidence fields.

The installed inspector distinguishes a timeout, unverifiable Agent identity
or pairing, invalid or unsupported replies, and connection failure. It does
not expose raw peer errors or claim which specific pairing field was wrong.
