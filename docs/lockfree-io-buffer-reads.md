# Immutable I/O send buffers: lock-free use after token snapshot

OperationTable now owns immutable Arc<[u8]> send buffers rather than
Pin<Box<[u8]>>. The Arc allocation's byte address remains stable while
referenced. A generation-tagged token lookup grabs an Arc copy AND a
cloned NativeIo ImagePin under the short operation-table lock; the
inspection/writing closure then runs OUTSIDE that mutex.

This prevents one slow nonblocking write or arbitrary user-supplied
inspection closure from blocking unrelated operations or deadlocking
when it reenters cancel/complete. If a completion races with an active
inspection, the borrowed immutable bytes and original native CodeImage
stay alive until the inspection returns.

The buffer is READ-ONLY. A future Windows overlapped read/receive API
must have a separate exclusive mutable-buffer lease with kernel final
completion fencing; this API MUST NOT be used for kernel writes into
these immutable buffers.

Regression cases cover reentrant completion and native pin survival.
No code was compiled or tested in this source-first phase.
