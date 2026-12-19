# D04: opt-in Windows display inventory boundary

The `windows-display-inventory` Cargo feature exposes a library-only
boundary, with no CLI or fixture preview caller. The native entry point is only
compiled on Windows; its output is not an identity or a prerequisite that
authorizes writes.

- Native code calls [GetDisplayConfigBufferSizes][sizes] and
  [QueryDisplayConfig][query] using only active paths. It caps allocation at 64
  paths and 256 modes with up to three sizing attempts for buffer races. It
  performs two bounded reads, rejects observed differences or a slow capture,
  and never reads or interprets mode union data. The reads do not guarantee an
  atomic topology snapshot.
- For an active, available, non-forced path, it requests
  [DISPLAYCONFIG_TARGET_DEVICE_NAME][name] for that adapter LUID and target ID.
  An unavailable active path can be transient ([target docs][target]); none of
  these keys is a persistent identity. The `edidIdsValid` [bit][flags] is
  necessary for exposing raw CCD codes. No friendly name, monitor path, serial
  number, registry contents or OS-setting operations are exported or used.
- D04 comparison uses exactly one fresh, active, available, non-forced row from
  a complete trusted capture; the caller must not filter away other paths.
  The source must have bound its normalized four EDID identifier bytes to that
  target at capture time. Do not use user-supplied or persisted inventory rows
  as trusted evidence. The Microsoft target-name documentation does not specify
  the two native fields' byte order, so this patch retains the raw CCD values
  as opaque and **does not compare native rows with saved EDID**. It does not
  try both byte orders or extract a model identifier from a friendly name.
- Matching normalized bytes against D04's validated saved binary EDID asserts
  only vendor/product agreement. It does not establish that the saved EDID
  came from this unit, that the live link still exists, or that commands are
  safe to route. Missing, stale, disconnected, forced or ambiguous data do not
  yield agreement. The test program uses synthetic rows only.

Validation commands, offline with available locked crates:

```sh
cargo test --locked --offline --features windows-display-inventory --test windows_display_inventory --test identify_edid
cargo check --locked --offline --lib --features windows-display-inventory --target x86_64-pc-windows-gnu
```

[sizes]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getdisplayconfigbuffersizes
[query]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig
[name]: https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_target_device_name
[target]: https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_path_target_info
[flags]: https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_target_device_name_flags
