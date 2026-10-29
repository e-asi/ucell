# Backpressure and automatic retry integration scenario

The ActorWireServer test suite now includes a real loopback TCP
scenario with three consecutive canonical Wire messages and a
downstream Actor mailbox capacity of ONE.

The first Actor turn is deliberately blocked; the next incoming
messages may fill the mailbox and enter WireIngress's bounded
per-connection FIFO. The shared WireRetryDriver periodically retries
without a thread per socket. When the Actor is unblocked, all request
identities must be delivered exactly once and in their original
intra-connection order. The test also checks that no fourth message
was invented.

This is an in-process delivery ordering test. It is NOT a distributed
exactly-once guarantee, a crash recovery test or network authentication.
The source regression has not been executed.
