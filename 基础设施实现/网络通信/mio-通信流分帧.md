# Incremental TCP framing for versioned Actor Wire messages

ucell-net::wire_frames adds an unambiguous 4-byte LE payload length
prefix around the already-defined ucell-wire v1 canonical envelope.
The prefix excludes its own four bytes; its payload must not exceed
ucell_wire::MAX_FRAME (1 MiB). The inner envelope already encodes stable
Actor type, message handler ID, schema version, request correlation and
a SHA256 integrity checksum.

WireDecoder accepts arbitrary TCP byte chunks, retaining at most one
incomplete frame. It handles both TCP fragmentation and coalescing,
emits complete canonical WireEnvelope objects in order and refuses
zero-length, oversized or invalid-checksum frames. Any parse error
poisons the decoder and requires connection teardown; it cannot
silently skip arbitrary bytes and resume at an untrusted position.

The checksum is NOT authentication. Real cross-node transport still
requires authenticated TLS/QUIC, peer identity, replay protection and
Actor ownership/epoch fencing.

These codecs are source-only and have not been built or tested yet.
