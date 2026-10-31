# Native CodeImage destruction: lock and panic-payload safety (source only)

This hardening pass addresses runtime paths where callbacks, rejected jobs,
release retirement and Rust panic payloads may execute guest/native drop glue.

## Invariants

1. A foreign callback, async continuation, queued message or native
   destructor must retain its exact original `CodeImage` until its final
   execution AND capture destruction have finished. A successful Actor
   migration or mailbox close does not revoke detached callbacks.
2. No user-defined callback/drop glue executes while holding the Actor
   `ProgramCell` mutex, `ReleaseManager` state mutex, or effect
   executor admission mutex. Such destructors can query those same
   services or reenter the loader.
3. Destroy any Rust unwind panic payload BEFORE releasing the old
   CodeImage's callback pin and strong image handle. A panic payload
   itself may contain a native destructor.
4. Native DSO unload still requires `ResidencyRegistry::reclaim`
   to observe zero registered pins and no external `CodeImage` Arc
   owners. Untracked raw FFI pointers are not protected by this model.

## Implemented changes

- `ucell-app/ProgramCell::dispatch_with_version`: a panicking guest
  handler releases the Actor state mutex before dropping the owned
  panic payload. Its exact GuestProgram and CodeImage references
  remain held for that destruction. The shadow state is not committed.
- `ucell-app/ProgramCell::migrate`: a panicking version adapter drops
  the migration lock before disposing of its panic payload. The
  pre-migration program and Actor state remain unchanged.
- `ucell-release/ReleaseManager::retire_unused`: detachable inactive
  guest programs are collected under the state mutex, then destroyed
  after releasing it. The residency registry is independently reclaimed
  only after detached program captures have been destroyed.
- `ucell-effects-executor/EffectHandle::try_submit`: queue admission
  and executor shutdown still serialize under the sender lock, but any
  rejected Task and its arbitrary captures are destroyed only after
  the lock is released.
- `ucell-async-host` offloaded effect callback: any panic payload is
  dropped before the callback, classified pin and strong CodeImage
  handle are released. The resulting failure still requests Actor
  cancellation.

## Moved native callbacks cannot escape their CodeImage pin

`PinnedCallback::run` previously consumed a callback and returned
an unconstrained plain `R`. A caller could write
`callback.run(|f| f)`: the returned `F` might still be a callable
native function wrapper, but the only `ImagePin` was destroyed on
return from `run`. Native DSO retirement could then unload code that
the escaped callback would invoke.

`PinnedCallback::run` now returns `PinnedResource<R>`, not `R`.
This wrapper holds a cloned classified `ImagePin` through the entire
lifetime and final destructor of the returned object. The original
callback captures are destroyed while the original pin is alive;
returned guest-owned values remain protected until the caller drops
the pinned result. An ordinary scalar result can be read with
`pinned.get()`. Returning the callback itself also remains guarded.

**Compatibility note:** this deliberately changes the source signature
of `run` during the pre-ABI-freeze period. Any caller expecting `R`
must retain the returned `PinnedResource<R>` and access its contents
through `get`/`get_mut`, rather than extracting unsafe native
pointers. This is not a guarantee for deliberately untracked raw FFI
pointers or native objects moved out through user-defined interior
mutability; those still require explicit pin ownership contracts.

## Pinned timer callbacks and rejection handling

`TimerService::schedule` now keeps a rejected task as an owned
`Option<Action>` until the TimerService state mutex has been released.
Returning `Full`, `Shutdown` or exhausted-ID errors therefore cannot
destroy a guest/native closure while holding the timer lock. The same
principle already applies to cancellation and shutdown.

`TimerService::schedule_pinned` consumes the updated
`PinnedCallback::run` result by explicitly dropping the
`PinnedResource<()>` during the timer action. It also retains an
independent `RetainReason::Timer` pin across an inner `catch_unwind`,
then destroys the entire unwind result *before* dropping this guard.
A custom panic payload therefore cannot execute old guest destructor
code after the last timer pin has been released.

The timer regression sources cover a saturated queue's reentrant
rejection drop, shutdown rejection, and a panicking callback whose
panic-payload destructor checks live CodeImage pin counts. The timer
test suite declares its direct `ucell-code-lifetime` test-only
dependency. These source tests remain unexecuted.

## Borrowed callback results and panic payloads

`PinnedCallback::with` now also returns `PinnedResource<R>`, not
plain `R`. Even a shared borrow of a callback can return a native
closure or cloned callable object whose code image must survive the
borrowed wrapper's destruction.

Both `with` and `run` catch Rust unwinding callbacks and destroy the
original panic payload while their old image pins are still alive.
They then rethrow a sanitized panic (the original panic payload was
intentionally destroyed to prevent its guest-native Drop glue escaping
the pinned lifetime). External callers that previously downcast the
original panic payload must adapt before the ABI is frozen. This
does NOT catch aborts, arbitrary foreign exceptions or unsafe raw
native pointers.

A Host-managed `CallbackRegistry<F>` now provides bounded callback
admission, never-reused process-local identifiers, unregister that
does not revoke existing invocation leases, and strong
`PinnedResource<R>` result ownership. `ReleaseManager::register_callback`
connects its signed prepared release to the callback registry while
holding the proper CodeImage pin. Details and remaining kernel-side
trampoline obligations are documented in
`docs/io-async-completion-lifecycle.md`.

## New source-only regressions

- Reentrant native handler panic and migration-adapter panic payload
  destructors call back into `ProgramCell::snapshot` / `version`.
- Release retirement tries to drop a handler capture whose destructor
  reacquires the same release-state mutex. External references, active
  images and classified pins block premature detachment.
- A saturated EffectExecutor rejects a task with a capture whose
  destructor queries `EffectHandle::is_closed`.
- An offloaded effect panic payload asserts that its old CodeImage
  remains pinned when its Drop runs.

## Not yet verified

No build, tests, fuzz, sanitizer, Windows/Linux native loading or
fault-injection has run. These fixes address particular Rust lock/drop
paths; they do NOT establish DSO/FFI-wide safety. Important remaining
gates include callbacks with untracked native pointers, OS-specific
IOCP completion cancellation, native aborts/non-unwinding exceptions,
cross-node owner fencing, and safe forced Actor termination.
