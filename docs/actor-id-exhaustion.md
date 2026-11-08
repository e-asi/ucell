# Non-reusable process-local Actor IDs

Runtime::spawn now allocates ActorId.slot through checked atomic
fetch_update. It returns RuntimeError::ActorIdExhausted instead of
wrapping the u64 counter and potentially confusing stale addresses
with a new Actor. The last available slot is MAX-1; MAX is reserved
as the terminal exhausted counter state.

Generation remains 1 in the current process-local runtime because
Actor slots are never reused. A future distributed Actor registry
must include durable node incarnation and fencing epoch, and must
not mistake this local slot for a globally unique Actor identity.

Source-only regression included; no cargo tests were executed.
