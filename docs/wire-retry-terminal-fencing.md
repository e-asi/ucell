# Dead Mio worker terminal fencing for the Wire retry supervisor

The WireIngress retry loop previously kept attempting Close and Resume
even after the owning Reactor had stopped. Those operations returned
ReadError::Closed and retry_all surfaced an error repeatedly, leaving
session state/partial-frame buffers retained until Host shutdown.

ReadHandle::is_stopped exposes the existing atomic stopped state.
WireIngress::retry_all now recognizes terminal OS worker shutdown,
clears local session frame/byte reservations and deferred close IDs
instead of retrying permanently. needs_retry reports the cleanup work
once and becomes false afterward.

This is only in-memory transport cleanup. It does not recall requests
already admitted to another Actor, nor guarantee client delivery.
No build or tests were executed.
