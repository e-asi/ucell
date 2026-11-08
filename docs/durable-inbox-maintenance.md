# DurableInbox offline checkpoint and rollback-fenced maintenance

Status: **source implementation; uncompiled and untested**.
Branch: `feature/runtime-s0`. The v2.2 language/runtime plan remains
authoritative. This does not implement automatic online log rotation,
consensus, TLS, provider exactly-once, or protected storage.

## Why this exists

`ucell-inbox` historically grew by three append+fsync transitions per
request (`Prepared -> IntentLogged -> Committed`), with a hard 64 MiB
per-file cap. Truncating this journal discards dedup fingerprints,
successful response bytes and the `IntentLogged` uncertainty fence.
A restart could then execute the same external payment/database effect
a second time. Restarting the sequence from one also defeats the
existing independent high-watermark check.

This milestone adds a **full-state, offline checkpoint**, not a
garbage collector. It removes obsolete *transition records* while
retaining **every request**. A committed request's stored response is
preserved byte-for-byte; `IntentLogged` remains uncertain. Consequently
a large number of unique stored requests may still exceed 64 MiB.
Request expiration/retention demands a separate explicit policy and
trusted provider-level idempotency contract.

## Checkpoint binary v1

An optional checkpoint occupies the beginning of a journal. Existing
normal `UCELINBX` records follow it unchanged.

| Field | Size | Encoding |
|---|---:|---|
| `UCELSNAP` marker | 8 B | literal |
| Original source sequence | 8 B | little-endian u64 |
| Original source hash-chain tip | 32 B | SHA-256 digest |
| Snapshot request count | 4 B | little-endian u32 |
| Snapshot payload length | 4 B | little-endian u32 |
| Checkpoint body digest | 32 B | SHA-256, domain-separated |
| Canonical request rows | bounded | sorted by durable Actor ID, incarnation, request ID |

Each request row stores Actor durable ID (u128), incarnation (u64),
request ID (u128), exact release ID (32 B), request fingerprint
(32 B), phase (u8), frame length (u32), response length (u32),
canonical request frame and optional canonical committed response.

Rows cannot duplicate keys, appear out of order, change the original
release/fingerprint or include a committed state without a valid
response. Each frame is validated with `ucell-schema::decode` and
bounded to 1 MiB. Snapshot payload and following append log share
the 64 MiB cap. A digest mismatch, truncated row, noncanonical value,
invalid phase or duplicate key makes reopening fail closed.

The checkpoint digest is domain-separated from the existing journal
hash domain and becomes the *previous hash* of the first subsequent
`UCELINBX` transition. Its sequence is **source_sequence + 1**.
A compacted log never resets the global sequence counter.

## Preflight observability

`DurableInbox::maintenance_status()` returns a read-only
`MaintenanceStatus` snapshot: total bytes, estimated full-state
checkpoint bytes, number of Prepared/IntentLogged/Committed entries,
current fsynced sequence, sealed flag and poisoned flag. It only scans
the in-memory request map; it does not write, seal or fsync.

A `None` checkpoint estimate means a full snapshot cannot fit the
current 64 MiB limit (or encountered invalid state). **Do not drop
deduplication history** to force it to fit. An estimate that is
larger than the original journal means full-state rewriting will not
save space; a separate retention protocol is needed.

Use this read-only preflight before stopping a long-running service.
A positive estimate is not proof that no Effects are still active:
the Host must independently quiesce native callbacks, suspension
frames, pending timers and provider operations.

## Operator-only hand-off sequence

1. Stop network admission, quiesce all signed Actor native work,
   timers, callbacks and external Effects, and obtain a stable
   **exclusive ownership fence** outside these files.
2. Use the safe default `inbox.export_checkpoint(&new_path)`.
   It refuses any `IntentLogged` entry with `Error::Unresolved`
   **without** sealing the journal.
3. If some external effects remain uncertain, verify the old Host
   and Effects have already stopped, then use the conspicuous
   `export_checkpoint_preserving_uncertain(&new_path)`. It keeps
   every uncertain request and its original identity. It does not
   retry or settle any effect.
4. Under the per-inbox mutex, the writer validates full-state size,
   seals further writes/replay, fsyncs the source journal, and writes
   a new `create_new` destination with `write_all + sync_all`.
   Unix additionally fsyncs the destination directory. The original
   path is never renamed, removed or modified.
5. Independently store `CheckpointMetadata::anchor()` in a
   **trusted** external control plane. Persist source sequence,
   source digest and checkpoint digest. Saving these solely inside
   the new journal directory cannot prevent tampering/rollback.
6. Drop/stop the entire OLD Runtime and all references to the old
   `DurableInbox`. Verify there is no stale writer, OS process,
   Actor continuation, in-flight FFI callback or directory lease.
7. Acquire the NEW owner/epoch fence, then open
   `DurableInbox::open_checkpoint(new_path, trusted_anchor)`.
   Standard `open()` and `open_with_floor()` intentionally reject
   a checkpoint file without the externally supplied anchor.
8. After subsequent fsynced requests, independently advance the
   high-watermark. Use
   `open_checkpoint_with_floor(path, anchor, min_sequence)`.
   For exact final-log protection store `checked_head()` as
   `JournalHead { sequence, tip }` in a separate trusted authority
   and use `open_checkpoint_with_verified_head(...)`.

These APIs **do not** obtain a distributed leader lease by
themselves. An operator must ensure that the old and new source
files never become simultaneously active as independent writers.
The old file is preserved for audit and disaster recovery, not as a
casually activated rollback target. A failover must respect the
independent high watermark and original Actor ownership epoch.

## Minimal standalone code sketch

```rust
use ucell_inbox::{DurableInbox,CheckpointAnchor};

let inbox = DurableInbox::open(&old_path)?;
// In production: quiesce the entire Actor/Effect runtime FIRST.
let metadata = inbox.export_checkpoint(&new_path)?;
let anchor: CheckpointAnchor = metadata.anchor();
// Persist anchor independently using an authenticated and monotonic
// external authority. Do not claim safety until that succeeds.
drop(inbox);

// In a newly fenced Runtime/process, using the externally stored
// anchor, NOT one parsed from the checkpoint itself:
let reopened = DurableInbox::open_checkpoint(&new_path, anchor)?;
// Full-state Prepared/Uncertain/Committed replay semantics remain.
```

This is a sketch, not a safe generic CLI: application-level
ownership, provider reconciliation and lifecycle shutdown must be
implemented and verified before a real cutover.

## Failure matrix

| Failure | Required behavior |
|---|---|
| `Unresolved` on default export | No seal, no mutation; quiesce or choose explicit preservation |
| Snapshot too large / invalid state | Reject before sealing; keep original writer usable |
| Existing destination | `create_new` refuses overwrite; source remains sealed, restart from old source if needed |
| Crash mid-destination write | Do not activate partial checkpoint; original journal is intact |
| Directory flush unsupported or fails | Treat export as failed; original journal remains authoritative |
| Missing external anchor | Checkpoint reopening fails closed |
| Wrong source sequence/digest | `Rollback`, no Actor work |
| Same-sequence edited checkpoint | Checkpoint digest mismatch or trusted-anchor mismatch, no Actor work |
| Truncated later append tail | `Corrupt` or external `min_sequence` rejection |
| Later records edited but rehashed | Exact independently verified `JournalHead` must reject |
| Original `IntentLogged` entries | Remain uncertain after restart, never automatically reexecuted |
| Original Runtime still alive | Unsupported; operator must stop it and enforce ownership fencing |

## Source-only verification fixtures

Added tests for preserved `Prepared`, `IntentLogged` and
`Committed`, exact replay bytes, globally increasing sequence,
independent external checkpoint anchors, opened source retention,
rejected sealed writes, existing destination refusal, tampered bytes,
strict final chain-head verification and floor enforcement.

**No compilation, execution, cargo test, Windows/Linux crash injection
or power-loss durability exercise has been performed.** The final
acceptance gate must include partial writes, fsync faults, Windows
directory-entry durability, file-replacement attacks, concurrent
native Effect teardown and external leader lease loss.

Further work: retention/tombstone contract, multi-segment automatic
rollover, continuous externally anchored chain-tip publication,
independent ownership/consensus, storage encryption/access controls
and operational migration tooling.


## Online rollover follow-up

An additional same-Arc online rollover prototype is now available.
See `docs/durable-inbox-online-rotation.md` for the CAS-ledger
publication protocol, external owner epochs, successor selection and
remaining safety gaps. The offline `export_checkpoint` API here is
**unchanged** and must not be mistaken for an online writer handoff.
