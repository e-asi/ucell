# Host-integrated Actor Wire TCP service

ucell-net::wire_service::ActorWireServer is a concrete orchestration
layer for the nonblocking network components:

- One Mio TCP accept/read reactor, with per-connection explicit credits.
- One bounded read-event Actor mailbox.
- Per-connection incremental canonical WireDecoder and finite FIFO.
- Direct routing into ordinary ActorRef<WireEnvelope> or a
  hot-upgradable VersionedActorRef + WireRegistry.
- One shared Condvar-based WireRetryDriver serving ALL sockets.

Construction uses a start-paused listener. The Host first installs the
routing Actor, creates WireIngress and the retry driver, publishes their
shared control state, then sends StartAccepting to the reactor. This
avoids receiving an Accepted event before the route exists.

Actor callbacks never use a blocking mpsc recv. Backpressured messages
remain in bounded queues; the retry driver retries mailbox admission
and deferred socket control commands. The service exposes connection
count, retry counters and last error for diagnostics.

Example API:

    let server = ActorWireServer::bind_versioned(
        &runtime, "127.0.0.1:9000", actor, wire_registry,
        InboundLimits::default())?;

The Host must own runtime lifetime and call shutdown from an external
control thread. The underlying transport is still plaintext TCP,
without peer authentication, distributed owner fencing or production
Windows IOCP overlapped I/O. No code has been compiled/tested.
