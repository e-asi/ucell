# Start-paused TCP listener publication

TcpReadReactor::bind_credit_controlled_paused creates a real Mio TCP
listener but initially removes READABLE interest from Poll. It cannot
accept an inbound socket before ReadHandle::start_accepting() is
successfully queued and executed.

This enables safe two-phase startup of a routing service: construct its
ReadEvent Actor, bind the socket, install WireIngress and RetryHandle,
and only then enable accepting. It eliminates the race in which an
external connection arrives while the Actor route is still None.

StartAccepting is idempotent. Connection capacity backpressure still
temporarily deregisters the listener until a session slot frees.

No compile/test/runtime validation has been executed yet.
