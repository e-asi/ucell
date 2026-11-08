# Mio read acceptance and mailbox backpressure regression

The accept loop now drains a ready listener until WouldBlock or
max_connections rather than returning after 128 accepted sockets.
Under edge-triggered readiness, a fixed accept batch can leave queued
connections stranded with no subsequent readiness notification.

A source-only regression test holds a small Actor mailbox temporarily
backpressured while a TCP peer sends several chunks. The reader must
retain at most one undelivered chunk for each connection and deliver the
full byte sequence after the Actor resumes.

The test is not yet compiled or executed, so this is not measured
evidence of correctness or capacity under production load.
