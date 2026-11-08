# Native I/O buffer lease and completion fencing

OperationTable::with_buffer now obtains a BufferLease during each
synchronous nonblocking syscall/callback, retaining an Arc<[u8]>,
the exact CodeImage NativeIo pin, and an incremented inspection count.

OperationTable::complete returns OpError::Busy while any lease remains.
It can finalize only after the last lease drops, ensuring no caller
prematurely reclaims bytes or native code while another thread is
actively using the buffer. Cancellation still only marks intent.

The lease destructor decrements usage under a short table lock, and its
ImagePin destructor executes AFTER that lock is released. Rust unwinds
through the inspection closure safely execute this destructor.

This is NOT the kernel final-completion protocol for Windows overlapped
IOCP reads. A separate exclusive mutable-buffer lease and kernel
completion fence remain to be implemented.

Regression cases are provided as source but not executed.
