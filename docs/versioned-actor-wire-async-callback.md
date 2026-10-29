# Nonblocking versioned Actor Wire result callback

VersionedActorRef::try_send_wire_with_callback enqueues a canonical
WireEnvelope plus an owned FnOnce(Result<Value,GuestError>) completion
callback, returning immediately with a bounded Actor mailbox
admission result. A rejected send returns the ORIGINAL WireEnvelope
on Full/Closed/RuntimeStopped, allowing transport-level backpressure.

The Actor still invokes ProgramCell::dispatch in its serialized turn:
incoming Wire arguments are adapted against the currently activated
program, and state migration cannot race the dispatch mutex. After
dispatch returns, ReplySink::Callback receives the owned result.
Callback panics are isolated from the internal Actor handler loop.

Existing raw, synchronous call_wire and commit_ticket paths keep their
mpsc completion semantics via ReplySink::Channel. This generic
callback does NOT introduce a networking dependency into ucell-app;
a separate Host adapter may encode results and enqueue a socket reply.

The callback is intended to be bounded/nonblocking: it runs in an
Actor turn, so expensive work should instead use a Host effect pool.
No compilation/tests have been performed.
