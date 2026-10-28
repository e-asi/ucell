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
