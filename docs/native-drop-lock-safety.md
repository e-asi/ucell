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
