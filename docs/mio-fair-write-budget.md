# Fair nonblocking TCP send budget and short-write semantics

The shared Mio write reactor now limits each connection to at most
256 KiB of socket output per scheduling turn. When an active connection
still has data after exhausting its budget, the reactor places it back
on its dirty set and explicitly wakes Poll for a follow-up turn.

A positive short write is not a WouldBlock condition. The reactor
continues draining the same operation until WouldBlock, completion or
the fairness budget. This avoids lost progress on edge-triggered
backends while keeping a single hot socket from starving other active
connections.

Each OS send takes a single generation-tagged snapshot of the immutable
buffer and native CodeImage pin outside the operation-table lock,
returning both bytes written and total buffer size without redundant
global lock acquisitions.

The MAX_BYTES_PER_TURN policy is a correctness/fairness starting point
and has NOT been benchmarked or tuned on Windows/Linux yet.
