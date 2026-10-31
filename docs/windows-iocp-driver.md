# Windows IOCP native TCP send backend — source milestone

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
- `IocpWriter::send(socket_id, bytes, NativeIo ImagePin)` creates a
  strict `OperationTable` token, arms it, creates one heap-stable,
  `#[repr(C)]` `SendContext`, registers its pointer and submits a real
  overlapped TCP write using `WSASend`.
- The context's FIRST field is an `UnsafeCell<OVERLAPPED>`; it also
  owns a stable `WSABUF`, `KernelBuffer` (strong `Arc<[u8]>`) and
  an `Arc<TcpStream>`. The underlying native buffer is shared, not
  copied into an unpinned transient storage.
- `WSASend` returning success is NOT the final completion. An
  immediate `WSA_IO_PENDING` is also not a completion. Neither case
  releases the operation's buffer or CodeImage.
- A synchronous definitive rejection (non-Pending WSASend error)
  removes the context under the submission lock and calls the unsafe
  `submission_rejected` path only after releasing that lock.
- `poll_kernel(timeout)` uses `GetQueuedCompletionStatus`. Only a
  returned, nonnull and currently registered OVERLAPPED pointer can
  identify a final result. The driver removes its owner from the
  in-flight maps, reports `IoResult::Bytes / Cancelled / Failed`
  through `unsafe OperationTable::acknowledge_async`, and only then
  destroys the per-operation kernel context.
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

- The default Mio EchoServer, wire RPC clients and read reactor are
  not switched to IOCP. This is the first concrete Windows native
  **send-only** backend.
- No Windows IOCP `WSARecv`, AcceptEx, socket reuse/transfer policies,
  TLS handshake, whole-network-driver integration or performance
  measurements yet.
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

Windows-only test sources cover localhost WSASend and GQCS delivery,
CodeImage pin release after final completion, successful stop/drain
including cancellation races, bounded socket admission and send
payload sizes, IOCP-completion-to-Actor mailbox residency and
retrying an original pinned native message after mailbox overflow.

These tests are written but **not executed**, as requested during
the current source-first development phase.
