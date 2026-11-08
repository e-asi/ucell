# Durable completion replay after an interrupted async Actor

ucell-async-host now includes spawn_durable_restored_pinned (source
ContinuationPlan) and spawn_durable_native_restored_pinned (GuestAsyncV1).

Recovery requires:
- the ORIGINAL pinned/signed CodeImage release ID;
- the exact, canonical saved waiting frame;
- the same stable durable ActorKey + incarnation;
- the original correlated request ID;
- an unmodified, hash-validated durable Inbox.

The Host verifies these against the journal before attaching an Actor.
If the request is Committed, the original reply bytes are queued through
the same serialized ReplyPort, and the Guest's next state runs WITHOUT
rerunning the external effect. If it is IntentLogged, the Actor remains
waiting for a reconciled externally supplied reply. If it is merely
Prepared, recovery fails closed pending explicit dispatch reconciliation.

The Host never silently resubmits a previously marked effect after a
crash or an upgrade. This prevents one unsafe retry class, but is not
end-to-end exactly-once execution or a cluster fencing mechanism.
Source-only tests describe the contract; they have not been run.
