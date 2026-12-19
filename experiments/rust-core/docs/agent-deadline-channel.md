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
