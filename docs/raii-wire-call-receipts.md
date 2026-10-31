# RAII release of dropped asynchronous Wire RPC receipts

A caller can issue a WireClient RPC and then abandon its CallReceipt
without calling wait/cancel. Previously its correlation-table slot
would remain occupied until the full deadline, potentially exhausting
max_pending_calls under many abandoned requests.

CallReceipt now holds a WEAK reference to its owning CallBook state.
Drop atomically removes the still-pending request and frees the slot,
without reusing the monotonically assigned ID. Pending sender Drop
and any I/O wakeup callback occur OUTSIDE the CallBook mutex. A
completed or already-expired request is not removed a second time.

WireClient installs a weak Shared hook that advances prune_epoch and
wakes the single Mio worker. That worker can discard fully unsent
abandoned requests at any FIFO position while finishing partially
written frames for TCP framing safety. No strong reference cycles
or per-request OS threads are introduced.

An optional short caller-side wait timeout now also abandons its
receipt on return, without suggesting that remote execution has
necessarily been cancelled. Source-only, not compiled/tested.
