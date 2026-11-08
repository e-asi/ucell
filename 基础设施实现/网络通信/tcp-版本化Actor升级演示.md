# TCP Wire → VersionedActorRef live migration scenario

A new source-only ucell-net regression test constructs:
- a credit-gated nonblocking TCP accept/read reactor;
- a bounded stream decoder for WireEnvelope frames;
- WireIngress::new_versioned forwarding into the real Actor mailbox;
- a v1 Actor handler with canonical counter state;
- a v2 additive Actor state schema with an enabled flag and a v2
  message catalog that remains backward-compatible with v1 messages.

The same connected TCP client sends v1 request #1, gets the Actor
counter to 7, then the Actor is migrated to v2 while the connection
stays open. The client sends v1 request #2; the Actor's execution turn
adapts it to v2 under the same migration lock and reaches counter 14
with the new field preserved.

Request identity differs across both messages so replay protection
does not suppress the second update.

This is an executable acceptance scenario as source, NOT a verified
run. It does not prove authenticated transport, exact-once delivery,
distributed consensus, DLL ABI conformance or production throughput.
