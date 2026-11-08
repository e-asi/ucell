# Atomic schema-tagged Actor dispatch results

ProgramCell now offers an internal dispatch_with_version which returns
(execution_schema_version, result) from the very state-migration lock
that selects and executes the Guest program. The old dispatch still
returns only Value and retains its observable behavior.

VersionedActorRef gains try_send_wire_with_versioned_callback. Its
one-shot completion receives Result<(actual_schema_version, Value),
GuestError>, making response migration choices refer to the exact
program version that committed the state mutation rather than a
version read before/after a concurrent hot upgrade.

The callback still runs outside the program-state lock, is
panic-isolated, and does not block waiting for another Actor. Mailbox
Full returns the ORIGINAL WireEnvelope for ingress retry.
No build/tests have been executed.
