# Windows Agent credential source seam

The opt-in `windows-agent-credential-source` feature supplies a portable
contract, not a Windows Credential Manager backend. The GProCopilot
`6786a876f9ee5fbd31fbb037bb026ab93da6ca9d` provenance in `agent_identity`
establishes per-device lookup and returned ID validation from its Swift
source, not a Windows target namespace, entry type, or serialized metadata
layout. No target string, credential format, or native read is supplied.

A future caller binds the adapter to a trusted, account-local provisioned
scope. `WindowsAgentCredentialStore::lookup` requires both the exact requested
endpoint/ID and the caller's latest owner-approved registry; unknown pairs and
stale bound keys cause no source read. The adapter does not implement the
legacy ID-only store trait. The typed projection validates the stored endpoint
and ID rather than fabricating them from the key; both must match.

Only `PendingWindowsAgentCredential::release` can unwrap a Windows handle.
It consumes the pending result and rechecks the latest owner-approved
registry and current selection without a new read. Rebuild the adapter and
registry after configuration changes. The caller must supply the latest
authoritative snapshot at each boundary; a stale registry or a
remove/re-add of the identical pair cannot be detected by matching scope alone.
This is not authentication or continuous revocation after release.

Before adding any native backend, verify from app-owned Windows provisioning
source the exact target derivation, credential type, encoding, version, byte
limits, and independently stored endpoint/ID fields. Reject unknown or
ambiguous formats; never infer them from Swift or probe candidate targets.
Use an explicitly authorized program in the intended current-user logon
session. If the provisioning source establishes use of `CRED_TYPE_GENERIC`,
use one exact named [CredReadW](https://learn.microsoft.com/windows/win32/api/wincred/nf-wincred-credreadw)
call with that type and zero flags. Map only `ERROR_NOT_FOUND` to absence;
redact all OS diagnostics. On success, immediately place the returned single
allocation under one owner that calls
[CredFree](https://learn.microsoft.com/windows/win32/api/wincred/nf-wincred-credfree)
exactly once, including validation failures and target changes. Its embedded
pointers are not separately owned. Check lengths and nulls before accessing
any admitted fields, with an app-specific bound no larger than the applicable
[CREDENTIALW](https://learn.microsoft.com/windows/win32/api/wincred/ns-wincred-credentialw)
limit. Pass only an opaque owned handle onward, without copying, displaying,
or exposing secret bytes. Keep the native feature disabled by default; the
current lockfile pins `windows-sys` at 0.61.2. No enumeration, fallback,
writes, private files, network, or CLI wiring belong to this seam.

Offline verification:

```sh
cargo test --offline --locked --features windows-agent-credential-source --test windows_agent_credential_source --test agent_identity
cargo test --offline --locked --features windows-agent-credential-source --doc windows_agent_credential_source
cargo check --offline --locked --target x86_64-pc-windows-gnu --features windows-agent-credential-source --lib
```
