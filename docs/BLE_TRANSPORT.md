# BLE transport preview

Reference protocol: https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch (independent implementation, no imported application code or binaries). Native Windows central adapter: btleplug 0.11.8. Use a separately provisioned, authorized companion implementing the existing custom UUID/AUTH/STATE protocol. This is not Xiaomi's stock Bluetooth interface.

- Explicit service-filtered 4-second scan, first adapter only, up to 64 candidates; no polling or background discovery. OS cache may include stale candidates; probe rescans and requires the exact selected address.
- Connect only after user selection/confirmation; reject already-connected targets; discover matching service/characteristics, require acknowledged write and notification/indication properties.
- One outstanding request, notification stream before subscribe, one newline-terminated frame, at most 512 bytes/64 notifications, five-second transaction deadline. Queued notifications invalidate the next request. The underlying protocol lacks transaction IDs; delayed same-command responses cannot be cryptographically associated. No retry.
- Initial diagnostic path uses AUTH + STATE. The opt-in numeric control path is described below; no persistent connection. Disconnect attempted after every probe. Timeout/cancellation cannot guarantee that OS operations stop immediately.
- VerifiedGatt wraps the existing authenticated Session + Controller, invalidating the session on any failed control or readback. Fragmented brightness/volume writes and no-replay behavior are tested against an in-process fake only. Physical profile binding remains future work; the separate numeric path below does not assume a model profile.
- No bundled or downloaded privileged companion code; no MTK register writes. Future integration needs verified device identity, authenticated transport security, target firmware behavior, and native runtime/MTU tests.

## Explicit experimental numeric operations

The native UI now offers an opt-in absolute BACKLIGHT or VOLUME change after successful probe. The selected address and token are explicitly confirmed each time. The authenticated session is consumed by a single numeric operation, verifies that the fresh pre-read matches the previous displayed value, refuses absent/stale fields, skips unchanged values and verifies readback after at most one write. Disconnect is attempted even on failure. No persistent connection or automatic retry. This is not atomic compare-and-set, cryptographic peer binding or verified physical output. The monitor-side companion remains a prerequisite, not bundled. Older read-only notes above describe the initial diagnostic stage, superseded only for this opt-in numeric path.

## Numeric batch

The desktop exposes staged backlight and volume sliders. Moving a slider performs no transport operation. Apply sends only changed parameters, at most one of each, with explicit confirmation and a fresh token. One scan/connect/authentication is shared by both writes. All expected values are preflighted before any write; each verified STATE supplies the next precondition. A mismatch, error, or coupled parameter change stops the transaction. Earlier confirmations are reported without implying rollback or current state. A successful result verifies all requested values in the final response. No background connection, token storage, retry, source switching or physical automation was added. For two changed settings the write transaction reduces two scans/authentications to one and four STATE reads to three. Actual latency depends on the companion, driver and BLE connection.

## Session-scoped numeric capabilities

The existing companion protocol defines normalized percentage ranges (backlight 1–100, volume 0–100; upstream Windows and macOS parsers accept volumeMax only when 100). These are protocol limits, not inferred hardware ranges. The native response exposes a range descriptor only when the corresponding field is observed. UI sliders derive limits from those descriptors. A successful authenticated read and disconnect issues one in-memory observation receipt, valid for 120 seconds, bound to address, lifecycle epoch and exact observed expected values. Scan/new probe invalidate it; apply consumes it before transport I/O, even on mismatch or failure. A successful readback issues a new receipt. The fresh authenticated preflight still checks actual state, and no token is stored. This is not cryptographic identity or atomic compare-and-set. No background polling or permanent connection. Other protocols require their own range negotiation; arbitrary volumeMax values are not assumed to be compatible.

## Explicit mute

Compatible companions that report a boolean muted state expose a staged mute
switch. Mute is always a separate transaction: changing volume on some
companions can unmute the display. The single-use receipt binds the observed
mute state to the selected address and epoch. After authentication the client
reads state again, sends at most one argument-less MUTE toggle, and requires a
fresh matching readback. Missing or changed pre-state blocks the write. A lost
or inconsistent reply requires a fresh read, never another toggle. As the
companion only implements a toggle, an external write between the pre-read
and command can race. No automatic rules, device installation or physical
interoperability claim is added.

## Explicit source selection

When the companion reports a recognized source, the desktop can stage an
explicit switch to DP, HDMI 1, or HDMI 2. USB-C may be displayed if reported but
is never offered or accepted as a target. The address, lifecycle, single-use
receipt and previous recorded source must match. After authentication a fresh
STATE must agree before the client sends at most one SOURCE command. Source
changes are standalone, are never retried by the desktop, and do not fall back
to ADB. The client verifies a new STATE after the command. A repeated selection
does not reactivate that input from an internal app. The companion reports the
last recorded external input, not live link lock or visually confirmed output.
Physical interoperability still requires an authorized monitor-side companion
and a smoke test. No monitor-side software is bundled or installed.
