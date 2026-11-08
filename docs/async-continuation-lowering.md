# Stage 1 stackless async lowering (compiler IR)

The new ucellc-continuation crate lowers a conservative subset of async
functions and async Actor handlers into a typed stackless continuation plan.

    cargo run -p ucellc -- emit-async examples/continuations/async.cer

Each top-level await at a named call is a suspension site with an ordinal,
callee, argument expressions and optional typed result slot. The compiler
splits the body into deterministic ResumeStates, with owned FrameSlots for
parameters and top-level locals. Borrowed/raw-pointer/generic frame slots
are rejected; nested awaits inside loops, branches, expressions, return
values and nested calls are rejected rather than compiled unsafely.

The plan is explicit about resume-state IDs and frame slots and is verified
for valid transition ordering. It is NOT yet lowered to a runnable GuestV1
continuation ABI, and does not yet include per-Actor scheduler wakeup,
remote request IDs, migration across old frames or native drop glue.
Until those features are implemented, ucellc actor-build continues to
reject async Actor handlers. No intermediate compilation or tests occurred.


## Source-level continuation execution

ucell-async-vm adds a pure, owned-Value interpreter for the restricted
ContinuationPlan. A PlanMachine is wrapped in ucell-coro::Frame, which pins
the originating CodeImage while suspended.

The host executes the first turn (Event::Start), receives Step::Waiting,
then drains RequestOutbox. The outbox identifies the await callee,
arguments and generated instance-scoped request ID. The host MUST dispatch
that effect asynchronously; it may not synchronously resume the Frame from
inside the same call. Later Event::Reply resumes the saved frame slot and
steps forward, bounded by Budget::poll checks. Event::Timeout and
Event::Cancel end the frame without resuming native code.

A simple source demo (not yet executed) is:

    cargo run -p async-frame-demo

It demonstrates two suspension sites and old code residency across an
active release-version change. It is NOT a native GuestV1 async backend and
does not yet integrate a complete Actor scheduler, remote RPC or migration
of partially suspended frame fields.
