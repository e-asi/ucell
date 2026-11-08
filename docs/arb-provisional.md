# Provisional signed ARB profile

Current ARB encoder/decoder is a deliberately limited experimental binary
profile, NOT the final v2.2 plan's canonical-CBOR interoperability standard.

- Fixed magic ARBBNDL1; format major=1, ABI-major, manifest length, entry count,
  monotonic release counter, target length, key id length, SHA256 content root
  and Ed25519 signature.
- Deterministic sorted path index, each entry has type, size, stored SHA256 and
  logical SHA256. No compression is supported.
- Signature is domain separated and authenticates content root, target, ABI,
  signer key id and release counter. Payload hashes cover all content bytes.
- Limits: 1 MiB manifest, 4096 entries, 128 MiB per entry, 512 MiB total.
- Bundle inspection requires verification using a caller-pinned public key;
  no untrusted code is ever loaded by the ARB crate or offline CLI.
- Case-folding path collisions, absolute and traversal paths, unknown section
  kinds, unaccounted trailing bytes and unknown mandatory version are rejected.

Open items: canonical CBOR byte profile and golden vectors, streaming verifier,
signer revocation and external trust policy, secure immutable extraction/cache,
system DLL dependency closure, TOCTOU defense and official spec freeze.

CLI intended usage (key material must be managed off-repo):

    cargo run -p ucell -- bundle sign ./package x86_64-unknown-linux-gnu private.key release-dev 1 game.arb
    cargo run -p ucell -- bundle verify game.arb release-dev public.key 1

No intermediate build/tests have been executed at the current stage.
