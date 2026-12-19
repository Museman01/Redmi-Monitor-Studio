# Windows Agent credential reader

The opt-in Rust feature `windows-agent-credential-manager` adds a read-only
Credential Manager adapter. It has no Desktop startup or connection call site.
Creating the store performs no I/O; a lookup requires the current
owner-provisioned registry and the same selected endpoint and device ID. The
caller must run under the intended interactive user's logon token, without
impersonation.

The adapter calls [CredReadW](https://learn.microsoft.com/windows/win32/api/wincred/nf-wincred-credreadw)
only once per admitted lookup, using this derived target name:

```text
org.museman.redmimonitorstudio/GProAgent/v1/<device-id>/<port>/<canonical-host>
```

It requires an exact returned target name, a generic local-machine credential
(the current user's credential set, not a machine-wide user grant), zero flags,
and no credential attributes. Missing is distinct from unavailable or malformed.
The compatible V1 blob is:

| Field | Encoding |
| --- | --- |
| Marker | 8 ASCII bytes: `RMSGPRO1` |
| Host length | 1 byte, 1–253 |
| Port | 2 bytes, unsigned big-endian |
| Device ID | 32 lowercase ASCII hex bytes |
| Opaque payload length | 2 bytes, unsigned big-endian, 1–512 |
| Host | Exactly the declared number of bytes, canonical ASCII endpoint |
| Opaque payload | Exactly the declared number of bytes, no trailing data |

Endpoint and ID are parsed from the stored bytes and matched to the requested
scope. The native allocation is kept behind an opaque handle, with no payload
export or diagnostic logging; it is released through
[CredFree](https://learn.microsoft.com/windows/win32/api/wincred/nf-wincred-credfree)
on rejection or when the handle is dropped.

This is the new application's own format, not a parser for older entries or
another program's credentials. Provisioning must create a matching app-owned
record separately; this source does not write, enumerate, import, or attempt a
legacy lookup. The namespace and payload marker are not authentication or access
control against other programs running under the same user. A store result does
not establish live Agent identity or a trusted channel.

Verification uses scripted synthetic records. Windows checks compile this
adapter without reading an actual credential.
