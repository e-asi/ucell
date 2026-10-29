# Explicit native code residency reason contract

The native residency system now refuses mismatched ImagePin reasons:
- OperationTable::begin_pinned requires RetainReason::NativeIo.
- TimerService::schedule_pinned requires RetainReason::Timer.
- Async Host spawn_pinned and spawn_native_pinned require
  RetainReason::Continuation.

Each of these interfaces retains the CodeImage until the corresponding
operation completes, callback is destroyed, or continuation terminates.
A cancellation REQUEST never frees an outstanding OS I/O pin before the
actual completion. The timer callback's native capture destructors run
before the associated pin is released.

This protects only code pointers registered via these APIs. Arbitrary
native pointers or untracked FFI callbacks still violate the native
Guest contract; complete no-UAF verification remains a P0 gate.
No intermediate code execution or tests have been performed.
