# Work-proportional scheduling in the Mio TCP writer

The write reactor no longer scans all connected sockets on every
cross-thread wakeup or OS poll completion. A HashSet of dirty
ConnectionIds is populated by new Write commands and WRITABLE events;
only these sockets are flushed.

Cancellation carries a separate atomic cancellation epoch. When it
changes, the reactor deliberately scans all connections once to remove
cancelled operations and report partial byte counts, including sockets
currently blocked on peer backpressure. This keeps cancellation correct
without adding an unbounded per-cancel command queue.

No timer-based polling is used: Mio wakes only for real OS events or
new commands. This is the first readiness-driven multi-socket sender,
NOT a final IOCP-overlapped or CPU-benchmarked implementation.
