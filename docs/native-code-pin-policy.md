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


## Trusted loader staging and path identity (source-only)

`ucell-loader::NativeCode::open_trusted` now streams SHA-256 through a
fixed 64-KiB buffer and validates the supplied image path **before**
canonicalization. A direct file symlink and directory are rejected; the
canonical resolved object is rechecked as a regular file.

Security boundary: these checks do **not** make an attacker-writable path safe.
A parent-directory symlink, filesystem replacement between metadata/hash/load,
or native dependency/DLL search manipulation still breaks the precondition.
The release publisher MUST extract a verified signed ARB to a private
immutable version-specific cache, authenticate its native dependency closure,
and prevent modification/reuse during all live CodeImage pins. The loader
must not be used to execute untrusted native objects within the host process.

Source regression fixtures cover empty/multi-chunk hash inputs, modified bytes
with unchanged length, missing paths, directories, and direct symlink inputs
(on Unix). As with the current development phase, compilation and execution
of these tests is pending and **not** an acceptance claim.
