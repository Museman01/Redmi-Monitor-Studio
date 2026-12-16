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
