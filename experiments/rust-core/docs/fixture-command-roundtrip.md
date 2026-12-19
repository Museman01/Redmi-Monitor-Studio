# Offline command round-trip drill

With Rust 1.85.1, run from `experiments/rust-core`:

```text
cargo test --locked --features fixture-command-roundtrip --test fixture_command_roundtrip
```

The feature exposes only closed, built-in scenarios for fictional backlight
and volume commands. No flags are added to the executable. The drill starts D11's serialized
reducer attempt, prepares its typed ordinary Agent v3 request for inspection,
then optionally supplies a correlated fictional ACK and a distinct fixture
capture. Neither the prepared frame nor the ACK changes the fixture. The
matching and mismatched capture values are independently authored in the drill.

An accepted ACK leaves the prior projection unchanged. A readback captured
before ACK or supplied by another scope is ignored, even if its value matches.
Resetting the scope invalidates prior results. A fresh unchanged capture ends
unverified; D11 clears its projection for that field. A fresh differing capture
can update the projection with the actually observed fixture value but reports a
mismatch, not successful application of the request. Unknown synthetic
capability and request scope mismatch block preparation.

In the desktop fixture page, the explicit **Volume drill** sends a fixed
scenario name to its own fixture IPC command. Rust prepares a 48-step
volume request from a 26-step baseline and the baseline's known mute state.
The scripted ACK echoes 48 but does not alter the observation. The drill
prepares and checks a separate synthetic state read with its own request ID,
then accepts only a matching reply whose decoded state has a 100-step
maximum. A matched 39 is shown as a mismatch, and a wrong reply ID is
unverified even if it contains 48. The UI reports the requested and observed
values separately; this drill does not verify a mute change. Do not infer
behavior on devices with other native volume scales from it.

Nothing here establishes real identity, capability, or authorization. There is
no live session, socket, device, background task, retry, or arbitrary frame input.
