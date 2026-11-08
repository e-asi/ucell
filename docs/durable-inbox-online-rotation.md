# DurableInbox online segment rollover + independent owner epoch (working RFC)

Status: **source-only prototype, uncompiled/unexecuted; NOT production safe**.
Branch: `feature/runtime-s0`. Supersedes only the *offline-only* limitation
of `docs/durable-inbox-maintenance.md`; does NOT eliminate its
rollback/retention/uncertain-Effect restrictions.

## 1. What changed

`DurableInbox` now supports an **in-process** online rollover from
one immutable append log segment to a new fully retained checkpoint
segment without replacing existing `Arc<DurableInbox>` identities.
A shared mutex serializes the full handoff against request preparation,
fsync dispatch intent, response completion, and committed replay.

`OwnerEpoch`, `OwnerEpochAuthority` and `OwnerFence` add an
opt-in fail-closed external owner/leader verification layer.
`ActiveSegment` and `SegmentAuthority` define the independently
published successor path, generation, checkpoint anchor and rollback
floor; `open_latest_from_authority` recovers that declared segment,
**never** the most recently modified or lexicographically largest
filename.

The local OS exclusive file lock protects only one physical file
from cooperative simultaneous writers. It is **not** a cluster-wide
Actor owner lease: old and new segment names can coexist, and
different hosts can write distinct files. The external authority
MUST use linearizable CAS and monotonic owner epochs. External
database/payment/message Effects MUST separately reject stale epochs
at their irreversible commit point.

## 2. Owner identity and fencing

```rust
use ucell_inbox::{ActorKey,OwnerEpoch,OwnerFence,OwnerEpochAuthority};
use std::sync::Arc;

let owner = OwnerEpoch {
    actor: ActorKey { durable_id: 123, incarnation: 1 },
    epoch: 27,
    token: 0x12ab,  // nonzero authority-issued lease token
};
// `authority`: independently persisted, linearizable implementation.
let fence = OwnerFence::new(owner, authority.clone())?;
let inbox = ucell_inbox::DurableInbox::open(&legacy_journal)?
    .with_owner_fence(fence)?;
```

When enabled, all existing `prepare`, `mark_dispatched`,
`complete` and authoritative `checked_find` calls verify the
current epoch while holding the per-journal mutex.
A revoked owner, invalid actor identity or failed ownership
verification seals the instance permanently, preventing new
requests and replay. Opening the next owner requires independent
epoch advancement and full journal recovery.

**Limit:** the check and an external Effect are NOT one atomic
distributed transaction. A previously dispatched native callback
can continue after revocation. The external Effect provider must
verify the same epoch, or processing is not safely fenced. A stale
owner check returning success briefly also does not substitute
for such provider-side validation.

## 3. Online rollover ordering

```text
Host owner epoch verified (outside file, via authority)
       |
       v
Acquire shared DurableInbox mutex
       |
       v
Re-verify owner; snapshot ALL dedup keys and phases
       |
       v
Encode deterministic UCELSNAP v1 checkpoint
       |
       v
Fsync source; create_new successor with exclusive file lock
       |
       v
Write successor; sync_all(successor)
       |
       v
Unix: fsync parent directory
       |
       v
External compare-and-publish(owner, old head -> new segment+anchor)
       |
       v
Within SAME mutex: replace active OS File and hash-chain tip
       |
       v
Drop old file lock; resume existing Arc<DurableInbox> requests
```

There is no fallible syscall between a successful external publish
and the in-memory pointer swap; a crash in that window is recovered
by reading the independent authority's newly designated successor.
On an ambiguous publish error the previous instance is **poisoned**
and must not resume writing either candidate. All old segments are
left untouched. A predecessor can be reselected only when the
external authority proves that the newer segment was never published,
and the rollback floor permits it.

`rotate_online(destination, publish)` is a low-level Host hook.
Its `publish(old_head,metadata)` callback must atomically persist
the successor **path, owner epoch and checkpoint anchor**, and must
not invoke methods on the locked inbox. A no-op callback is unsafe.

**Prefer** `rotate_online_managed(destination,next_generation,
&authority)`: it checks that the externally published active
segment matches the in-memory segment path, obtains the current owner,
requires the next generation, and calls `SegmentAuthority::
publish_rotation`. That implementation must enforce generation,
old sequence/digest, owner token and transaction atomicity.
`open_latest_from_authority(owner,authority)` then validates the
published segment, its checkpoint and the current owner.

### Provider-side fencing propagation

The optional owner identity is available as
`DurableInbox::owner_epoch()`,
`DurableWireGate::owner_epoch()`,
`DispatchedWireIntent::owner_epoch()`, and
`DurableActorRoutePump::owner_epoch()`. Host Effect callbacks may use
that identity in their outbound idempotency/fencing contract.

Reading this identity is **not** a fresh lease check, and passing it
through a network request is not sufficient. The remote provider must
atomically compare the epoch against its own current owner record at
the operation's commit point and refuse old epochs; otherwise an
already-dispatched callback can still execute after a new owner
takes over.

## 4. Retention and recovery rules

- The successor checkpoint keeps **every unique RequestKey**,
  original signed release ID, canonical request frame/fingerprint,
  phase and exact committed response. `IntentLogged` is never
  auto-reexecuted. Existing Actor handles remain valid after cutover.
- A normal old-segment file is not erased or truncated. Orphaned
  unpublished candidate files must never be opened based on file
  existence alone. Deletion/retention policy remains a separate RFC.
- `ActiveSegment.min_sequence` must come from the external rollback
  authority. It initially equals the checkpoint source sequence;
  after further successful fsynced transactions, the external floor
  must advance. Merely relying on the checkpoint baseline cannot
  detect rollback of those newer committed requests.
- In the STRONG externally bound mode, `ActiveSegment.exact_head`
  is mandatory: every local fsync-backed transition calls the external
  `SegmentAuthority::publish_head` CAS before acknowledgement,
  advancing both the exact tip and rollback floor atomically.
  Managed rollover now publishes the checkpoint's exact tip (not
  `None`), so subsequent append and recovery use that witness.
  Ordinary unbound legacy inboxes do NOT gain these guarantees.
- The 64 MiB per-file bound still applies. Rollover removes obsolete
  transitions, **not** unique request history. A full-state snapshot
  that exceeds the cap fails without discarding dedup evidence.
- On Unix parent-directory fsync is part of activation preflight.
  On Windows `std::fs` does not provide equivalent guaranteed
  directory durability: `publish_rotation` must independently
  verify durable successor accessibility before acknowledging.
- The global journal mutex pauses admission/completion while
  serializing the entire retained state and fsyncing a new file.
  This is **online in service-lifecycle semantics**, not lock-free
  or a latency-bounded near-zero-pause compactor.

## 5. Source-only test matrix

- Existing `Arc<DurableInbox>` performs a committed replay, an
  `IntentLogged` reconciliation and a new append across rollover.
- Original segment is preserved; its sequence ends at the old tip.
- Successor reload through externally recorded anchor yields the
  expected persisted phases and exact reply bytes.
- Owner epoch revocation blocks prepare, mark, complete and replay.
- Ambiguous CAS/publish result poisons the writer: never keep
  writing old log after external authority may have moved.
- Managed CAS and restart select the external generation/path even
  if old files remain present.
- Async `.cer` MIR has additional typed finite match-after-await
  source tests; there is still no general post-await Actor state
  write contract or runtime validation.

**Unexecuted.** Required before production: local Rust build/test,
real external CAS/lease implementation, concurrent callback
revocation stress, process kill and power-loss fault injection,
Windows NTFS and Linux ext4/xfs acceptance, real provider idempotency
and epoch-fencing integration, maximum-size checkpoint latency
measurements, automated safe segment retention, rollback floor
publication at the required durability granularity, end-to-end
network Actor service tests, and multi-owner split-brain proof.

This document is an implementation milestone, **not a declaration
that distributed exactly-once execution or near-zero-pause hot
compaction has been solved**.


## 6. Recovery race hardening (source milestone)

`open_latest_from_authority` now double-checks the independently
selected full `ActiveSegment` record: once before filesystem open and
again **after** reading and locking the journal, before enabling the
owner fence. A same-epoch transition to a newer generation during
disk parsing is rejected rather than serving the obsolete segment.
A missing authority-selected path is NEVER created as a blank log.

Generation 1 may explicitly designate a pre-checkpoint legacy
`UCELINBX` file with all-zero `CheckpointAnchor`, provided the
**external** authority supplies its owning epoch and monotonic
rollback floor (and optionally an exact final chain head).
Only generation 1 supports this marker; generation 2+ must use an
anchored `UCELSNAP` checkpoint. This is not a general fallback
for corrupt snapshot files.

Source fixtures cover missing legacy path refusal, externally
selected legacy replay and exact head, and same-epoch generation
change during recovery. These fixtures remain unexecuted.



## Concrete external authority follow-up (source-only)

Added `crates/ucell-postgres-authority` with an independently
deployed PostgreSQL-backed `OwnerEpochAuthority + SegmentAuthority`.
See `docs/ucell-postgres-authority.md` for SQL schema, connection
security, monotonic server-time lease claims/renewals, actor-owner
row locking, exact-head CAS on EVERY fsync-backed append, generation
rotation CAS and opt-in live PostgreSQL integration fixture.

`DurableInbox::with_segment_authority` binds one EXACT generation,
path, owner and attested head. Every admission/intent/commit/replay
validates that binding. A same-Epoch old writer cannot continue after
a newer segment is published. Failure/ambiguity of head publication
poisons the writer after local fsync and BEFORE any acknowledgement.
All later recovery requires independent authority confirmation; it
never guesses a tail or silently truncates local records.

The PostgreSQL implementation also has `with_fenced_sql`: operations
run through that SAME database transaction under an owner-row lock,
with lease verification before and after the callback. This DOES NOT
fence arbitrary payments, network requests, other databases or
message queues.

All source tests remain unexecuted. Synchronous PostgreSQL
replication, externally accessible durable segment storage and real
provider-side fencing remain deployment and acceptance prerequisites.


## Single-record orphan-tail reconciliation follow-up

Source-only `DurableInbox::inspect_authoritative_tail` and
`adopt_single_tail_from_authority` now expose an explicit, externally
fenced read-only forensic classification and approval-gated CAS of ONE
complete orphan transition. No automatic replay or truncation occurs.
The `rotate_if_needed_managed` Host-polled threshold/savings guard
avoids non-beneficial compaction loops; it neither deletes segments nor
starts background automation. See `docs/durable-inbox-tail-recovery.md`.
No runtime acceptance has been performed.
