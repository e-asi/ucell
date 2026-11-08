# Linux native epoll + CodeImage readiness protocol (source milestone)

Working branch: `feature/runtime-s0`. This is a deliberately
low-level Linux-only readiness engine, separate from the existing
portable Mio EchoServer. No compilation or execution has occurred.

## OS-level plumbing

`ucell_net::linux_epoll::EpollReactor` uses direct Linux
`epoll_create1(EPOLL_CLOEXEC)`, `epoll_ctl` and `epoll_wait`
through the Linux-only libc binding.

Each registered socket is owned by an `Arc<TcpStream>` inside the
bounded registry. Registration consumes a TcpStream, sets it
nonblocking and returns a generation-tagged
`EpollToken {slot:u32,generation:u32}`.

The kernel receives one packed `u64` carrying both slot and
generation. A late epoll event after unregister and slot recycling
can never identify a new connection under the old generation.
The packed `libc::epoll_event` user data is read using an unaligned
read rather than creating an invalid reference to a packed u64.

Each registration uses `EPOLLONESHOT | EPOLLRDHUP`, plus readable
and/or writable interests. This means no second dispatch for
a connection until the Host explicitly calls `rearm` after draining
the socket to `EAGAIN`. Read/write syscalls remain ordinary
nonblocking syscalls; **epoll readiness is not equivalent to
an IOCP kernel I/O completion**.

## Native CodeImage ownership

A registration can pass a `RetainReason::NativeIo` ImagePin. The
registry keeps it until `unregister` or `shutdown`. When an event
arrives, `poll` clones a reclassified Callback pin into
`EpollReady`. Even if the socket is immediately deregistered or
the old release is retired, the ready event's original CodeImage
stays alive.

`EpollReady::dispatch` runs a Guest event mapper outside the
global registry mutex, destroys panic payloads while pinned, and
returns a `PinnedResource<T>` that owns the exact old release.
The Linux-only `epoll_actor::forward_ready` transfers the same
pinned resource into a bounded Actor mailbox. On mailbox refusal,
it returns the original pinned message for retry.

An unpinned socket may produce basic Host readiness, but a
Guest-native callback requires a pinned event; `dispatch` refuses
a bare Host event with `NoNativePin`.

## Real Linux native TCP read/write and backpressure

`EpollReactor::socket(token)` no longer leaks a bare
`Arc<TcpStream>` to callers. It returns `EpollSocketLease`,
which owns a strong reference to the original stream AND an
independent clone of its original `NativeIo ImagePin`, if registered.
It exposes `read_nonblocking` and `write_nonblocking` as short
kernel syscalls. A per-socket shared gate is held around each
syscall and through `EPOLL_CTL_DEL` / revocation, so unregister
cannot race with a new syscall on the old lease. A retired lease
cannot initiate new I/O, and its old CodeImage stays pinned
until that lease itself is dropped.

`ucell_net::linux_stream::EpollWriteQueue` introduces a bounded,
Host-managed pending-write queue:

- Independent global, per-socket, single-message and per-turn byte
  budgets; the queue refuses invalid native pins and returns the
  ORIGINAL bytes and pin on every admission rejection.
- Keeps partial-write offsets until all bytes are written, preserving
  submission order. Only written bytes refund the exact reserved
  memory budget. The queue never confuses `EAGAIN` with completion.
- `cancel(token)` and `shutdown()` detach pending writes while
  locked and drop their native ImagePins AFTER releasing the mutex.
- `enqueue_and_rearm` requests `EPOLLOUT` after accepting a
  bounded write. If rearm fails, `AdmittedButRearm` explicitly
  means the queue STILL owns the bytes; do not resubmit them twice.
- `flush_and_rearm` drains the actual nonblocking syscall budget
  and rearms `EPOLLONESHOT` with READ_WRITE only while bytes remain,
  else READ.

`EpollIoDriver` performs bounded short reads into owned Vec data,
checking `WouldBlock`, `Interrupted` (bounded retries), EOF,
per-turn byte limits and other socket errors. Its `service()`
processes an `EpollReady`, optionally performs a bounded write
turn and rearms the token. The returned `EpollIoTurn` still owns
the old ImagePin through its inner `EpollReady`. The Host may
call `EpollIoTurn::dispatch` or
`epoll_actor::forward_io_turn` to move all data, error status
and completed-write counters into the Actor's bounded mailbox
as ONE `PinnedResource<Message>`.

The current queue uses a **single Host mutex** around bounded
nonblocking flushes. It is correct as an early-source ownership
prototype but may contend under many busy sockets. Future P1
performance work should split per-socket queue state, use
per-poller affinity and compare CPU, p99 latency and QPS against
the established portable Mio path before promoting it.

## Native accept4 and server admission loop

`ucell_net::linux_accept::EpollAcceptor` manages a dedicated
`EPOLLIN | EPOLLONESHOT` listener registration. Each accepted TCP
socket comes from `accept4(SOCK_NONBLOCK | SOCK_CLOEXEC)`, avoiding
the separate-fcntl race when multiple Host workers accept sockets.

Its userspace ready queue has a fixed capacity, and a Host loop
accepts at most `max_per_turn` clients in one wakeup. If the queue
fills, the listener is left disarmed. Claiming a socket explicitly
rearams the listener when room exists, providing hard backpressure
instead of accumulating arbitrarily many unclaimed connections.

`AcceptedSocket::attach` transfers socket ownership into
`EpollReactor::register_owned` and returns the SAME connected socket
on admission errors. It can be retried after a reactor slot frees;
there is no synthetic second TCP accept. The Guest-native pin used
for a failed attempt must be reacquired before retry.

`ucell_net::linux_server::LinuxServerPump` integrates this
listener, the native epoll Reactor, `EpollWriteQueue` and
`EpollIoDriver` into a bounded Host-facing TCP server:

- `accept_one(timeout,pin)` returns Idle, Attached or Backpressured.
  The latter keeps the original accepted TCP stream for retry
  before admitting another connection.
- `poll_io(timeout)` returns `Vec<EpollIoTurn>` with owned received
  bytes and protected old CodeImage references, suitable for Actor
  forwarding using `epoll_actor::forward_io_turn`.
- `send(token,bytes,pin)` admits bounded write memory and rearms
  EPOLLOUT; `close(token)` unregisters the socket and refunds
  queued bytes, with native pin destructor work outside the locks.
- `stop()` returns any accepted-but-not-registered sockets to
  the caller. The caller must account for or close these sockets.
  This path does NOT silently discard accepted streams.

An autonomous multithreaded dispatcher, production fairness budget
for Actor mailbox backpressure, TLS/HTTP2 and dynamic backend
selection remain incomplete. This is still a source-only Host
server prototype, not the application's default network stack.

## Cancellation and closure

For epoll, cancellation means deregistering the fd and dropping
the owned socket once no Arc users remain. It does NOT require
a separate definitive GQCS completion, unlike Windows overlapped
IOCP. `EPOLL_CTL_DEL` is performed before pin and socket
destructor work, with no registry mutex held during their Drop.

`shutdown` seals registration, deregisters all active sockets
and drops native resources after releasing the lock. Already
published `EpollReady`/Actor messages continue to protect the
image independently.

## Limitations and production work remaining

- The existing Mio EchoServer/wire stack has NOT been replaced;
  standalone Linux accept4/epoll ServerPump and write queues are now
  present as explicit opt-in Host source modules.
- Linux epoll readiness uses Host-side nonblocking read/write, not
  an io_uring-style kernel-owned submission buffer.
- A bounded native epoll Host stream queue/read-turn prototype now
  exists, but not a full autonomous, multithreaded TCP server:
  no native epoll accept distribution, persisted Host command queue,
  per-poller sharded flush, TLS, syscall batch instrumentation,
  verified fairness, HPACK or HTTP/2 backend.
- The implementation is SOURCE ONLY. No Linux target compiler run,
  epoll integration execution, native unload stress, memory sanitizer
  or performance/latency benchmark has been performed.
- Native epoll should be selected only for its explicit readiness
  semantics. Windows IOCP and Linux readiness completion MUST NOT be
  flattened into an invalid one-size-fits-all cancellation contract.

Source-level regression tests cover loopback writable/readable
events, EPOLLONESHOT rearm, old-generation filtering, pinned
callbacks after unregister, and Actor delivery after socket close.
These tests are **not run** in the current source-first phase.
