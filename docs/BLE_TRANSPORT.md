# BLE transport preview

Reference protocol: https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch (independent implementation, no imported application code or binaries). Native Windows central adapter: btleplug 0.11.8. Use a separately provisioned, authorized companion implementing the existing custom UUID/AUTH/STATE protocol. This is not Xiaomi's stock Bluetooth interface.

- Explicit service-filtered 4-second scan, first adapter only, up to 64 candidates; no polling or background discovery. OS cache may include stale candidates; probe rescans and requires the exact selected address.
- Connect only after user selection/confirmation; reject already-connected targets; discover matching service/characteristics, require acknowledged write and notification/indication properties.
- One outstanding request, notification stream before subscribe, one newline-terminated frame, at most 512 bytes/64 notifications, five-second transaction deadline. Queued notifications invalidate the next request. The underlying protocol lacks transaction IDs; delayed same-command responses cannot be cryptographically associated. No retry.
- Native UI only AUTH + STATE. No persistent connection or control writes. Disconnect attempted after every probe. Timeout/cancellation cannot guarantee that OS operations stop immediately.
- VerifiedGatt wraps the existing authenticated Session + Controller, invalidating the session on any failed control or readback. Fragmented brightness/volume writes and no-replay behavior are tested against an in-process fake only. Physical profile binding and native write enablement remain future work.
- No bundled or downloaded privileged companion code; no MTK register writes. Future integration needs verified device identity, authenticated transport security, target firmware behavior, and native runtime/MTU tests.
