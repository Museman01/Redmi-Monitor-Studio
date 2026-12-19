# Agent v3 client proof

The opt-in `agent-client-proof` feature implements the client proof. It follows the pinned portable reference (commit
`46e01939865c12c9ce733152e87494bf2f5403b5`): validate the v3 device
and 32-byte nonce, compute HMAC-SHA256 with the provisioned client key using
RustCrypto `hmac` 0.12.1, and send one newline-terminated
`{"t":"auth","proof":"<lowercase hex>"}` frame. Only an explicit Boolean
`ok: true` permits continuation. Hello and reply must each fit in 4096 bytes
including the newline; ambiguous JSON is rejected.

An independently authenticated transport supplies the exact selected peer,
generation, expiration and hello on the unconsumed logical channel. The
provisioned token and caller's current selection must match that scope and
generation. The exchange borrows the frame synchronously, retains stream
prefetch, and must enforce the same absolute deadline during all I/O. It
returns the ready phase of that same channel, never a new connection. The
adapter preserves the earlier peer attestation, expires at the earlier of
the original attestation deadline and the operation deadline, and never
retries. On an error the owned stream is discarded.

Neither the nonce, the hello, the client proof nor the Agent's Boolean reply
authenticates the peer. The token source and independently verified
transport are still separate integrations. Owned token/frame/digest buffers
are cleared on the relevant drop or completion paths; there is no guarantee
about copies elsewhere or the library's internal state. No live credentials,
network or Desktop call site are used by the synthetic tests.
