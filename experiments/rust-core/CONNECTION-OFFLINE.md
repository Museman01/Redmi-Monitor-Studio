# D01: Offline connection controller

This library module models the connection card lifecycle against synthetic
observations. It is not a scanner, connector, authentication mechanism, or
permission decision for a real LAN. It is not wired to the CLI or to the live
production transport. In particular, `Ready` means the current fixture reported
the expected scope; it says nothing about the identity of a network peer.

## Caller contract

1. Construct a `Controller` and install a strictly newer, trusted **local**
   authorization snapshot. Merely having a saved address or canonical endpoint
   is not authorization. Provisioning is an exact one-to-one device ID/endpoint
   binding; duplicate, absent, stale and invalid authorization cannot issue an
   attempt. Revision numbers order snapshots only; the caller must explicitly
   replace an invalidated snapshot. The controller does not infer freshness
   from elapsed time or query an authorization service.
2. Only on an explicit owner selection, pass the scope and whether it came from
   manual or saved input. For manual entry, validate the bare host and separate
   port with `agent_identity::Endpoint::new` before constructing the scope.
   There is no startup restore, fallback to another target, or automatic use of
   discovery hints.
3. Feed `Attempt` to an in-memory fixture, and return its observation tagged with
   the exact attempt ID. Use one monotonically nondecreasing millisecond clock
   for `select`, `tick`, `complete` and `interrupt`. The controller issues each
   attempt once; consumers must not repeat a cloned request. Only the current
   ready session ID can report an ordinary interruption or an evidence failure. Cancellation, new
   selection and new provisioning retire older handles; duplicate/foreign
   callbacks are ignored without advancing the clock. A late success does not
   revive an expired attempt. Negative endpoint or authorization evidence from
   the timed-out attempt can still veto its queued retry until a retry explicitly
   starts or that attempt is retired; a stale, foreign or superseded callback
   cannot veto work.
4. For ordinary failures the waits are 3, 8 and 20 seconds; each attempt has a
   five-second deadline. A tick launches at most one attempt, never catches up
   a batch. This budget is per explicit selection and is not replenished by
   an intermediate success. Exhaustion requires another explicit selection.
   A bad/mismatched endpoint or invalid/stale authorization does not retry.
5. `fixture_candidates` is a pure presentation helper over supplied rows:
   malformed entries are omitted, duplicate canonical addresses/ports collapse,
   then exact saved endpoint is first, followed by numeric IP and canonical DNS
   order with port tie-breaks. Results do not modify authorization or controller
   state. No subnet enumeration, probes, DNS, OS path events or host discovery.

## Provenance and verification

Rust base: PR #108 merge `e571f3786b5f58158bafc54e21f1c32a6765eb97`.
Upstream design reference: silence1422/GProCopilot
`6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`, copyright (c) 2026 silenceLee,
MIT (`third_party/gprocopilot/LICENSE`). Relevant Swift blobs:
`ConnectionCoordinator.swift` `da63dd098c94c77c532d570642803ab5e4e34b27`,
`MonitorConnectionCard.swift` `462fb6c1c9d721e86f36b421c035abb325eb84b1`,
`LanMonitorScanner.swift` `a2f84d4c7d466801f68d0dc2abb8b5dbd06662fd`.
The numeric ordering and reconnect delays are adapted as fixture policy; the
upstream scan, path recovery, setup, device upgrade and saved startup workflows
are deliberately not ported. Python preview `46e0193`,
`redmi_monitor/gpro_live_read_fixture.py`, provides the injected, exact-endpoint
fixture pattern. No real ADB, OS integration, credential access or hardware was
used or verified.

From the repository root:

    cd experiments/rust-core
    CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 CARGO_PROFILE_TEST_DEBUG=0 \
      cargo test --offline --locked --test connection_controller
