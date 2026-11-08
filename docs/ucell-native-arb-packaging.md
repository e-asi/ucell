# Native Actor signed ARB packaging — source-only design

Status: **uncompiled, unexecuted, not production-validated**.
Branch: `feature/runtime-s0`. The experimental ARB-v1 binary
envelope remains provisional, not final canonical-CBOR/RFC.

## Scope and release invariant

A signed release must bind the native DLL/SO, the compiler-produced
Actor MessageCatalog, the canonical async Handler directory and
all post-await state mutation patches to ONE Ed25519 root. A state
patch sitting beside a DLL in a generated project is NOT authorized
by the Host. `ReleaseManager::prepare` reads patches ONLY from the
signature-verified `.arb` entry set before loading any native image.

New crate: `crates/ucellc-packager`
(`NativeActorArtifacts`, `ExpectedGeneratedMetadata`).

The collector includes only known, bounded regular files; it rejects
symlink artifacts, oversized binary/metadata, malformed actor module
paths, inconsistent Actor schema, incompatible/overlapping sync and
async handler IDs, invalid patch types and single+multi patch
conflicts. It does not recursively crawl directories or sign arbitrary
source assets. The source compiler profile is regenerated during
CLI packaging so generated metadata MUST match exact current
`.cer` compiler output, not merely its schema version.

## Signed entry layout

| Original project file | Signed ARB path |
|---|---|
| Compiled native DLL/SO (provided explicitly) | `native/<basename>` |
| `message-catalog.bin` | `metadata/message-catalog.bin` |
| `initial-state.bin` | `metadata/initial-state.bin` |
| `actor-async-contract.bin` | `metadata/actor-async-contract.bin` |
| `actor-async-patch.bin` (one async handler) | `metadata/actor-async-patch.bin` |
| `actor-async-patches.bin` (Hybrid multi-handler) | `metadata/actor-async-patches.bin` |

The last two paths are mutually exclusive. A multi-handler state
patch directory is valid only with a signed multi-handler async
contract, and each patched ID must exist in that same directory.
Async handlers that never mutate state need no patch entry.

## CLI integration

First generate and build the appropriate profile's native project.
Then sign it using the source-aware command:

```text
ucellc actor-arb-sign INPUT.cer ACTOR VERSION PROFILE \
  PROJECT_DIR NATIVE_FILE TARGET KEY_ID PRIVATE_KEY_FILE \
  COUNTER OUTPUT.arb

PROFILE = sync | hybrid | async:HANDLER
```

For example, for a hybrid Actor whose generated source, native
library and metadata already exist:

```text
ucellc actor-arb-sign bank.cer Bank 2 hybrid \
  build/bank build/bank/target/release/libbank.so \
  x86_64-unknown-linux-gnu local /secure/ed25519.seed \
  17 build/bank-v2.arb
```

The key file contains exactly 32 raw Ed25519 seed bytes. On Unix it
must not be accessible to the group or others; on Windows, set strict
ACLs and protect the containing directory. Generated project
directories must NOT contain the private signing key. Avoid passing
raw secret bytes via command-line arguments. The command will never
overwrite an existing ARB path, and uses `sync_all` (plus Unix
parent-directory sync) after writing the new bundle.

The source, handler, state version, compiled native binary, target
and signing key are provided by the operator. The command recomputes
the trusted Actor schema and expected metadata from `INPUT.cer`,
collects the exact native bytes and companion metadata once, checks
all metadata byte-for-byte against the source-regenerated outputs,
signs the IN-MEMORY immutable Bundle and self-verifies it through
`ucell-arb::verify`. The bundle `release_counter` must be
positive and externally managed as a monotonic rollback floor.

**Important remaining safety gap:** native binary bytes are signed,
but the command cannot independently prove that an arbitrary
provided binary was compiled from the exact supplied source. For a
fully reproducible/trusted release pipeline, native compilation,
artifact provenance, compiler/toolchain hashes, trusted build
environments and signing should be bound under one provenance
attestation. The generated .cer metadata consistency guard does
NOT by itself prove native binary/source correspondence.
Operating system loader dependencies and code-signing policy remain
separate requirements.

## Acceptance still pending

- Actually build the packager, CLI and runtime; execute packaging
  and signature roundtrip/tamper tests on Linux and Windows.
- Verify native library load from a signed bundle after schema,
  handler and patch validation for both standalone async and Hybrid.
- Test malicious symlinks and concurrent file replacement, Windows
  ACL/key management, backup/restore, corrupted ARB and monotonic
  release counter rejection.
- Prove true source-to-binary reproducibility / trusted build
  provenance, ABI consistency and native dependency trust.
- Prove Actor StateTicket CAS, migration and durable inbox safety
  under process kill, network partition and real external Effects.

This stage is only source code and unexecuted test fixtures; never
treat the signing command as a production release pipeline yet.
