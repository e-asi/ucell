# Nonblocking Actor state CAS mailbox receipt

VersionedActorRef::submit_ticket(ticket, candidate) returns CommitReceipt
immediately after bounded mailbox admission. It does NOT wait for the
Actor's state lock, code migration or state validation. An external
async executor can poll try_result() and later arrange continuation
resumption without occupying an M:N Actor scheduler worker.

CommitReceipt::wait(timeout) is provided for blocking external threads.
The earlier commit_ticket synchronous API is now a thin wrapper.

A timeout must NOT be interpreted as rollback: the Commit can already
have executed despite its caller dropping the response receiver.
Revision and exact signed-CodeImage CAS guarantee a duplicate
commit_ticket cannot overwrite subsequent state, but the application
still needs reconciliation for ambiguous completion.

The receipt is an in-process communication handle, not durable
cross-restart proof. The durable Inbox/release reconciliation protocol
must be used for external side effects. Source-only tests are unrun.
