# Versioned Actor message wire (experimental)

ucell-wire defines a bounded canonical binary frame with:
magic UCELWIRE (8), major u16, flags u16 (must be 0), Actor type ID u128,
message schema version u32, message/handler ID u32, request ID u128,
payload length u32, SHA256 integrity digest, and canonical ucell-schema
argument Record. The maximum frame is 1 MiB.

This checksum is NOT an authentication mechanism. Node-to-node transport
must use mutual authentication, authorization and replay protection. Request
IDs are correlation identifiers only; exactly-once delivery is not promised.

WireRegistry registers per-Actor, per-message-ID, per-version typed schemas.
All published argument field IDs must remain stable and nonzero. New versions
may add typed optional-default arguments but cannot silently remove, rename
or retype existing argument fields. Adapters migrate old arguments to the
active Actor schema version and emit the native guest Record with field 0
equal to Value::U64(handler_id). Adaptation is forbidden when targeting an
older version.

Existing unversioned local Actor Value::Record calls remain available for
compatibility. To prevent adaptation races during concurrent hot upgrades,
the Host must perform versioned adaptation while holding the same ProgramCell
mutex that guards handler execution and state migration. Cross-node wire
version negotiation and versioned reply schemas still need implementation.

Not the frozen ARB v1 or official network wire ABI; no runtime or test
execution has been performed in the source-only development phase.
