# Cross-platform Mio wakeup and stop lifecycle

ucell-net now exposes EchoServer::control() -> ServerControl and
EchoServer::run(). The control handle owns a registered mio::Waker and
an atomic stop bit. run() uses an OS readiness poll with no periodic wake
timeout. stop() signals the bit and wakes the blocked reactor directly.
The previous run_until(external_flag) remains available for compatibility.

The socket stream itself stays owned by the Host rather than guest code,
so it can survive activation of a new native Guest CodeImage. Reads drain
until WouldBlock to avoid losing readiness notifications under edge
triggered behavior. Capacity limits remain enforced.

This is still a readiness-based demonstration, not complete kernel IOCP
overlapped I/O submission, cancellation/completion fencing or a fully
Actor-integrated TCP transport. Code remains uncompiled/untested.
