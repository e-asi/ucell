# Resuming a persisted waiting continuation (source prototype)

Frame::new always starts a NEW invocation and accepts only Event::Start.
A persisted continuation is fundamentally different:
- Frame::from_waiting(code, continuation, correlated_id) starts in
  Status::Waiting(correlated_id), already marked as started.
- Frame::from_yielded(code, continuation) starts in Status::Ready,
  already marked as started; it accepts Continue but forbids Start replay.
- Frame::resume rejects incorrect correlation IDs without invoking guest
  code, and repeat Start cannot replay work after the first reduction yield.
- PlanMachine::pending_request_id() exposes the restored pending message ID.
- Source PlanMachine::restore checks its precise execution-plan fingerprint,
  typed slots, program counter, and pending ID before being installed.

Callers MUST retain the exact originating CodeImage and register a
RetainReason::Continuation native residency pin. Cross-version native
continuation migration is still unsupported.

These are source-level interfaces and regression tests. No compilation or
tests have been executed.
