# Unified source and native continuation Actor scheduling

ucell-async-host now drives BOTH its restricted source-level PlanMachine
and a trusted native GuestAsyncV1 machine using the same bounded Actor
mailbox, budget, waiting-event and one-shot completion logic.

- spawn/spawn_pinned accept a source ContinuationPlan.
- spawn_native/spawn_native_pinned accept a native CodeImage exporting
  ucell_guest_async_v1, an ActorHandle, exact Actor type ID and serialized
  initial frame bytes.
- Both machines implement ucell-coro::Continuation and expose the same
  AwaitRequest envelope through a typed effect outbox.
- The Actor event handler serializes Start, Continue, Reply, Timeout,
  Cancel and keeps the original CodeImage pinned through terminal cleanup.
- Only the Host dispatches external effects; guest frames do not execute
  external operations before commit.

This does not mean the .cer compiler emits native async code yet. A native
GuestAsyncV1 module is currently handwritten/custom. The compiler's
native-state-machine backend and its verified frame drop/migration rules
remain outstanding; source builds/tests are deferred.
