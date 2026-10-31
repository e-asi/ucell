# Bounded outbound TCP write lifetime (source-only)

The Mio WireClient uses one bounded TCP write queue for calls and
one-way notifications. Pending calls have absolute RPC deadlines and
may be removed while wholly unsent. A partially transmitted frame may
NOT be truncated in-place: doing so corrupts every later length-prefixed
frame on the same TCP stream.

Two independent transport deadlines protect different failure modes:

- `ClientLimits.partial_write_timeout` (30 seconds by default)
  begins on the FIRST successful partial write of a given frame.
  Further progress does **not** extend it. Completing that frame
  resets the clock; a subsequent incomplete frame gets its own.
  Expiry closes the entire transport (never discards a partial tail).
- `ClientLimits.write_stall_timeout` (30 seconds by default)
  begins when outbound work is first queued. It resets on actual
  successful socket write progress, not on more enqueues, cancellation
  wakeups or spurious OS writability. It protects entirely unwritten
  `notify` frames, for which no CallBook deadline exists.

The same Mio worker selects the earliest of call, incoming partial
reply, outgoing partial frame, and no-progress write deadlines.
Timeout handling goes through the established terminal shutdown path:
seal new command admission, release all queued byte reservations,
drop uncompleted frames and close unsettled RPC receipts.

Tradeoff: a very slow but valid TCP peer can be disconnected instead
of permitted to hold scarce per-client resources indefinitely.
A successful send is NOT proof of Actor execution; neither timeout is
a transactional rollback or an authenticated network protocol.

New source-only regressions exercise deadline rollover, absolute
write clocks, no-progress clock semantics and zero deadline rejection.
No compilation, tests, sanitizers or benchmarks have been run at
this checkpoint. Production Windows IOCP/TLS/cluster correctness is
still outside this implementation.
