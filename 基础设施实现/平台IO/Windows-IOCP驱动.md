# Windows IOCP native TCP full-duplex backend — source milestone

Working branch: `feature/runtime-s0`. This design describes the new
Windows-only `ucell_io::windows_iocp::IocpWriter` and
`ucell_net::{IocpWriter, iocp_actor}` surface.

**Verification status:** source committed only. No Windows compilation,
network integration execution, test results, sanitizers, QPS
measurements or production robustness certification.

## What is actually implemented

- Creates a private Windows I/O completion port using
  `CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 0)`.
- Associates connected `std::net::TcpStream` sockets with that port.
  Socket identity is monotonically increasing; registered socket
  quotas and in-flight quotas are independent.
- `IocpWriter::send` and `IocpWriter::recv` create separate
  strict `OperationTable` tokens and a stable, heap-owned `IoContext`
  for each `WSASend` / `WSARecv` request. The neutral public alias
  `IocpTransport` exposes the same full-duplex implementation.
- The first context field is an `UnsafeCell<OVERLAPPED>`; it also
  owns a stable `WSABUF`, an `Arc<TcpStream>` and direction-specific
  bytes. `WSASend` retains an immutable `KernelBuffer` (`Arc<[u8]>`);
  `WSARecv` instead has an exclusively owned, kernel-writable
  `Box<[u8]>` and a persistent `UnsafeCell<u32>` flag value. The
  OperationTable records receive capacity WITHOUT aliasing this
  mutable native allocation through the immutable send-buffer Arc.
- Immediate success from `WSASend` or `WSARecv` is NOT the final
  completion; neither is `WSA_IO_PENDING`. The single IOCP port
  handles both directions, with no buffer or CodeImage release until
  its final `GetQueuedCompletionStatus` packet is dequeued.
- A synchronous definitive rejection (non-Pending WSASend error)
  removes the context under the submission lock and calls the unsafe
  `submission_rejected` path only after releasing that lock.
- `poll_kernel(timeout)` uses `GetQueuedCompletionStatus`. It
  validates the exact nonnull OVERLAPPED pointer, records the
  `IoDirection` and optional completed receive bytes, then calls
  `unsafe OperationTable::acknowledge_async` under the same driver
  mutex used for cancel/stop. Only after final acknowledgement does
  it release the native context. `IocpEvent` is a typed completion
  with `token`, `direction`, `ConfirmedCompletion` and `received`.
  `IoResult::Bytes(0)` for a successful receive identifies TCP EOF.
- The OperationTable retains definitive final notifications when a
  short buffer inspector is still active. Its bounded ready FIFO
  defers delivery until the last inspection exits.
- `cancel(token)` requests cancellation with `CancelIoEx`; it does
  not release any memory or claim the request was canceled. Normal
  write completion can win the race. ERROR_NOT_FOUND is not treated
  as authoritative completion.
- `stop()` closes admission, snapshots the remaining operations
  and requests cancellation of all in-flight OVERLAPPED requests.
  `drain_until(timeout)` dequeues OS packets, returning both the
  pinned completion capabilities and a `drained` status. On an OS
  dequeue error, `DrainFailure` carries ALL results already
  acknowledged during that drain, so errors cannot silently discard
  native-owned business responses.
- Dropping an undrained IocpWriter is an exceptional fail-closed
  path: it intentionally leaks remaining heap-stable OS contexts
  (and OperationTable retains native CodeImage pins) rather than
  releasing memory the kernel may still touch.

## Correct Host-side completion routing

One or more dedicated Host I/O threads, **never Actor scheduler
workers**, call `poll_kernel` and then drain `try_take_ready`.
An Actor-compatible adapter is provided:

`ucell_net::iocp_actor::try_forward_one`

It consumes an acknowledged completion, executes a native Guest
mapper under the completion's Callback-classified image pin and
submits `PinnedResource<Message>` **as the mailbox value itself**.
The image therefore remains resident while the converted message
waits, runs inside the Actor handler or executes guest drop glue.

If the Actor mailbox is full/closed/stopped, `ForwardError::Admission`
retains the entire original `PinnedResource<Message>` and its image
pin. The Host can retry the original message using
`iocp_actor::retry_pinned`; it MUST NOT rerun the already dispatched
callback, which might cause duplicate side effects.

## Full-duplex receive, ordering, and connection close

A native recv must call `begin_async_receive_pinned(capacity,pin)`
rather than `begin_async_pinned(vec![0;capacity],pin)`. This avoids
duplicating the entire receive buffer and ensures no Rust immutable Arc
aliases the kernel's writable memory. The IOCP context owns the
`Box<[u8]>` until the final GQCS packet, then converts the owned buffer
into `Vec<u8>` using its observed byte count.

The transport enforces one in-flight send and one in-flight receive per
socket to avoid competing WSASend/WSARecv calls from multiple threads
reordering a TCP byte stream. **Different sockets** can be serviced
concurrently by the same completion port.

`unregister(id)` closes admission to the socket but lets already
accepted operations finish. `close_socket(id)` additionally requests
`CancelIoEx` for all in-flight send and receive operations on that
socket; it never treats a successful cancellation request as a final
OS completion. Underlying socket Arc owners survive until the final
completion is dequeued.

`IocpEvent::dispatch` passes operation token, direction, completion
and optional owned receive bytes to a guest mapper while maintaining
the old CodeImage pin. The resulting `PinnedResource<Message>` enters
the Actor mailbox as a single value. Completion fanout and typed
receive payloads must not be split into unpinned fields.

## Core lifetime/lock order

```text
Host registers socket
    |
    v
begin_async_pinned -> arm_async -> retain_kernel_buffer
    |                                     |
    |                           SendContext { OVERLAPPED, WSABUF,
    |                                        KernelBuffer, Arc<Socket> }
    v                                     |
WSASend (while in-flight map is locked) --+
    |  immediate success or WSA_IO_PENDING
    |  NEVER complete here
    v
GetQueuedCompletionStatus (outside the map lock)
    |
    v
Remove registered context under mutex
    |
    v
OperationTable::acknowledge_async (final OS proof)
    |
    v
Drop kernel context; wait for BufferLease if needed
    |
    v
OperationTable ready FIFO -> ConfirmedCompletion{Callback ImagePin}
    |
    v
PinnedResource<ActorMessage> -> Actor mailbox -> Handler -> Drop
    |
    v
Old CodeImage becomes reclaimable after LAST external pin
```

Key constraints:
- IOCP map locking serializes send vs. early kernel completion,
  cancel vs. removal and admission vs. shutdown. Guest handler/drop
  glue must not run while holding the IOCP map mutex.
- `OVERLAPPED` is stored inside `UnsafeCell`, not exposed through a
  Rust shared reference while the kernel may mutate it.
- Both Windows socket and underlying WSABUF bytes stay alive in the
  heap context through final dequeuing.
- Completion callbacks are converted to *pinned mailbox messages*,
  not to bare native-owned objects.
- In-flight count is bounded by `max_inflight`; registered socket
  count by `max_sockets`; request bytes by `max_send_bytes` (default
  1 MiB for the convenience constructor).

## Still outstanding

- The default Mio EchoServer, wire RPC clients and read reactor
  are not switched to IOCP. This is the first concrete Windows
  **full-duplex TCP send/receive** transport source implementation.
- A Windows AcceptEx listener source prototype now exists separately
  in `windows_acceptex.rs`, with its own completion port, dynamically
  looked-up AcceptEx entry point, bounded pre-post/replenishment and
  explicit transfer of accepted sockets via `register_owned`.
  See `基础设施实现/平台IO/Windows-AcceptEx监听器.md`. A unified one-IOCP
  accept/read/write server with autonomous Host scheduling, socket
  reuse/transfer policy, TLS, whole-network-driver integration and
  performance measurements remains incomplete.
- Production-grade callback/worker cancellation, kernel error
  injection, HANDLE exhaustion, long-running soak, mixed-completion
  ordering, performance tuning and release unloading must be verified.
- A Host that times out while draining must KEEP the IOCP writer
  alive and continue later; the fail-closed leak is emergency-only.
- The precise Windows ABI, dependency flags and stream behavior are
  NOT validated until actual Windows-target build and execution.
- Linux remains on Mio readiness; an explicit Linux io_uring path is
  still an open implementation milestone.

## Source regression fixtures

Windows-only test sources cover localhost WSASend, WSARecv, GQCS delivery,
CodeImage pin release after final completion, successful stop/drain
including cancellation races, bounded socket admission and send
payload sizes, IOCP-completion-to-Actor mailbox residency and
retrying an original pinned native message after mailbox overflow.

These tests are written but **not executed**, as requested during
the current source-first development phase.
