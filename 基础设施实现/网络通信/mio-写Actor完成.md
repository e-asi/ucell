# Native pinned TCP writes delivered directly to Actor mailboxes

WriteHandle::send_to_actor accepts a connected socket ID, owned bytes,
a NativeIo ImagePin, an ActorRef<M> and a typed completion mapper.
It registers a generation-tagged OpToken, submits the write through
the bounded Mio command queue, and reports completion using
ActorRef::try_send, with NO per-request thread or blocking receiver.

A second Callback-classified pin protects the completion mapper and
its native capture destructor separately from the NativeIo pin.
Completion mapping is isolated against panics so it cannot kill the
I/O reactor.

Rejected commands release their potentially native-owned captures
outside the admission mutex to avoid destructor reentrancy deadlocks.
A Waker failure after successful admission is not misreported as an
unsubmitted operation.

On Actor mailbox overload or shutdown, delivery is best-effort and
may fail without retry. Production must integrate an explicit
bounded retry/backpressure policy and application acknowledgement.
Signed ABI, stress and platform verification remain pending.
