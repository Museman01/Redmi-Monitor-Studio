# Cooperative Agent channel deadlines

An existing trusted provider can optionally wrap the **same already
authenticated** owned stream in `DeadlineChannel`. The provider remains
responsible for peer authentication, freshness, handshake expiry, and disposing
of the stream without reconnecting. This adapter never opens a socket and
neither parses secrets nor establishes trust. Do not feed an unauthenticated
stream or use plain hello as an authority.

The provider implements `TransportDeadline` on a stream that really can bound
the next read, write, and flush by an absolute instant in the bridge's
monotonic millisecond domain. Arming must return promptly and report missing
timeout support as an error. Do not reinterpret the absolute deadline as a
fresh timeout. The clock closure returns `None` when unavailable. The
adapter and bridge hand off monotonically ordered clock samples before each
send, before each ordinary reply frame and after reply decoding. A sample
behind either side’s last observed time is a terminal failure. Before the
bridge can publish a reply or keep the channel ready, it passes its response
timestamp back to the adapter, which compares it with the last sample taken
during I/O or while serving prefetched bytes. The adapter also checks the
absolute deadline before and after configuration and I/O. It keeps one input buffer across requests and
does not retry interrupted driver calls. Partial successful writes are bounded
by the length of one typed request. Failure is terminal for the bridge's
owned channel. The legacy raw send hook refuses all bytes in this adapter.

The bridge's typed ordinary requests contain only its existing read verbs.
They are not authorization on their own. A driver that blocks indefinitely or
claims to configure a timeout without really doing so cannot be fixed or
preempted by this wrapper. An I/O operation may already have transferred bytes
when an overdue result is invalidated, but the adapter will not arm another
operation for that deadline. No native transport or credential store is
implemented; tests use only scripted in-memory streams and clocks.

## Exact-driver handoff (inert)

`ExactDeadlineClock::bridge` and `ExactDeadlineClock::wrap` use one
owner-supplied clock, identified by a private domain token rather than by
comparing numbers from two unrelated clocks. The bridge rejects a mismatched
domain (including an exact driver on a legacy bridge) before enabling reads.
The wrapper consumes and preserves the provider's prior attestation; it does
not verify or manufacture it. The provider must still own the precise
authenticated logical stream, with no aliases or discarded handshake
prefetch. Wrapping raw TCP does not preserve authentication or security
properties implemented by another logical stream over that socket.

An injected `ExactDeadlineDriver` gets a single-use budget at each read, write,
or flush. It must honor that absolute end throughout dispatch and any internal
wait, and refuse an unsupported operation. `remaining()` checks the same clock,
fails on zero or expired budgets, and never restarts the operation budget.
The adapter also checks before and after dispatch and retires the channel on
failure. These checks reject a late result, but cannot interrupt an
uncooperative driver or undo bytes that were already transferred.

The Rust stdlib's [TCP read](https://doc.rust-lang.org/std/net/struct.TcpStream.html#method.set_read_timeout)
and [write](https://doc.rust-lang.org/std/net/struct.TcpStream.html#method.set_write_timeout)
timeout options take relative durations. A scheduler delay between setting
one and starting the I/O would extend the intended absolute budget; those
options also do not establish a flush or authentication contract.
[Rust documents](https://doc.rust-lang.org/std/net/struct.TcpStream.html#method.try_clone)
that options propagate across cloned handles, so ownership of one Rust
handle would not prove exclusive access. There is deliberately no bare
`TcpStream` implementation, connector, credential handling, or default wiring.
The exercised driver and clock are entirely in-memory.
