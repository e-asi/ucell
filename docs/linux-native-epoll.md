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

- The existing Mio EchoServer/wire stack has NOT been replaced.
- Linux epoll readiness uses Host-side nonblocking read/write, not
  an io_uring-style kernel-owned submission buffer.
- No integrated native epoll stream I/O queues, TLS, syscall batch
  metrics, request fairness, per-connection read/write state machine,
  HPACK, or HTTP/2 backend yet.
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
