# Continuation effect barrier / durable pre-dispatch snapshot

Continuation now exposes an optional checkpoint() method returning
canonical, pointer-free frame bytes. A Frame grants checkpoint_waiting()
ONLY after a resume has returned Step::Waiting and installed the exact
correlation ID as its status.

Source PlanMachine snapshots include the plan fingerprint, typed slots,
resume location and pending request ID. NativeMachine returns its immutable
byte frame from the last completed Guest ABI call. The host cannot obtain
a checkpoint mid-handler or while an arbitrary guest function is active.

An external I/O effect MUST be dispatched only after the waiting
checkpoint and its Intent record have been flushed to the durable Inbox.
Checkpoint support is opt-in; uncheckpointable continuations must fail
closed if the caller requests durable execution.

This barrier does not guarantee the remote service's effect is atomic
with the local Inbox; use an idempotency key or reconcile IntentLogged
uncertainty after crashes. Source only; no tests executed.
