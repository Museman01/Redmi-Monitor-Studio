# Offline Agent state replay

Enable the non-default `offline-agent-replay` library feature. The
`offline_agent_replay::replay_state(hello, responses)` entry point takes
literal bytes for a fictional Agent v3 hello and response stream. The fixture
uses `monitor.invalid:9911` and its documented fictional device ID. The
provider, store, and channel are private, single-use values; the channel
holds only an in-memory cursor and accepts only the expected ordinary
`state` request. Nothing resolves names, opens a transport, reads credentials,
or updates hardware. Existing CLI behavior is unchanged.

The existing trusted-session bridge checks fixture scope and hello, issues
the state request, and uses the bounded inbound reader. The accepted body
then goes through the existing basic audio decoder and Overview projection.
Native volume steps, mute, and canonical backlight are separate from the
Xiaomi backlight diagnostic. The diagnostic is never promoted when
canonical backlight is unknown. No source, settings, HDR, attachment, or
connection facts are synthesized. Malformed envelopes, negative replies,
and a missing matching reply do not produce reports. A valid partial object
only contributes valid fields; replay does not retain previously seen values.

A result retains the accepted raw object and its fixture scope, generation,
request ID, and synthetic tick. Raw numeric tokens are preserved, except
that the reader already maps absent/non-object reply bodies to an empty
object. A replayed observation is not actual peer authorization, device
connectivity, or evidence of live freshness. This feature has no mechanism
for wiring its fake provider to production.

The integration tests contain literal example frames. Run them with
`cargo test --offline --locked --features offline-agent-replay --test offline_agent_replay`.
