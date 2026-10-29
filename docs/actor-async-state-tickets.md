# Actor state tickets for async completion and hot upgrades

ucell-app now offers StateTicket and VersionedActorRef::snapshot_ticket.
Each ticket is an owned canonical encoded state snapshot plus:
- exact signed CodeImage release ID;
- Actor schema type and version;
- monotonic per-Actor state revision.

When external async work finishes, VersionedActorRef::commit_ticket sends a
Commit message through the Actor mailbox. Under the exact same mutex as
normal handler execution and migration, ProgramCell compares release ID,
schema identity/version, revision AND original serialized state bytes.
Only then does it validate/materialize the candidate state and commit an
incremented revision.

Every committed message handler and successful hot migration increments
revision; duplicate replay does not. An old async completion cannot
overwrite state that another message, migration or prior completion
already changed. Conflicts are explicit GuestError::StateConflict;
revision overflow is fail-closed.

The ticket contains no borrowed actor memory, guest pointer or FFI handle.
This is optimistic state fencing, NOT the full compiler ownership/region
proof. A conflicted async external operation is NOT automatically retried,
because its external side effect may have already happened.

The commit API blocks its external caller waiting for an Actor mailbox
result; NEVER call it from an Actor scheduler worker. No compile/test was
executed in this source-only stage.
