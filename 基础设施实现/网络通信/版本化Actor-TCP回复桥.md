# Nonblocking hot-upgradable Actor TCP RPC responses

ActorWireServer::bind_versioned_routed integrates
VersionedActorRef::try_send_wire_with_callback with the existing
same-socket WireReplyPort. Each incoming canonical WireEnvelope is
admitted directly to the versioned Actor's bounded mailbox. A Full
mailbox returns the original envelope to WireIngress for FIFO retry;
the TCP read credit remains withheld.

At dispatch time, ucell-app performs the existing WireRegistry
adaptation under the SAME actor-state mutex as hot migration, then
commits the handler result. The post-dispatch callback sends either
UCELRPLY Ok(result) or GuestFailure(Null) through the original
connection-bound reply port. The Actor thread never calls a blocking
TCP socket write or waits on a completion channel.

The response header echoes the original wire Schema version, not the
new internal Actor state version. A future typed response adapter will
be required to transform version-specific response Values. Native
CodeImage lifetime, distributed fencing and TLS identity are still
separate work; the callback intentionally suppresses internal Guest
error details in the public response payload.

Source-only feature, no compilation/tests executed.
