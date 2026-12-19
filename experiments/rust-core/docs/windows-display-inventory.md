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

## Explicit interface correlation (typed ingress only)

Microsoft documents the CCD [monitor interface path][name], an exact-path
[SetupDiOpenDeviceInterfaceW][open-interface] lookup and
[SetupDiGetDeviceInterfaceDetailW][details] for obtaining the exposing device
node. They do not establish a documented raw binary EDID device-property
contract for that exact device node. The separately documented
[WMI raw EDID methods][wmi-edid] take a WMI monitor instance, and the examined
contracts do not specify an exact CCD-interface-to-WMI-instance mapping. No raw EDID
native reader was added; do not guess a WMI instance name, registry value, or
native numeric encoding. The locked windows-sys 0.61.2 bindings supply the
SetupAPI signatures, not a provenance contract for the EDID bytes.

The pure `selected` module accepts a caller's explicit target key and exact
opaque CCD interface spelling. A trusted provider must independently bind its
binary EDID observation to that interface and bracket it with complete CCD
captures. Multiple unrelated, attributable paths are allowed with explicit
selection; duplicates, competing aliases, unknown active paths, changes to
the selected target, forced or unavailable targets, and stale/out-of-order
data are refused. Captures are not atomic; a change and reversal between
observations cannot be ruled out. Property and saved bytes independently pass
the existing bounded EDID parser before comparing vendor/product only.
Typed inputs are a provenance contract, not authentication or OS access.
The existing native inventory, CLI and preview do not call this module.

[open-interface]: https://learn.microsoft.com/en-us/windows/win32/api/setupapi/nf-setupapi-setupdiopendeviceinterfacew
[details]: https://learn.microsoft.com/en-us/windows/win32/api/setupapi/nf-setupapi-setupdigetdeviceinterfacedetailw
[wmi-edid]: https://learn.microsoft.com/en-us/windows/win32/wmicoreprov/wmimonitordescriptormethods

## Exact interface enabled state (Windows source only)

`selected::read_selected_enabled` adds one documented, read-only property
query: [CM_Get_Device_Interface_PropertyW][cm-interface-property] retrieves
[DEVPKEY_DeviceInterface_Enabled][interface-enabled] for the exact caller-
selected CCD interface spelling. It uses one byte, checks the exact Boolean
type/size/value, and makes no fallback lookup, registry access, enumeration,
or retry. Errors and missing, ambiguous, forced, stale or changed selections
do not produce evidence. A trusted caller provides a complete CCD capture
before the operation and a fresh complete capture callback afterward. The
owner must already have authorized the selected interface and recheck the
current generation before consuming the result. The evidence exposes whether
the interface was enabled, not its path or authorizing identity; comparison
against a current selection checks its exact key and path.

An enabled PnP interface is **not** a monitor identity, connection guarantee,
EDID mapping, HDR/DDC capability, or authorization to perform any writes.
This does not change the existing raw-EDID limitation. Nothing calls the
native query by default. Validation uses injected in-memory selections,
captures and property results plus a Windows compiler check only.

[cm-interface-property]: https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_get_device_interface_propertyw
[interface-enabled]: https://learn.microsoft.com/en-us/windows-hardware/drivers/install/devpkey-deviceinterface-enabled
