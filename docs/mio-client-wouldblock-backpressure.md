# Mio outbound TCP write readiness after WouldBlock

A bounded command queue does not prove that the kernel TCP socket is
writable. Previously every newly enqueued RPC set write_ready=true,
even when an earlier write received EWOULDBLOCK. Under a continuous
producer load, this could trigger repeated failed send syscalls and
CPU spin until the kernel send buffer drained.

The client now records write_blocked when the socket reports
WouldBlock. New commands only append to the bounded FIFO; they do
NOT reset write readiness while blocked. A genuine Mio WRITABLE
event clears write_blocked and allows the output batch to advance.

Normal short writes still progress while writable up to the
256 KiB per-turn budget. The worker still polls with a zero timeout
while real virtual work remains, preventing lost readiness.
No compile, integration or performance testing was performed.
