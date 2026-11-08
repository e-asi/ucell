# Signed native durable async effects with bounded executor

The Host now exposes spawn_durable_native_pinned_offloaded, and the
ReleaseManager exposes spawn_durable_native_async_offloaded.

These paths combine the existing GuestAsyncV1 native serializable
frame contract with:
- active-only signed CodeImage admission;
- classified Continuation/Callback version pins;
- canonical waiting-frame checkpoint and Inbox prepare;
- fsynced dispatch intent BEFORE admitting the external effect job;
- bounded nonblocking EffectHandle queue submission;
- committed response persisted BEFORE guest continuation resume.

This closes the feature gap between the source VM durable/offloaded
path and the signed native async Guest path.

When a job cannot be admitted after the intent is synced, the Inbox
retains Uncertain state; callers must reconcile, not automatically
repeat external side effects. Journal sync still executes within an
Actor turn, and a production async disk flush pipeline remains future
P0 work. No build or runtime tests executed.
