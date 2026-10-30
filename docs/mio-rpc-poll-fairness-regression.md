# Source-only sustained command intake and reply fairness regression

A loopback ActorWireServer receives 300 canonical one-way
UCELWIRE messages over a single WireClient TCP connection. The
client then issues a correlated RPC on that SAME connection.

The test keeps both the outbound client command channel and
inbound service request flow busy, then verifies the RPC can still
complete with a correct UCELRPLY status/body and that all 300
preceding notifications were observed by the receiving Actor.

This test specifically guards the virtual-readiness Poll starvation
bug: finite per-turn command counts alone did not refresh Mio kernel
readiness under sustained backlog. It is source-only and has not
been run or performance benchmarked.
