# Credit-gated Actor Wire ingress

ucell-net::wire_ingress connects three existing components:
1. TcpReadReactor::bind_credit_controlled emits raw TCP ReadEvents.
2. WireDecoder reconstructs and checks length-prefixed ucell-wire packets.
3. WireIngress forwards canonical WireEnvelope objects into the target
   ActorRef's bounded mailbox with no blocking recv or per-client thread.

The adapter owns at most one active FrameDecoder plus a configurable
bounded FIFO of fully decoded WireEnvelopes per TCP connection. A Full
downstream mailbox preserves the unsent envelope at the FRONT of the
queue, stops granting read credits, and returns Backpressured.

When capacity becomes available, the consumer invokes retry(id). Only
after the FIFO is empty does the ingress grant another read credit.
On invalid data or a closed target it closes the affected TCP session.
No bytes from an invalid or partially decoded envelope reach the Actor.

This is an authenticated-message TRANSPORT INTEGRATION HOOK, not
authentication itself. ucell-wire SHA256 checksums detect accidental
corruption but do NOT authenticate network peers. TLS/QUIC, Actor
owner epochs and replay fencing must be added before untrusted traffic.

A real TCP/Actor demonstration test is written but NOT executed.
