# First-frame handshake deadline for silent TCP peers

A new accepted TCP socket has a 15-second default absolute deadline
for delivering its FIRST complete, validated WireEnvelope. This
deadline starts at Accepted and is not refreshed by arbitrary trickle
bytes. Once a complete frame arrives, the handshake deadline is
cleared; separate per-frame assembly deadlines remain active for
future incomplete frames.

WireRetryDriver now considers the earliest first-frame and partial
frame deadline, even with no Actor mailbox backlog. Expiration closes
the connection and releases incomplete-frame and queued-message
budgets. InboundLimits.first_frame_timeout controls the policy.

No network-peer identity or TLS handshake is provided by the Wire
protocol: the term handshake here means ONLY the first complete
WireEnvelope. No tests have been compiled or executed.
