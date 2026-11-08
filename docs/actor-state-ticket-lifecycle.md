# Actor CAS state ticket and migration lifecycle

The existing commit_ticket API publishes only through an Actor mailbox.
During static review, migration now also explicitly rejects a target with
a different Actor type ID, and releases old GuestProgram/CodeImage owners
AFTER dropping the exclusive Actor state lock. Native library unload
destructors must not run under this lock.

Normal duplicate replay remains available even if a theoretical revision
counter has reached its maximum, while new mutations fail closed.

A caller timing out while waiting for commit_ticket does not know whether
its queued Commit has already been processed; revision CAS prevents
a duplicate commit, but the caller must reconcile the resulting state,
not blindly resubmit an external side effect.

These source-level changes are not compiled or tested yet.
