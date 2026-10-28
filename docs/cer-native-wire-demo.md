# Signed message-catalog, versioned .cer native upgrade example

This source-level scenario intentionally uses an INSECURE known signing key.
It is not a production trust-chain example.

1. ucellc actor-build produces native guest .so/.dll, initial-state.bin and
   message-catalog.bin for V1 and V2 Player.cer.
2. The demo constructs a signed experimental ARB for each version containing
   BOTH the native library and the generated message-catalog.bin.
3. It verifies both bundles using the configured public key and reads catalogs
   ONLY from verified bundle entries; unverified catalog bytes are not installed.
4. It constructs an unpublished versioned WireRegistry from both catalogs,
   rejecting missing/changed stable IDs or incompatible argument schema.
5. A TCP client sends ADD/GOLD as V1 wire messages. Their canonical payloads
   are adapted under the Actor's exact execution/migration lock.
6. It activates and migrates V2 while preserving the same TCP connection and
   old V1 wire messages; new V2 ENERGY handler is also available.

No test or compile has yet been executed. Host wire checksum is NOT message
authentication, and a static demo signer provides no real publisher trust.
Mixed-version reply schemas, distributed authorization, replay protection
and final ARB canonical-CBOR v1 are still pending.
