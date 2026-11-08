# Canonical Wire reply frame v1 (separate from Actor requests)

The TCP response path has its OWN envelope magic UCELRPLY and cannot
be accidentally decoded as a UCELWIRE Actor invocation. Each reply
includes actor_type_id, schema_version, nonzero request_id and
ReplyStatus: Ok, GuestFailure, InvalidRequest, Overloaded or Unavailable.

A 4-byte little-endian frame length prefixes the response. Inside,
version 1 has a tagged header, ucell-schema canonical Value payload
and SHA256 payload/header integrity checksum; 1 MiB maximum payload
frame including the header. ReplyDecoder reconstructs fragmented
and coalesced TCP reads, validates canonical values and rejects
malformed/corrupted messages without unsafe byte-offset resync.

SHA256 here is an integrity check, NOT a signature, MAC or peer
authentication. The caller must match request_id AND Actor type/version
against its own pending call table, and enforce reply deadlines.

This is source-only and has not been compiled or tested.
