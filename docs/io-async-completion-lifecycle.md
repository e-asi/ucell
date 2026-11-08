# Native async I/O and callback lifetime protocol (source-only)

The `ucell-io` OperationTable now has two intentionally separate profiles:

| Profile | Begin | Submission | Finalization |
|---|---|---|---|
| Synchronous Mio nonblocking write | `begin` / `begin_pinned` | One short blocking-free `with_buffer` closure performs `write()` | `complete()` after the syscall and all leases have returned |
| Kernel-asynchronous IOCP send/receive | `begin_async_pinned` (send), `begin_async_receive_pinned` (recv) | `arm_async` BEFORE issuing `WSASend` or `WSARecv` | `unsafe acknowledge_async` on final GQCS acknowledgement; claim `IocpEvent` from ready FIFO |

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
- `acknowledge_async` (unsafe, requires final OS completion proof)
  retains one completion in its original slot even when a short
  `with_buffer` lease remains active. Duplicate acknowledgement is
  rejected with `CompletionPending`. A late cancel or new inspection
  cannot change the already-snapshotted completion result.
- When the last inspection finishes, its RAII `BufferLease` enqueues
  the operation token in a bounded ready FIFO and signals a Condvar.
  `try_take_ready_async`/`wait_ready_async(timeout)` transfer the
  NativeIo pin into the completion callback pin and free the slot.
  No completion event must be retried or thrown away on `Busy`.
- The legacy unsafe `complete_async` remains for callers with no
  overlapping short inspection; it deliberately rejects any token
  already acknowledged through the queued API. New kernel drivers
  should prefer `acknowledge_async` and consume the ready queue.
- `shutdown` seals admission and requests cancellation, but does
  not finalize kernel operations. Its `ShutdownPending` snapshot
  identifies Prepared/Armed/synchronous live operations. Host drivers
  must perform final OS cancellation and acknowledgement for Armed
  operations and synchronous settlement for the Mio path.
- `abort_prepared_after_shutdown` can release slots provably NOT
  handed to the kernel; slots with outstanding inspection leases
  are skipped and may be retried after they finish. `OperationStats`
  reports prepared, awaiting-kernel, deferred-by-inspection, ready
  and synchronous counts.
- As an emergency safety fallback, dropping OperationTable with a
  still-Armed, unacknowledged operation intentionally leaks its native
  CodeImage pin and stable buffer rather than freeing memory that
  the kernel may still be accessing. This is NOT normal cleanup:
  a production backend must retain its Arc<OperationTable> and drain
  every OS completion before destruction.

## Native-owned results escaping short buffer access

The ordinary `with_buffer` API is intended for immediate, plain
kernel-call results (byte counts, simple errors, numbers) that cannot
invoke old code after returning. Native/guest-owned results must use
`with_buffer_pinned`, which first obtains an independent strong
NativeIo ImagePin for the precise operation, then returns
`PinnedResource<R>`. This keeps guest destructor glue, copied callable
wrappers and foreign objects alive beyond the original short buffer
lease, even if the underlying I/O token later completes. Unpinned
operations are rejected by the guarded variant.

This is an opt-in safe wrapper; C pointers exported through arbitrary
Rust values without a declared image ownership contract are still
unsupported. Future native async drivers should exclusively use the
guarded variant whenever a guest/native result could escape.

## Completion acknowledgement and drain boundary

The OS completion driver calls `unsafe acknowledge_async(token, result)`
ONLY after the kernel has definitively finished using that token's
buffer. The slot owns the unique immutable result, including the
cancel-requested bit as it stood at acknowledgement time. Multiple
completions cannot enqueue duplicate tokens.

The backend then drains `try_take_ready_async()` in a loop or blocks
on `wait_ready_async(timeout)` from a dedicated management thread;
this must NEVER run on an Actor scheduler worker. The queue size is
bounded by the operation table capacity because each live slot owns
at most one final acknowledgement.

**Windows full-duplex IOCP implementation source added:**
`windows_iocp::IocpTransport` (also exported as `IocpWriter`) uses
CreateIoCompletionPort, WSASend, WSARecv, GetQueuedCompletionStatus and
CancelIoEx. Send contexts hold an immutable KernelBuffer Arc; recv
contexts exclusively own their kernel-writable Box<[u8]> and native
flags. The OperationTable never aliases recv bytes as immutable Arc.
Both directions share final acknowledgement, a bounded ready FIFO,
and pinned `IocpEvent` dispatch. `drain_until` preserves completed
event ownership on OS errors. This remains an UNCOMPILED source
implementation; AcceptEx is now implemented as a separate bounded native listener
with explicit socket handoff (see `docs/windows-acceptex-listener.md`).
Default EchoServer/Wire integration and a full Linux stream-I/O
driver remain incomplete. The existing Mio reactor
still runs its normal readiness path. See
`docs/windows-iocp-driver.md`.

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

The portable lifetime contract and callback registry now have an
initial concrete Windows **full-duplex send/receive IOCP** user.
They do not yet constitute a complete IOCP AcceptEx server or Linux
kernel-native async stack, nor do they make arbitrary FFI calls or
Windows `CancelIoEx` intrinsically safe. The OS backend is responsible for
lifetime-proofed kernel OVERLAPPED ownership, retained final
completion events when `Busy`, generation validation, and stopping
callbacks before releasing a native image.

New source tests cover arm/reject/complete transitions, cancellation,
stale IDs, concurrent buffer inspection, callback panics and result
ownership, callback unregister concurrent with in-flight invocation,
and destructor reentrancy. No compilation/tests/sanitizers or actual
Windows/Linux kernel I/O were executed in this development stage.
