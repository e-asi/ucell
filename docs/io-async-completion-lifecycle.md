# Native async I/O and callback lifetime protocol (source-only)

The `ucell-io` OperationTable now has two intentionally separate profiles:

| Profile | Begin | Submission | Finalization |
|---|---|---|---|
| Synchronous Mio nonblocking write | `begin` / `begin_pinned` | One short blocking-free `with_buffer` closure performs `write()` | `complete()` after the syscall and all leases have returned |
| Kernel-asynchronous IOCP/overlapped | `begin_async_pinned` | `arm_async` BEFORE issuing the OS call | `complete_async` ONLY on final authoritative OS completion |

## Strict native I/O operation states

The strict variant has monotonic token identity `OpToken { slot, generation }`
and these transitions:

```text
Prepared --arm_async--> Armed --OS final completion--> Completed
     |                      |
     | abort_unsubmitted    | submission_rejected (ONLY authoritative OS rejection)
     v                      v
  Completed               Completed
```

- A cancellation is a **request**, recorded by `cancel(token)`. It
  neither completes the operation nor releases a pinned buffer.
- `arm_async` refuses to initiate a prepared operation whose cancellation
  flag is already set. Otherwise the backend must arm *before* invoking
  OS submit to handle synchronous/early completion races.
- `complete()` is for legacy synchronous nonblocking Mio writes only;
  it deliberately refuses strict async tokens.
- `abort_unsubmitted()` only works on Prepared, before OS submission.
- `submission_rejected()` requires OS proof of a definitive rejection
  with no later kernel access. **unsafe**, not a timeout/cancel path.
- `complete_async()` requires proof of the final OS completion for this
  exact generation and is also **unsafe**. A Pending/queued submit,
  cancellation request or user timeout does NOT constitute final proof.
- The operation slot is retired only once, after the final result is
  validated and no buffer inspections remain. A reused slot increments
  generation; stale completions cannot retire a different request.
- If completion arrives while a `with_buffer` inspection still holds
  a short lease, finalization returns `Busy`; the future native backend
  MUST retain the OS completion and retry after the inspection ends.
  The present source does not yet implement that backend queue.

## Completion-to-callback handoff

The returned `ConfirmedCompletion` retains the exact native CodeImage
as a `RetainReason::Callback` pin, after changing classification from
`NativeIo`. The transfer occurs without an unprotected unload gap.
The OS no longer needs the buffer, but the native completion callback
still might execute old version code.

`ConfirmedCompletion::dispatch` invokes the mapping callback outside
the operation-table lock, returning a `PinnedResource<R>` so that
returning a guest-native closure or object cannot escape the pin.
On a callback panic, its payload is destroyed before the Callback
pin is released, and the call returns `CallbackPanicked`.

For synchronous `with_buffer` execution, callback panic payloads are
also disposed of while the buffer lease's image pin remains active.
The method reports `CallbackPanicked` rather than unwinding after its
last native pin was destroyed.

## Process-local registered callbacks

`ucell-lifecycle::CallbackRegistry<F>` is a bounded callback directory
with process-unique registry IDs and monotonic callback sequence IDs:

- `register(ImagePin, F)` only accepts `RetainReason::Callback` pins.
  Capacity/closed/invalid registration failures destroy callback
  captures after releasing its table lock.
- `acquire(CallbackId)` returns an owned `CallbackLease<F>`. A racing
  unregister either allows the lease to be acquired or denies it;
  it cannot yield a freed callback.
- `unregister(CallbackId)` removes the registered entry while locked,
  but executes guest/native destructor glue **outside** that lock.
  In-flight leases continue holding the old image.
- `CallbackLease::invoke` is lock-free for user code and retains the
  original image on both callback panic payload Drop and its returned
  `PinnedResource<R>`.
- `shutdown()` seals registration and acquisition; existing leases
  remain valid. The registry's Drop performs the same cleanup.
- A raw native code pointer registered directly with a foreign C API
  MUST NOT be published as an unprotected pointer into `F`.
  External callbacks must use a stable Host trampoline that resolves
  `CallbackId` into a strong lease before calling guest code.

## Limitations and final verification

This is a backend-independent contract and source-level callback
registry, NOT a complete IOCP/epoll submission implementation. It
does not make ordinary arbitrary FFI calls or Windows
`CancelIoEx` intrinsically safe. The OS backend is responsible for
lifetime-proofed kernel OVERLAPPED ownership, retained final
completion events when `Busy`, generation validation, and stopping
callbacks before releasing a native image.

New source tests cover arm/reject/complete transitions, cancellation,
stale IDs, concurrent buffer inspection, callback panics and result
ownership, callback unregister concurrent with in-flight invocation,
and destructor reentrancy. No compilation/tests/sanitizers or actual
Windows/Linux kernel I/O were executed in this development stage.
