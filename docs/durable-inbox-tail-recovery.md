# Durable inbox orphan-tail audit and controlled recovery

**Status:** source-only prototype, not compiled or tested. This is
NOT an automatic crash repair mechanism. Target branch:
`feature/runtime-s0`.

## The uncertain fsync-to-CAS interval

A strongly bound `DurableInbox` uses two durability barriers:

1. Append and `sync_all` the canonical hash-chained local record.
2. Publish the new exact `(sequence,digest)` and independent rollback
   floor through `SegmentAuthority::publish_head`, guarded by the
   owner's lease/epoch, active generation and previous exact head.

The Host receives success **only** after step 2 succeeds. If the
client loses the PostgreSQL response to step 2, the local segment
may be one record ahead of the authority. The original writer poisons
itself, does not acknowledge the operation, and stops accepting or
replaying work.

Never 'fix' this by automatically truncating the file, ignoring a
higher sequence, advancing the authority to an arbitrary local tip,
or re-running an `IntentLogged` Effect. An external Effect may have
happened before a committed response was logged.

## Read-only forensics

```rust
use ucell_inbox::{DurableInbox,TailStatus};

let audit=DurableInbox::inspect_authoritative_tail(
    owner, authority.as_ref()
)?;
match audit.status {
    TailStatus::Aligned => { /* exact independent head matches */ }
    TailStatus::UnanchoredTail => {
        // A valid local prefix matches the authority, but local
        // records after that point have NOT been attested.
        // audit.examples gives at most 64 original record IDs/phases.
        // audit.unanchored_records gives the exact total count.
    }
    TailStatus::AuthorityAhead => {
        // Missing local records / rollback: DO NOT activate this file.
    }
    TailStatus::Divergent => {
        // Hash substitution/fork at the authority's sequence.
        // DO NOT adopt local records.
    }
}
```

The forensic reader locks the existing authority-selected segment
without creating missing files. It first validates all existing
checkpoint/append records and their phases, re-reads the complete
file while the OS lock is held, verifies each tail digest and sequence,
and compares the hash at the independently attested exact sequence.
It rechecks the external owner and entire ActiveSegment after
reading. It never exposes a writer or modifies the authority.

`Aligned` means an exact head match, not necessarily that the
provider's external Effect already succeeded: `IntentLogged` is
still unresolved.

## Optional operator-approved single-record adoption

Only one complete, valid appended record is eligible for the
current provisional API. Any mismatch, missing anchor, invalid
checksum, altered generation, additional records, or nonexistent
external owner is a hard rejection.

```rust
let recovered = DurableInbox::adopt_single_tail_from_authority(
    owner,
    authority.clone(),
    |audit| {
        // Real operators must review request identity, phase, effect
        // outcome evidence and operational change/incident context.
        // Returning Ok is explicit approval, not proof that an
        // external Effect did/did not occur.
        assert_eq!(audit.unanchored_records, 1);
        Ok(())
    },
)?;
```

The reader keeps the original exclusive file lock from inspection
through `sync_all`, independent authority revalidation and the
single-step CAS from the trusted external exact head to the verified
orphan's exact head. No additional ordinary journal append is
performed during adoption. It then discards the read-only instance
and opens a fresh fully fenced writer using the new authoritative
head. A crash between CAS and reopening is recoverable by ordinary
exact-head startup.

The operation may encounter another ambiguous CAS result. In that
case it does **not** guess success; inspect and reconcile again under
an authorized owner epoch. Never ignore the original response error.

Preserved phase semantics:

| Original tail phase | After explicit adoption |
|---|---|
| `Prepared` | Prepared; no native Effect execution implied |
| `IntentLogged` | Uncertain; requires provider evidence, never auto-reexecute |
| `Committed` | Committed original response bytes, never recalculate them |

### Explicitly reviewed atomic batch adoption (2–256 records)

The follow-up API `adopt_reviewed_tail_from_authority` supports a
bounded **complete suffix of 2–256 records**, but only with an
explicit operator callback reviewing **every** transition. The
forensic report provides each record's ordered sequence number,
stable Actor+request key, phase, release ID, original request
fingerprint, and exact original chain digest. It deliberately never
exposes the raw request/response payload in its bounded audit.

A suffix with more than 256 records is *not* partially accepted,
even if the first 256 look valid. A missing response from review,
any unsafe/different generation, a hash divergence, authority-ahead
state, or unsupported provider CAS leaves the authority unchanged.
The original file's exclusive OS lock is retained through the
review, source fsync, independent owner+generation recheck and one
external SQL CAS. This is **one all-or-nothing authority jump** from
the original exact head to the complete inspected local head; it
never publishes intermediate tail heads.

`SegmentAuthority::publish_reconciled_tail` fails closed by default
for providers that do not implement this operation.
`PgAuthority` implements a conditional UPDATE of the exact final
sequence, hash tip and rollback floor in the same PostgreSQL row,
bounded by the declared record count (2–256). On an ambiguous DB
result, no active writer is returned: the recovery operator must
inspect authority state again. An adoption changes journal trust
state only; it **never runs any previous Effect**, and
`IntentLogged` remains Uncertain.

The existing `adopt_single_tail_from_authority` is retained for
one-record cases, using the normal single-step head CAS.
A local suffix with more than 256 transitions, an authority-ahead
head, or a divergent hash chain still requires separate incident
investigation and recovery design. Forensic logs must not expose
sensitive request frames or response payloads to broad telemetry.

### Complete paged review for long orphan suffixes (>256 records)

A new source-only API, `DurableInbox::adopt_paged_tail_from_authority`,
permits **257 or more** valid orphan transitions to be reviewed
through bounded batches without publishing any partial heads:

```rust
let recovered = DurableInbox::adopt_paged_tail_from_authority(
    owner, authority.clone(), 64,
    |audit, page| {
        // Page contains at most 64 records and includes exact sequence,
        // stable Actor/request ID, phase, release, fingerprint, and digest.
        // REVIEW ALL records and check provider-side Effect evidence.
        // Never interpret IntentLogged as proof of completion.
        review_every_transition(audit, page)
    },
)?;
```

The scanner performs a complete first pass, verifying the checkpoint
anchor, every hash-chained record, the exact independently attested
prefix and the correct Actor identity. Only then are operator callbacks
invoked in a second pass, with original ordering and a bounded batch
of 1–256 entries. If ANY page is rejected, no external CAS is made.

After every page is reviewed, the Host rechecks the independent
owner epoch and active generation, then invokes exactly ONE
`SegmentAuthority::publish_reconciled_long_tail` CAS from the
original exact head to the entire verified local head. PostgreSQL
implements that method as a single conditional UPDATE guarded by
the owner token, current generation, old digest and server-clock
lease; the rollback floor advances atomically. Other backends reject
it unless explicitly implemented.

The original OS file lock stays held throughout both passes,
approval, fsync and CAS. No intermediate records are acknowledged,
no logs are truncated and no Effects are replayed. If the owner lease
expires during human review or the CAS outcome is ambiguous, the
method returns an error rather than a reusable writer.

**Remaining limitation:** the review callback is invoked under the
journal lock; it must not call back into this DurableInbox or start
irreversible external Effects. A Host lease renewer must continue
maintaining the owner epoch while the audit is in progress, and
the operator must still be prepared to restart review after faults.
The scanner holds up to 64 MiB of source bytes in memory and is
NOT a streaming I/O implementation despite bounded record pages.
Only one original file is addressed; this does not establish
multi-segment historical garbage collection or proof that a
provider-side Effect ran successfully.

## Host-triggered managed rotation

`DurableInbox::rotate_if_needed_managed(threshold,
successor_path,&authority)` is a **one-shot Host poll**. It does
not create a worker, timer, storage cleanup loop or background task.

It refuses invalid thresholds and requires an attached owner +
active SegmentAuthority. Below threshold it returns
`RotationDecision::BelowThreshold`. Above threshold, it estimates
a full retained-state checkpoint; if savings are less than 4096
bytes it returns `RotationDecision::NoSpaceBenefit`, avoiding an
unbounded sequence of almost-identical files. Otherwise it
uses the existing managed generation CAS/anchor publication path
and returns `RotationDecision::Rotated(metadata)`.

The Host chooses a new, absolute, private destination path. The
successor is opened using create_new semantics. Never infer a
destination from an untrusted network request. Existing logs
are never deleted, and the full dedup/uncertain/committed history is
retained. If the full state grows to the 64 MiB file cap, rotation
cannot magically reduce it: a separate retention policy with
independent proof and request expiration protocol is required.

## Still required for a production release

- Real Rust compilation and test runs, disabled until the user's
  source-first implementation pass finishes.
- Fault injection for PostgreSQL ambiguous commit responses,
  OS kill/power loss between every barrier, Windows/Linux fsync
  and directory entry durability, and concurrent lease failover.
- Strong cross-node file sharing/replication and independently
  durable PostgreSQL WAL/failover.
- Authentic external provider idempotency/epoch-at-commit checks,
  durable evidence for reconciliation of `IntentLogged` Effects.
- Prove that real Hosts keep request/reply admission blocked during
  unresolved audit states, and cannot re-execute an uncertain Effect.
- Bound tail inspection I/O and operator approval latency under
  high concurrent load, as well as limits for retained unique keys.
- The 2–256-record reviewed CAS is an operator-led bounded extension;
  longer tails need a separate multi-stage evidence/recovery design,
  not blind chunking or unconditional replay.

References: `docs/durable-inbox-online-rotation.md` and
`docs/ucell-postgres-authority.md`.
