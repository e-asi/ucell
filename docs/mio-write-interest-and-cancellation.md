# Write-only Mio socket readiness lifecycle

The shared TCP write reactor now keeps idle write-only sockets deregistered
from the OS pollset. It registers Interest::WRITABLE only when its queue
becomes nonempty, and deregisters once all writes finish or are cancelled.
This avoids busy-looping on a level-triggered writable socket or on unread
inbound data when no sending is required.

A fresh command always Waker-notifies the poll thread. The reactor handles
Interrupted poll calls without treating them as fatal. The zero-length
write path completes and releases its NativeIo pin without sending bytes.

OpToken generation/cancel completion remains owned by ucell-io; a cancelled
partially written operation reports the number of bytes actually sent.
Final Windows/Linux native tests and high-load profiling remain pending.
