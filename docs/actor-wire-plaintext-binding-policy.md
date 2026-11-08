# Safe defaults for Actor Wire TCP ingress

ActorWireServer defaults to binding only explicit loopback addresses.
Attempting to bind 0.0.0.0, ::, a LAN interface or a public
interface without setting InboundLimits.allow_unauthenticated_remote
produces PermissionDenied before the listening socket is created.

ucell-wire v1 contains an unkeyed SHA256 checksum. This detects
accidental bit corruption but does NOT authenticate a peer or protect
against message forgery, observation or active interception. Remote
plaintext binding must be a deliberate, visible unsafe choice until
TLS or a mutually authenticated transport is implemented.

InboundLimits now exposes independent pending-frame count, exact
per-connection byte and aggregate queued-byte limits. The
ActorWireServer installs these into WireIngress BEFORE opening the
listener gate, rather than using unconfigurable hidden defaults.

A separate global budget is still required for incomplete decoder
frames; this patch bounds only decoded pending messages. No build,
integration or security testing has yet executed.
