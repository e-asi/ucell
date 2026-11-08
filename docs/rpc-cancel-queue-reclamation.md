# Reclaim cancelled/expired unsent RPC frames behind blocked writes

A TCP client must preserve any partially transmitted Wire frame.
Previously a cancelled/expired request behind such a frame stayed in
the bounded FIFO until the first frame progressed. If the peer
stopped reading, those cancelled requests could retain significant
memory until socket teardown.

The worker now maintains a coalesced cancellation/timeout generation
(prune_epoch). On generation changes it scans the bounded pending
FIFO and immediately discards ANY obsolete command whose offset is
zero, regardless of its position. A partially transmitted command
is always retained and must finish or fail when the connection ends.
The worker also skips newly dequeued commands that expired/cancelled
before command admission.

This recovers exact byte reservations without compromising TCP frame
boundaries. A regression constructs one partially written command
followed by a cancelled unsent command, requiring only the latter to
be reclaimed. Best-effort cancellation still cannot undo remote
effects. No compilation or runtime tests performed.
