# Desktop Agent dashboard integration

`desktop_agent_dashboard::with_exact_clock` is the Rust entry point for one
explicitly driven Windows/Desktop connection and read-only dashboard:

1. Create the owner on the same exact deadline clock used by the trusted
   transport adapter. No work starts at construction or app startup.
2. Install a revisioned provisioning snapshot. One snapshot feeds both the D01
   exact selection gate and scoped credential lookup. A newer snapshot always
   retires access, including unchanged or invalid replacement data.
3. In response to an explicit selection, call `connect` with the exact target,
   the trusted local store, and the actual authenticated provider. A saved
   selection, cached record, or parsed hello cannot stand in for a provider.
4. Use the returned opaque owner-bound receipt to call `refresh` or `latest`.
   The state, optional video signal, and optional sound-effect reads all use the
   same authenticated channel, exact clock domain, and selection generation.
   Unsupported, malformed or individually rejected optional reads are explicit.
   Mandatory or terminal failures abort the group rather than publish a partial
   snapshot or retain previous data. State must contain an explicit object.
   Signal uses the pinned Python Agent v3 `video.info` `hdrType`/`isHDR` contract.
   Expiry, cancellation and reselection retire both channel and result; none
   schedules retries or starts a replacement session.

The current projection exposes only parsed state volume, mute and backlight,
optional signal HDR, and negotiated sound-effect observations. These fields
are read at separate instants (only the state observation time is exposed).
They do not assert physical attachment, a
stable source, or broader picture/settings parity, and cannot authorize writes.
The cached result is borrowed from the serialized owner, with a local expiry
check, not a claim of present transport health. A later async shell must check
the receipt again at the publication boundary rather than cache copied card
values after the selection changes.

No production provider or Tauri IPC is registered by this change. A production
shell still needs verified account/provider composition, an exact-deadline
channel, and explicit owner event delivery for revocation and selection
changes. The current exact clock is single-owner, not a shareable Tauri-managed
state value; a future shell can keep it on a dedicated owner thread. There is
no fixture or unauthenticated fallback. The tests use only an in-memory store
and scripted driver, with no app, endpoint, registry, credential service,
desktop runtime, or physical display access.

## Desktop owner mailbox

The existing Connection panel has a separate Agent entry for explicitly
selecting a backend-provisioned endpoint. Candidate IDs are scoped to the
exact catalog revision; selection/cancellation also carry the exact mailbox
generation. A queue selection never proves authentication. The renderer
cannot populate the catalog, give the worker a raw address or credential,
or declare the selection ready. There is no configured provider at startup,
and the earlier ADB workflow and controls do not consume this mailbox.

An independently trusted worker can install or revoke one validated scoped
catalog and consume the current pending generation once. It separately owns
the exact-clock dashboard, credential store and authenticated provider.
The mailbox calls the existing dashboard and publishes last verification
only after its exact selected scope is validated and the mailbox generation
is still current. Failure, stale completion, replacement and canceled receipts
cannot advance a replacement selection. A worker must check scope and
generation before use and retire its actual dashboard on revocation, failure
or expiry; dropping the verification receipt clears its publication if it is
still current. The label is not a liveness probe, permission to control a
display, or a claim about physical hardware. No worker or native provider is
installed by this patch; it introduces no socket, discovery or retry trigger.
