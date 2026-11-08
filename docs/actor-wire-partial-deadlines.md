# Absolute incomplete Wire frame deadline

WireIngress records a monotonic Instant when a new TCP frame first
becomes incomplete. Subsequent trickle bytes do NOT reset its deadline.
When the frame completes its timer clears; if one feed completes an old
frame and starts the next frame, the new incomplete frame gets its own
start timestamp.

InboundLimits.partial_frame_timeout defaults to 10 seconds. The single
WireRetryDriver waits until the nearest incomplete-frame deadline even
when there is no downstream Actor mailbox backlog, closes expired
sessions, reclaims their buffer budgets and retries any deferred Close.
No timer or extra OS thread is created per socket.

This is not an idle-connection lifetime limit or a TLS handshake
timeout. Unit-test source exists, but was not compiled or executed.
