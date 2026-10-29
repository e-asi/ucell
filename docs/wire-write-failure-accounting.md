# OS write failure propagation and safe reply teardown

When a same-socket Mio write fails, its pending output receipts now
report WriteFailure::Socket(raw_os_error) rather than incorrectly
reporting only Closed. The write queue is fully settled before the
corresponding Connection is removed; outstanding byte reservations
are refunded exactly once. Normal explicit Close and shutdown still
use WriteFailure::Closed.

WireCallBook now borrows the pending result when checking timeout
status so it can deliver the owned reply through its receipt channel
without a Rust move error. Oversize reply decoder inputs now clear
any partial retained frame during fail-closed poisoning.

These are source-only static fixes; no OS return-code conformance
testing or compiler verification has yet been executed.
