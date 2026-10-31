# Absolute deadlines for incomplete outbound RPC replies

A peer can send a plausible UCELRPLY frame-length prefix and then stop.
Previously the client ReplyDecoder could keep an incomplete frame in
memory indefinitely after the outstanding RPC call book became empty:
Mio Poll had no pending timeout and could sleep without a wakeup.

`ClientLimits.partial_reply_timeout` now defaults to 10 seconds and
must be nonzero. The existing Mio worker records the first time it
observes an incomplete reply. This is an **absolute** deadline:
trickling bytes does not refresh it.

The worker polls with the earlier of its next registered RPC deadline
and its current partial-response deadline, even when there are no
pending calls. At expiry, terminal connection teardown drops decoder
buffers, refunds queued outbound reservations and settles pending
receipts as `CallError::Closed`. A completed response clears the
partial-frame timer.

Regression test source covers a prefix-only malicious peer with an
empty call book and zero-deadline configuration. No compilation or tests
have been executed, in keeping with the source-only development policy.
This is process-local resource protection, not remote authentication
or durable delivery proof.

If one socket read completes an old partial frame and starts another,
the newer frame gets a fresh absolute timer; a completed frame never
borrows a stale earlier frame's timeout. A deterministic source test
covers completion, coalesced next-frame prefix, and trickled bytes.
