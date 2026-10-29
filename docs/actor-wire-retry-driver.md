# Wire ingress automatic bounded retry driver

WireRetryDriver is a single shared worker for all connections owned by
one WireIngress. It uses a Condvar notification bit plus a configurable
retry interval, never a new thread/timer per socket or per Wire packet.

After receiving a ReadEvent or after a downstream Actor consumes messages,
call driver.handle().notify() (a nonblocking coalesced notification).
If WireIngress::needs_retry() is false the worker sleeps indefinitely.
If it is true, the worker periodically calls retry_all() under the
ingress mutex, restoring downstream FIFO delivery, denied Resume credits
and deferred Close commands. Retry failures are counted and recorded
for diagnostic access via stats() and last_error().

The driver does not make a blocking mailbox send and never allocates
unbounded work queues. It does not guarantee that a downstream Actor
will eventually drain; memory and connection limits still apply.

Shutdown joins the single retry thread and is intended for a Host or
external control thread, not an Actor worker. This is only source code
and has not been compiled or tested.
