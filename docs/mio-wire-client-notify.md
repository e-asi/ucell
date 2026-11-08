# Unified bounded client sends: RPC calls and one-way Actor events

ClientHandle::notify(WireEnvelope) now transmits an Actor message with
request_id=0. It does not allocate a WireCallBook entry, does not
expect any UCELRPLY and cannot accidentally reuse the caller's
original nonzero request ID as a correlation ID.

Both notify and call now share a single enqueue() path, which enforces
maximum encoded request size, total outstanding write-memory budget,
bounded command channel admission, worker wakeup and exact budget
refund on rejection. A call additionally allocates an ever-increasing
request ID, checks the expected Actor/schema and owns a completion
receipt. A failed enqueue immediately cancels its pending call.

The outbound connect logic now treats errors from take_error() itself
as terminal instead of discarding them. One-way notifications remain
at-most-once transport admissions, NOT durable or guaranteed delivery.

No compilation/tests have been run.
