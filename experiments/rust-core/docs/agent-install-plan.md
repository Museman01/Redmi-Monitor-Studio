# Agent APK install plan

The D02 host contract stages the exact pinned Agent release bytes before
calling an injected signer verifier. Pin and signer approval are separate:
the pin checks the bundled APK size and SHA-256, while the verifier must
confirm the Android signature and report a single signer matching the
already approved certificate SHA-256. No certificate pin was established
from the local release metadata. Supply a signer approved through a separate
trusted distribution channel; the adapter never accepts a signer merely
because the verifier printed it.

A host implementation uses a verified Android SDK Build Tools
`apksigner verify --verbose --print-certs` executable, the same immutable
package snapshot in app-owned staging, a timeout and bounded stdout capture.
It accepts only a successful tool exit and the known verification/single
signer/digest fields from [the Android apksigner tool implementation](https://android.googlesource.com/platform/tools/apksig/+/85a854b038c28fa2b34eaee0ff34e67c164880ea/src/apksigner/java/com/android/apksigner/ApkSignerTool.java).
A timeout, output truncation, or unsupported report does not authorize install.

The host binds approval to the current owner-selected device, ADB server
generation and exact transport ID plus the independently observed installed
version of `com.silencelee.agent`. A missing package allows an install and a known older version
allows a replacement. Unknown, current or newer versions do not install.
The caller must invalidate the route on owner, selection, transport or ADB
server changes, never reuse a generation, and recheck the selected route and
observed package before dispatch. The driver receives only a typed request
with the same owned, verified bytes; it must not fall back to another
transport, substitute a path, downgrade, or run shell commands.

An opaque active lifecycle ticket can claim its Install slot only once,
including when verification fails. Cancel or finish that attempt using the
existing lifecycle recovery rules before beginning another. A new copy of
the same input snapshot cannot resurrect a spent claim. A claimed slot
cannot be advanced with the public unbound fixture Install event.

The plan is consumed at dispatch, which yields a non-copy receipt bound to
its original ticket and approved selection. Applying it requires fresh
post-run owner, route and signer evidence. A different or replaced attempt,
or an owner/transport change during the run, cannot receive the result.
Installed version may legitimately change during the run and must be
verified separately. A verified receipt of reported success advances only
the Install phase, not reconnect or restoration. Failure or unknown
completion never retries automatically. No default Desktop connection,
process runner, or physical-device action is added. Tests use synthetic
bytes and injected tool reports; the real Android tool and package were
not executed.

## ADB subprocess adapter

`agent_install_plan::adb_process` implements `InstallDriver` with a
fixed argument vector:
`-H 127.0.0.1 -P <isolated-port> -t <transport-id> install --streaming [-r] agent-v2.apk`.
Replace is only present on the approved upgrade path. The file leaf is
fixed and the supervisor must stage the exact received bytes privately;
no path argument comes from the device or user. The adapter rejects the
default shared port, clamps the operation and output through an explicit
bounded contract, consumes its single invocation, and emits no raw
failure output. See the [official ADB CLI reference](https://android.googlesource.com/platform/packages/modules/adb/+/refs/heads/main/docs/user/adb.1.md).

The production blocker is the verified subprocess supervisor. The CLI
can start a missing local daemon or replace one whose protocol version
differs, as shown by [the AOSP client](https://android.googlesource.com/platform/packages/modules/adb/+/refs/heads/android14-mainline-networking-release/client/adb_client.cpp).
A transport ID plus a preflight query does not prove that the same daemon
or route remains selected during a later process launch. The host must
provide a verified executable and dependencies, an app-owned private
daemon with generation/route reservation, and safe staging and process
cleanup. It must refuse shared or unverifiable daemons rather than start
a standalone command by pathname. No such process supervisor is installed
or invoked by this patch; tests use synthetic leases and subprocess results.
