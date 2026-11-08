# Bounded retry and deferred TCP close in WireIngress

A queued Close command may be rejected by a saturated, bounded reactor
command channel. This must not silently abandon a paused protocol-error
connection. WireIngress now keeps connection IDs requiring a future Close
attempt, without retaining unsafe native pointers.

WireIngress::needs_retry() reports whether any previously failed Close,
outstanding Resume, or downstream mailbox delivery still needs progress.
WireIngress::retry_all() reattempts these operations without blocking
an Actor worker, returning the number of still-blocked items.

Applications should schedule a bounded retry tick via ucell-timer only
WHILE needs_retry() is true. A downstream mailbox that never drains
still retains only the explicitly configured finite frame FIFO; the
network read credit remains withheld. A closed target or invalid
message causes a close attempt, with any queue-full refusal recorded
for later retry.

This does not establish guaranteed delivery in the face of process
crashes or network partitions; durable Inbox, authenticated transport
and acknowledgements remain separate production requirements.
