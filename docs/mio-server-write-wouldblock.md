# Accepted-socket WRITABLE backpressure under concurrent sends

The full-duplex server Reactor now records write_blocked per accepted
TCP connection after a nonblocking write returns WouldBlock. Additional
Actor replies still enter their bounded FIFO and update Mio's WRITE
interest, but do not force premature write syscalls while the socket's
kernel send buffer remains full.

A genuine WRITABLE event clears the blocked state and restores the
connection's fair 256 KiB write budget. Read-credit pausing is
independent, so a read-paused session still flushes replies when
writable. A fatal close drops the socket and settles all queued
completion receipts with exact output-budget refunds.

This prevents a busy producer from driving high CPU via repeated
unsuccessful send calls on slow-reading clients. Source-only,
not compiled or benchmarked.
