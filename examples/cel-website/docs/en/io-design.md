# I/O and distributed communication

## Managed I/O execution

The public library wraps system primitives with typed arguments, results, and suspension effects. The runtime checks permissions, reserves operation capacity and predicted bytes, then hands work to a driver. An execution segment receives a wait ticket and yields. Completion must match the wait registry before resuming the turn.

| Facility | Responsibilities |
| --- | --- |
| Timers | Monotonic deadlines. Expiry races with cancellation and owner retirement. |
| Blocking files and DNS | Managed host workers bound queued, running, and completed-but-undelivered operations. |
| TCP | Platform reactors use `epoll` on Linux, IOCP with `AcceptEx` on Windows, and `mio` on some paths. An operation buffer remains valid until the kernel completes. Shutdown fences admission. |
| Framing | Length-prefixed and line frames are application boundaries above the stream. Partial operations and cancellation follow each framing API's alignment and retirement contract. |
| TLS and HTTP | TLS owns handshake, authentication, and encryption. HTTP/1 header reads and parsing share the header budget. HTTP/2, HTTP/3, and WebSocket apply their own session and length contracts. |

Backpressure includes completed operations awaiting delivery. Handles belong to their runtime domain. Use the designated APIs to transfer operation control or ownership.

## Discovery, identity, and connections

`cel-noded` retains per-host name, endpoint, and lease records. Business peers resolve an endpoint and perform a separate TCP handshake for node identity, generation, and admission. The cookie authenticates the node link. Application TLS has its own connection and trust settings.

Heartbeats track active peers. A rediscovered name can denote a new generation, requiring clients to resolve exports again. Old routes, waits, and completions retire under their generation. Local development mode is for loopback demonstrations. See [network service examples](../services/network.md).

## Requests, replies, and flow control

The inner actor codec uses `CELACT06`. Export and handler names share a `MAX_NAME_BYTES` cap of `u16::MAX`. The transport frames messages and adds routing information. Clients encode values after checking export and schema. Receivers validate shape, length, and capabilities before admission. Replies match request identity, session generation, and a local wait.

Each direction tracks frame and byte credit. Replies have reserved capacity so a full request queue does not prevent completion. Aggregated writes preserve the applicable per-connection order. Applications that span connections must track their own causal requirements. In-flight calls on disconnect can have unknown business outcomes, so retry relies on the application contract.

Remote refs identify an exported actor and its node. Business values can cross the wire if encodable. Socket, table, and lock handles remain local. Monitoring, links, and business requests have separate identities and lifetimes.
