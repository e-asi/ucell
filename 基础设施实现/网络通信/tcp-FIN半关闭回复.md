# TCP FIN half-close and bounded reply drain

Receiving TCP EOF means the client closed its WRITE direction, not
necessarily that it refuses to READ the server's response. The
full-duplex Mio reader now emits ReadEvent::Closed while preserving the
accepted socket's WRITE half for an absolute 2-second grace interval.
Actor handlers can still enqueue a correlated response against the
original connection ID during this window.

The connection no longer receives new READABLE interest. Pending
writes progress independently via WRITABLE; after the deadline
the socket is closed regardless of further queued bytes to avoid
unbounded memory retention if a peer never drains its read side.
All unfinished send receipts are terminated and budget is refunded.

Fatal read errors do not receive the FIN grace. A loopback regression
test exercises client shutdown(Write) -> Actor Closed event ->
same-socket response -> client read of the reply.

This is SOURCE ONLY, not a tested OS-level guarantee. True graceful
drain also requires a configurable policy and close acknowledgements.
