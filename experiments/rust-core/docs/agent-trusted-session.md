# Trusted Agent v3 session bridge

This library binds the selected provisioned endpoint and Agent ID to an exact
local credential lookup. It then passes the opaque handle to a **mandatory
trusted provider**. The provider must attest to the peer and ownership of the
same returned channel before the bridge validates the negotiated hello. No
actual provider, cryptographic implementation, socket, credential backend or
CLI path is included. In particular, a plain Agent hello or the server's
acceptance of client credentials alone is **not** trusted peer attestation.
Production cannot wire this bridge until it has a separately trusted way to
establish that property; it must not weaken the contract for compatibility.

Selected generations must strictly increase. The owner must retire selections
and re-authorize on routing, record or authorization changes. This bridge does
not observe platform storage or send itself revocation notices. Only the exact
current selection can attempt establishment, once. Timeout, expiration, a
regressed clock, malformed input, EOF, or unmatched-frame exhaustion fails
closed with no automatic reconnect or fallback. Transport I/O must itself
enforce the supplied absolute deadline across send and read; the bridge checks
one injected monotonic clock throughout but cannot interrupt a blocking
provider.

Ordinary ping, state, video information and sound effects plus the one fixed
global last-input key are available. The renderer has no Agent write route;
arbitrary keys and subscriptions are not exposed. Advanced video and audio reads require explicit advertised
capability. The desktop distinguishes a saved input hint from active input
by checking desktop status before and after the setting lookup. A supplied non-object caps value is rejected.
The bounded inbound decoder handles LF/CRLF and propagates matched payloads
without changing their number spellings. At most 16 unmatched frames may be
passed before the matching response; terminal errors retire the channel.
Returned observations carry controller instance, selection generation, scope,
request ID and observation tick. The ownership check helps prevent stale or
sibling data from painting the current UI; it is not proof of current peer
health, hardware effects, or ordering relative to newer captures.

## Pinned references and intentional differences

- GProCopilot v1.0.6, MIT, commit `6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`,
  copyright (c) 2026 silenceLee; see `third_party/gprocopilot/LICENSE`.
  `AgentClient.swift` (Git blob `3a6918531ba169c96895af9752f6c05276eda468`)
  and `AgentTransport.swift` (`123e904c2220f1e1f6041ad721e466a64c0a5fd1`)
  corroborate the v3 hello, authenticated-before-request barrier, request IDs,
  two-second request default and ordinary response framing.
- Python commit `46e01939865c12c9ce733152e87494bf2f5403b5` persisted wheel
  `redmi_monitor/gprocopilot.py` Git blob `d1a14e6a33778e9b669ea9703a87521e7db94362`
  corroborates strict identity/hello shape and bounded newline parsing. The
  existing fixture client keeps its legacy defaults; this bridge intentionally
  requires explicit capability advertisement for optional reads. It is
  synchronous and single-flight, not the asynchronous Swift/Python client.
  No event delivery, discovery, provisioning, pairing, fallback or platform
  integration is ported by this module.

The Windows desktop mailbox constructs the clock, selected-scope credential
source, and adapter on one worker thread. This allows the Windows Credential
Manager handle to stay on its owning thread and preserves the full endpoint
plus device ID for each lookup, without translating it to an ID-only lookup.
The default app still starts with no external provider and an empty catalog.
An installed client key is not peer verification or write authorization.

The backend-only settings transaction supports backlight, native volume, and
external input. It takes fresh state, requires an explicitly qualified driver
and a local operation grant for the exact target, and treats ACK as transport
acceptance only. It separately reads state after the ACK and confirms only
matching values. Source switch additionally requires its advertised capability
and the pinned settle interval. A refused or uncertain write is never retried.
The shipping desktop does not install the write authority, and has no renderer
IPC for this operation.

Only fictional, in-memory Rust fixtures exercise the provider boundary; they
do not establish interoperability with a physical device or verify any
native transport, credentials, system clock, or deployed updater.

### Native client phase composition

The opt-in Agent provider runs the existing documented Agent client proof on the
same independently verified transport as hello, ACK and ordinary protocol
requests. One deadline covers the opening exchange and client authentication;
frames are bounded and never dispatched to an alias or retry connection.
The Windows worker can compose this with its exact-scope Credential Manager
lookup. Only an explicitly tagged `AGV3KEY1` payload of exactly 32 key bytes can
be consumed as client credentials; existing opaque payloads are not reinterpreted.
The account-owned handle will not yield the material to a different endpoint or
selection. The product still needs a trusted transport implementation and an
authorized enrollment path before this can connect to any real device.

The optional TLS connector uses rustls with a privately provisioned trust
anchor, an exact expected DNS name and a fixed socket address. The named
dedicated Agent endpoint or relay must already be owner provisioned and
restricted to the exact target; it establishes no trust in a separate,
unverified downstream leg. There is no platform-root or cleartext fallback.
The standard TLS handshake is checked before the client material is released,
and each network step uses the same absolute budget. This connector is
read-only above the client handshake, and the default build does not auto-load
any route, trust anchor or credential. Loopback tests use throwaway certificates
and do not touch monitors.
