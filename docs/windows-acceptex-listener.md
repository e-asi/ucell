# Windows AcceptEx listener and full-duplex IOCP handoff

Status: **source-only implementation**, one development branch:
`feature/runtime-s0`. Compilation, Windows API execution, fuzzing,
stress tests and benchmarking are deferred by the user's instruction.

## Native listener

`ucell_io::windows_acceptex::IocpAcceptor` owns a dedicated completion
port and listening `TcpListener`. It obtains the provider's AcceptEx
function through `WSAIoctl(SIO_GET_EXTENSION_FUNCTION_POINTER,
WSAID_ACCEPTEX)`, rather than assuming AcceptEx is a statically
exported ordinary WinSock call.

`post()` creates a new unbound overlapped socket with `WSASocketW`,
a heap-stable `AcceptContext` (first field
`UnsafeCell<OVERLAPPED>`), and an exclusive address buffer with
two sockaddr_storage + 16-byte-margin segments. It calls AcceptEx
with `dwReceiveDataLength = 0`, so connections can be handed to
the transport without waiting for the remote side's first data.

The listener enforces a quota across BOTH outstanding kernel requests
and ready-but-unclaimed connected sockets. Completion publication and
admission quota checks share one mutex. A dedicated Host listener can
call `replenish(target_posted)` after claiming a socket; it refills
the pending AcceptEx backlog up to its target, but never breaches the
global posted+ready capacity. An immediate AcceptEx success
or `WSA_IO_PENDING` is still *not* final completion; only a
`GetQueuedCompletionStatus` packet authorizes releasing the native
OVERLAPPED address buffer.

After a successful final packet, the Host calls
`SO_UPDATE_ACCEPT_CONTEXT` with the listening socket handle. The
result is `AcceptOutcome { token, result: io::Result<AcceptedConnection> }`.
A failed completion remains an explicit event, not a missing item.

## Handoff and Actor routing

`AcceptedConnection::attach_to(&IocpWriter)` hands the connection to
the full-duplex send/recv IOCP engine's separate port exactly once.
`IocpWriter::register_owned` returns the ORIGINAL TcpStream on
stopped/capacity/CreateIoCompletionPort errors so the Host can retry
without accepting or losing the TCP connection again.

`ucell_net::iocp_accept::try_forward_accepted` optionally completes
that handoff and converts the notification to an Actor message using
a `RetainReason::Callback` `ImagePin`. The mapper and any panic
payload are destroyed while the original CodeImage is still live.
A successful mapping yields `PinnedResource<Message>` as the actual
bounded Actor mailbox item; mailbox refusal gives the Host the same
pinned message back. A failed guest mapper closes the attached socket.

The first registered native socket is Host-owned; Guest ownership
begins only when the explicit image pin is attached. This prevents
AcceptEx callbacks from introducing untracked native function pointers.

## Bounded native server admission pump

`ucell_net::iocp_server::IocpServerPump` now combines the
`IocpAcceptor` and `IocpWriter` under one Host-facing API while
maintaining separate native IOCP ports:

- `bind(address,max_pending_accepts,max_connections,max_operations,
  max_send_bytes,max_receive_bytes)` creates both engines and
  initially preposts `min(max_pending_accepts,max_connections)`
  AcceptEx requests.
- `poll_once(timeout)` is to be executed from a dedicated Host
  listener thread. It refills the bounded AcceptEx backlog, receives
  one final accept packet, and calls the lossless
  `AcceptedConnection::attach_to` transport handoff.
- `PumpEvent::Attached` contains both AcceptToken and SocketId for
  typed Actor notification; Host may use
  `iocp_accept::try_forward_accepted` when it needs an explicit
  version-pinned Actor mailbox handoff instead.
- On full or stopped transport, `PumpEvent::Backpressured` keeps
  the ORIGINAL connected TCP socket in a dedicated bounded blocked
  slot. `poll_once` retries that socket before accepting more
  clients. `take_blocked` allows a supervisor to assume ownership
  and apply its own overload policy.
- `stop()` requests cancellation in both engines; neither is
  declared drained until its own definitive OS completion packets
  have been collected via `drain_until`.

The bounded pump is the first native TCP server admission loop, but
it is still source-only and is not wired as the default EchoServer.
The Host must arrange fair retries/backoff under sustained connection
capacity pressure, and must drive the full-duplex IOCP
`poll_kernel` loop on a separate Host worker; busy-looping on a
Backpressured event from an Actor scheduler is explicitly forbidden.

## Cancellation and close

`IocpAcceptor::cancel(AcceptToken)` and `stop()` only request
cancellation with `CancelIoEx`. Outstanding native requests, accepted
socket handles and the listener stay alive until final IOCP
acknowledgement. The Host can call `drain_until(timeout)`; it receives
all accepted outcomes plus an explicit `drained` flag. On an OS
error, `AcceptDrainFailure` retains all results already received.

Dropping an undrained acceptor intentionally leaks only in-flight
kernel contexts (including a listener Arc) rather than freeing native
memory the kernel might still use. This fallback is *not* normal
cleanup; services MUST drain completions before releasing the owner.

## Explicit limitations

- The acceptor has a separate IOCP port from `IocpWriter`. This
  preserves socket handoff ownership but is not yet a unified
  one-port, multi-direction server engine.
- Posting is Host-driven and bounded. An autonomous backlog
  replenishment loop and integrated multi-Actor admission scheduler
  remain next milestones.
- AcceptEx uses a zero-length initial receive to avoid withholding
  connections waiting for first data; all ordinary TCP payloads flow
  through `WSARecv` after registration.
- No TLS, HTTP, HTTP/2, automatic accept distribution, Linux parity,
  provider-failure injection, leak-free abort proof or production
  throughput results yet.
- Tests in the source are intentionally **not executed**.

### Sources checked for ABI contract

- Microsoft Learn: AcceptEx (runtime WSAIoctl lookup, buffer margin,
  pending vs completed distinction, SO_UPDATE_ACCEPT_CONTEXT).
- windows-sys 0.61.x WinSock bindings for WSAIoctl, WSASocketW and
  setsockopt parameter types.
