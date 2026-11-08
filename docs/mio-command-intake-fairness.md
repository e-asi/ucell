# Fair bounded cross-thread TCP command intake

Both Mio TCP server and single-socket outbound RPC client now process
at most 256 cross-thread submission commands per event turn. Producers
may keep a bounded queue continuously nonempty, so an unbounded
try_recv loop could previously monopolize the OS event thread and
starve already admitted readable or writable sockets.

When the command budget is exhausted, the Reactor retains virtual
command readiness and processes socket readiness/output budget before
taking the next finite batch, without requiring another kernel wake
edge. This also prevents losing queued commands on edge-triggered
wakers when producers refill while work is running.

The configured queue capacity and per-socket byte budgets remain
independent. Source changes have not been compiled or benchmarked.
