# Async Actor state vs. hot upgrade: source-only acceptance scenario

The new examples/async-ticket-demo combines:
- M:N Actor scheduling and versioned ProgramCell state;
- a fixed-size bounded offload pool for slow external work;
- owned canonical StateTickets;
- serialized additive Actor schema migration;
- revision/CodeImage type-checked mailbox CAS commit.

The first effect begins under v1 and deliberately waits. The Actor then
migrates to v2 while the external effect is still pending. Its stale
v1 ticket must fail with StateConflict, without corrupting the newer
v2 state. A second owned ticket from v2 successfully commits an update;
the next Actor message produces result 43.

The scenario exercises a key future compiler invariant: an awaiting
Actor may carry owned values across suspension but MUST NOT retain a
mutable state reference and MUST NOT commit if the underlying state was
modified or migrated. Out-of-band external effects are not rolled back.

At the final validation phase, run:

    cargo run -p async-ticket-demo

No code has been compiled or executed during source-only implementation.
