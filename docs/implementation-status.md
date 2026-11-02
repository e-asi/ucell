# ucell v2.2 implementation status — source-only development

Working branch: feature/runtime-s0 (one branch). Source has been committed without local or CI build/test validation on request. The GitHub Actions workflow is manual-only until the final gate. **Writing a crate, unit-test source or demo is not the same as passing the specification's acceptance gates.**

## Source implemented (at prototype depth)

- RT-01/02, MSG-01: typed ActorId, bounded queued mailbox, work-stealing M:N workers, fairness budget, per-Actor single-handler processing. Scheduler's ordinary synchronous handlers are still non-preemptive.
- RT-04/06, MSG-02/04: OneForOne / OneForAll / RestForOne supervisor with Permanent / Transient / Temporary policies, bounded coalesced Actor-exit monitoring, quiescent old-handler/message-drop barrier before group replacement, restart-intensity precheck and sticky failure reporting; bounded timers, correlation slots and tag-indexed receive. Event wakeup remains Host-driven (no autonomously hosted supervision process); native handlers are not preempted, detached callbacks are not fenced and comprehensive race/model checking is missing.
- RT-05, MSG-03: Actor Arena, shared immutable/owned bytes, bounded buffer reuse; not yet a full ownership checker or GC.
- SPEC-02/SPEC-03: experimental native C ABI and canonical state/schema representation (not frozen specs).
- PKG-01/02: signed deterministic ARB experimental binary profile, not the final canonical-CBOR ARB v1.
- PKG-03/LDR-01/LDR-02: content-addressed cache, versioned native DLL/SO loading, Arc CodeImage strong pins; not yet proven TOCTOU/dependency/callback-safe in untrusted deployments.
- HOT-01/HOT-02: shadow-state migrations, basic coordinator, ReleaseManager signed-native lifecycle and native migration bridge; no fleet-level transactional rollback or full lifecycle FSM.
- COMP partial: typed scalar MIR/LLVM, native synchronous Actor GuestV1 and hybrid 1–64 GuestAsyncV1 handlers with signed message directory, FRAME_ID continuation restoration, version-bound Actor mailbox state snapshots and post-await StateTicket CAS. Unified RoutedActorRef::send/send_wire/send_packet, bounded ActorRoutePump and original 128-bit request correlation now produce canonical, bounded UCELRESP response frames with public-only status codes and oversize-result fallback. In-flight duplicate IDs are rejected within the pump. Persisted request lookup now returns committed bytes without taking Actor capacity or requiring the old release to remain current; uncertain external requests stay fenced. Provider-verified reconciliation is explicit and rejects live in-flight requests. Recovery now exposes a stable per-Actor, request-ID-ordered cursor capped to 512 journal contexts per call; it is not snapshot-isolated and still scans the current journal index. NEW optional DurableWireGate and DurableActorRoutePump reuse fsync-backed DurableInbox journal (Prepared -> IntentLogged -> Committed); committed replies can replay exactly after restart, while ambiguous effects remain Uncertain and are NEVER automatically repeated. Parent exit subscriptions, original CodeImage callback pins, bounded Effect workers/timeouts and durable native instance ID reservations remain. OPEN: complete .cer post-await transactional update syntax/codegen, native transport response transmission, journal compaction, provider-level effect idempotency, cross-machine fencing, OS I/O cancellation, actual Rust/LLVM/ABI/hot-unload tests and performance acceptance. NO builds/tests/CI/benchmarks executed.
- NET Host TCP integration partial: `ucell-net::RoutedWireInbox` is a bounded, byte-budgeted Host FIFO with original-request preservation on backpressure, read-credit wakeup and shutdown sealing. `ActorWireServer::bind_routed_inbox` publishes it before listener activation. `ucell-release::DurableTcpService` composes real Mio TCP accept/read with Host-polled durable Actor execution and original-socket UCELRESP; it retains one pre-dispatch Full request in order and processes completions first. No hidden background Guest/Effect retry. `WireDecoder::feed_sized` and canonical `ucell_wire::decode` reduce repeated payload encode/hash during ingress while rejecting noncanonical frames. Source-only loopback + exact response replay fixtures added; NOT RUN. Remote auth/TLS, daemon host scheduling, OS and safety acceptance still OPEN.\n- NET durable bridge partial: New optional `ucell-release::DurableTcpBridge` owns bounded request-ID-to-reply-port correlations, accepts `RoutedWire`, sends committed/replayed canonical UCELRESP on the original Mio TCP connection, returns failed write commands with intact bytes/port and exposes explicit uncertain-effect recovery. It is Host-polled, not yet automatically bound to ActorWireServer, and lacks auth/TLS/end-to-end verification.\n- NET reply transport partial: Existing same-connection Mio WireReplyPort now admits checked canonical UCELRESP bytes (the original fsynced durable response) with Actor type/Handler/schema/request correlation, 4-byte TCP framing, bounded outbound budgets and one successful reply per cloned capability. Separate bounded incremental CanonicalReplyDecoder with fail-closed corruption handling added; legacy UCELRPLY continues. Full DurableActorRoutePump -> ActorWireServer lifecycle/connection retention and auth/TLS remain OPEN; no network tests were executed.\n- IO-02/03 partial: portable Mio TCP readiness loop, pinned OperationTable tokens, Busy completion staging and FIFO handoff, shutdown reclamation and fail-closed retention. **Windows IOCP full-duplex source:** CreateIoCompletionPort, heap-stable WSASend/WSARecv contexts, final GetQueuedCompletionStatus, per-socket send/receive ordering, CancelIoEx, typed pinned IocpEvent, shutdown drain and Actor routing. **Windows AcceptEx source:** bounded preposted listener, provider WSAIoctl lookup, SO_UPDATE_ACCEPT_CONTEXT, owned socket handoff to full-duplex IOCP, Native Callback-pinned Actor admission, failed-attach socket recovery and bounded IocpServerPump for Host accept replenishment/backpressure. **Linux native epoll TCP Host source:** epoll_create1/ctl/wait with EPOLLONESHOT, generation-safe pinned socket leases and synchronized revocation, bounded partial TCP writes plus owned cancellation, read-turn budgets, native accept4 listener with ready-queue backpressure, LinuxServerPump connecting accept/read/write, and pinned Actor message routing. No OS target builds or runtime tests; default EchoServer/Wire remains Mio. Autonomous Host scheduling, scalable queue sharding, TLS/HTTP2, full hot-unload proof, compiler-generated Actors and throughput acceptance gates remain OPEN.
- DIST-01/02 partial: bounded typed Actor wire frames, signed message catalogs and additive version adapters, local owner-epoch cache and in-process bounded request dedup. No authenticated distributed transport, consensus, membership or durable exactly-once.
- DIST-03 partial: immutable canonical snapshots; no durable atomic business transaction.
- Examples: Rust Actor counter, Rust live TCP state switch, native cdylib guest and signed ARB -> verified cache -> OS-load -> Actor migration with one live TCP connection (source only).


- JOURNAL replay hardening partial: `DurableInbox::checked_find` rejects replay inspection after append/fsync poisoning; `DurableWireGate` applies it to committed-response lookup and evidence-verified reconciliation. The legacy `find` remains for inspection only; poisoned journals require explicit repair, not an unsafe truncate. Host counters record admission, replay, uncertain, rejection, Full retry attempts and outbound queue refusals. Test fixtures are source-only, unexecuted.

- JOURNAL checkpoint source milestone: `ucell-inbox::checkpoint` now defines a deterministic, domain-separated full-state `UCELSNAP` prefix preserving all request IDs, exact signed release fingerprints, Prepared/IntentLogged/Committed phases and canonical committed reply bytes. `DurableInbox::export_checkpoint` seals + fsyncs the existing writer, exports to `create_new` destination without truncating/deleting the original, and returns an externally anchored original/checkpoint chain certificate. Default export refuses unresolved Effects; explicit operator preserving-uncertain export retains them. Reopen requires a trusted CheckpointAnchor; later appended records retain monotonic sequence and can enforce an independently advanced sequence floor or exact JournalHead. No unattended rollover or deletion; multi-node fencing/retention and real crash tests remain OPEN. Source tests not executed.\n\n- JOURNAL maintenance preflight: `MaintenanceStatus` now exposes sequence, journal bytes, estimated full-state checkpoint size, each request phase count and poisoned/sealed status without sealing or writing; size preflight is O(unique request IDs) and does NOT retire dedup IDs. No executed verification.\n\n- COMP .cer language milestone (source-only): `docs/cer-language-spec-v0.1.md` now records explicit lexer/grammar/precedence, supported scalar subset and open proposals. `ucellc-parser` supports dotted Unicode module names, literal/wildcard `match` statements and explicitly preserved Actor `@state_version`; unknown/duplicate top-level attributes fail closed. HIR diagnoses nonexhaustive/duplicate/type-mismatched patterns plus invalid Actor upgrade ranges and duplicate/zero state/handler numeric IDs. Ownership and effect analyses visit all match arms; MIR lowers exhaustive bool/i64/u64 match into typed equality/branch CFG for scalar functions and native Actor handler bodies; LLVM backend can reuse the existing typed branch and trap primitives. Source-only tests cover parser, HIR, MIR, LLVM, effects and ownership; none was executed. OPEN: value-producing match, enum/struct/ADT pattern matching, complete Result/?/async semantics, Actor call/send surface, borrow/mutability semantics, end-to-end LLVM compile and hot-upgrade verification.\n\n- JOURNAL online segmented rollover partial: `DurableInbox::rotate_online` generates a complete retained-state successor while holding the existing Arc-owned journal mutex; fsyncs before externally coordinated publication, swaps the live file/hash tip after success and never deletes original segments. `OwnerEpochAuthority/OwnerFence` optionally fail-close on lost independent Actor owner epoch for prepare, intent, commit and durable replay. `SegmentAuthority/ActiveSegment` and `rotate_online_managed/open_latest_from_authority` bind generation/path/anchor selection to an external CAS rather than filenames. Uncertain Effects retain their original phase; ambiguous external publication poisons old writer. Source tests for live Arc completion, stale leader, external CAS and reboot path added; unexecuted. OPEN: real linearizable lease/CAS provider, epoch fencing at actual external Effect commit, continuous rollback-floor/head publication, Windows directory durability, no-pause incremental compaction, segment cleanup policy, fault/soak proof. See `docs/durable-inbox-online-rotation.md`.\n- COMP Actor/async continuation hardening partial: new finite bool/i64/u64 `match` statements are detected by nested-await scanner, included in stable source plan fingerprints and lowered to verified typed asynchronous conditional actions BEFORE/AFTER await with initialized frame slots only, no borrowed Actor state or nested suspensions. Native async Actor snapshot rewriting recurses into match arms and refuses direct state mutation. Direct Rust and LLVM guests accept the typed subset; legacy embedded interpreter remains explicitly rejecting it. Source tests added, unexecuted. OPEN: post-await transactional state write syntax and StateTicket CAS code generation, reentrant policy, comprehensive compiler acceptance.\n\n- COMP Actor post-await StateTicket CAS source milestone: `ucell-schema::AsyncStatePatchPlan` defines deterministic canonical metadata and checked scalar candidate generation from original Actor ticket bytes; `ucellc-native-async::actor_post_await` extracts constrained trailing post-await field patches, leaving native LLVM Guest state read-only. `ucellc-cli` emits `actor-async-patch.bin` and `ReleaseManager::prepare` accepts `metadata/actor-async-patch.bin` ONLY from signature-verified ARB, bound to matching Actor async contract handler ID, schema and release. `AsyncCommitSession` retains original handler ID and `poll_with_patch` / `ReleaseManager::poll_actor_async_patch` use the original snapshot and mailbox CAS, never silent replay of native Effect. SOURCE-only fixtures cover signed linkage, wrong handler, overflow, stale CAS and unsupported syntax; no builds or tests run. OPEN: full signed packager integration, hybrid backend, nested/conditional state patches and runtime production acceptance.\n- JOURNAL recovery hardening partial: `open_latest_from_authority` checks directory generation/path/anchor BEFORE and AFTER disk parsing to reject same-epoch replacement races; explicit first-generation external genesis marker allows original UCELINBX recovery with monotonic floor and optional exact tip but NEVER creates a missing authority-selected file. Source fixtures added; not executed.\n\n- JOURNAL strong external head attestation milestone (SOURCE ONLY): `SegmentAuthority::publish_head` is now mandatory for strong mode. `DurableInbox::with_segment_authority` pins owner/generation/path/exact head; every operation fail-closes on same-Epoch stale generation, and every fsync-backed append conditionally advances an independent exact sequence+digest and rollback floor BEFORE reporting success. Post-fsync ambiguous remote CAS poisons the old writer and requires recovery. `rotate_online_managed` installs checkpoint exact head and new generation, so later appends can advance it. Added no-op-free real PostgreSQL adapter crate `ucell-postgres-authority`: independent schema and row-locked claim/renew/release, CAS rotation and exact-tail publication, and `with_fenced_sql` for same-database provider SQL Effects. Signed/remote provider fencing, synchronous-replica guarantees, durable HA and fault tests are NOT validated. `docs/ucell-postgres-authority.md` is the runbook, ignored live PostgreSQL test is source-only.\n\n- JOURNAL orphan-tail recovery & managed threshold policy (SOURCE ONLY): new `tail_recovery` forensic scanner verifies a fully replayable hash-chained file and classifies `Aligned`, `UnanchoredTail`, `AuthorityAhead` and `Divergent` against an independently pinned exact head. `DurableInbox::inspect_authoritative_tail` never mutates, and `adopt_single_tail_from_authority` requires explicit operator approval, exactly one complete extra transition, stable independent owner/generation, locked fsync, single external CAS and fresh authoritative reopen; no truncation or re-execution of IntentLogged Effects. Multi-record tails and forks fail closed. `rotate_if_needed_managed` provides Host-polled threshold/savings guard and no autonomous cleanup or background task. Source-only unit and ignored PostgreSQL integration test fixtures added. See `docs/durable-inbox-tail-recovery.md`; NOT compiled/tested/validated on Linux or Windows. OPEN: multi-record evidence reconciliation, real fault injection, provider-at-commit epoch safety, lease renewal supervision, bounded retention and production release gates.\n\n- JOURNAL SQL Effect idempotency partial (SOURCE ONLY): `ucell-postgres-authority/schema.sql` adds permanent unique `(ActorKey, request_id)` SQL Effect ledger. `PgAuthority::execute_once_sql` executes business SQL and original bounded response recording within the SAME PostgreSQL row-locked owner-fenced transaction; repeated request with same release/fingerprint returns identical committed bytes without invoking callback, including after higher-epoch failover. Release/fingerprint conflicts fail closed; no age-based evidence deletion. Source-only ignored PostgreSQL fixtures cover first execution, same-owner and post-failover replay and conflict. Not executed. This guarantee applies ONLY to transactional SQL on the authority database, not external providers/payment/network/other DB; real WAL/failover fault acceptance is OPEN.\n\n- JOURNAL evidence-driven multi-tail recovery (SOURCE ONLY): `TailAudit` now retains a bounded complete 2–256 transition review set including key, phase, release/fingerprint and hash tip. `DurableInbox::adopt_reviewed_tail_from_authority` validates all records and one external owner/generation/exact-prefix, requires explicit full operator review and publishes ONE atomic authority CAS without truncation, Effect reexecution or intermediate partially attested heads. `SegmentAuthority::publish_reconciled_tail` defaults to fail-closed, and `PgAuthority` implements it with a single conditional PostgreSQL UPDATE. 257+ records, conflicting heads and denied approvals reject. PostgreSQL also has `confirmed_sql_response` positive-only committed outcome evidence; missing ledger row is not proof of nonexecution. Unit/ignored PG fixtures added, UNEXECUTED.\n- COMP signed async Actor conditional/hybrid patch milestone (SOURCE ONLY): `PatchInput::SelectBool` version 2 selects prevalidated scalar constants from a final bool awaited result. Compiler extracts exhaustive bounded trailing `if bool` or `match bool {true,false}` post-await field updates only if both arms have matching fields/operators; native Guest never writes Actor state. `AsyncStatePatchDirectory` canonically encodes up to 64 sorted handler patches. Hybrid LLVM Actor generator/CLI output optional multi-handler `actor-async-patches.bin` for signed ARB. `ReleaseManager::prepare` only loads matching Ed25519-signed single or multi patch metadata bound to signed async handler IDs and schema, never both. Source tests cover positive/negative branches, IDs and cross-handler validation; unexecuted. OPEN: automatic signed ARB packaging, generic nested/complex async transactional CFG, compiler and runtime validation, crash/OS fault gates.\n\n- COMP signed Actor native ARB packager source milestone: new `crates/ucellc-packager` collects bounded known generated Actor metadata with the explicit native DLL/SO, validates canonical schema/async Handler/signed patch directory pairings, rejects symlink and dual patch formats and signs one immutable in-memory `ucell-arb::Bundle` via Ed25519 and self-verifies it. `ucellc actor-arb-sign INPUT.cer ACTOR VERSION PROFILE PROJECT_DIR NATIVE_FILE TARGET KEY_ID PRIVATE_KEY_FILE COUNTER OUTPUT.arb` (profiles sync/hybrid/async:HANDLER) regenerates expected metadata from CURRENT source and checks exact bytes against the collected bundle before signing, rejecting stale/malicious schema-compatible patch replacement. Key handling avoids in-project keys and output overwrite; Unix file permissions and parent sync checked. Source-only tamper/parity/format fixtures added, UNEXECUTED. OPEN: compiler-produced native binary provenance (actual source->binary reproducibility proof), signed manifest/catalog ABI finalization, key management Windows ACL and full Host load/cross-OS acceptance. See `docs/ucell-native-arb-packaging.md`.\n\n- JOURNAL >256 orphan-tail recovery SOURCE milestone: `tail_recovery::review_paged` authenticates the entire original file in a first pass, then streams bounded 1–256 transition review pages without publishing intermediate heads; `DurableInbox::adopt_paged_tail_from_authority` retains the same OS file lock through approval, re-verifies independent owner/generation and makes ONE externally fenced full-suffix CAS. `SegmentAuthority::publish_reconciled_long_tail` defaults fail-closed and `PgAuthority` implements a single transactional conditional UPDATE with monotonic exact head and rollback floor; 257-record/page-denial mock tests added. Foreign Actor tail and checkpoint entries are rejected during authority-selected forensics. This is 64 MiB in-memory whole-file I/O, NOT a streaming near-zero-pause recovery system; unexecuted.\n- PROVIDER SQL evidence/lease integration SOURCE milestone: new `crates/ucell-provider-sql` validates exact committed canonical UCELRESP evidence from independent `PgAuthority::confirmed_sql_response`, same original signed release and canonical WireEnvelope SHA256 fingerprint, and settles the original `DurableWireGate::reconcile_with` without redispatch. No ledger row remains uncertain. `PgAuthority::LeaseSupervisor` is Host-polled, bounded TTL/interval and permanently fenced on ambiguous renewal/epoch verification failures; `GuardedSqlActor` combines that supervisor, original IntentLogged admission, `execute_once_sql` same-DB atomic business effect/response and exact replay/reconciliation. Source/ignored PostgreSQL fixture added; no tests/CI/build or real renewer Host scheduler integration run. External payments/queues/different DB need independent epoch-at-commit proof. See `docs/ucell-provider-sql-reconciliation.md`.\n\n- HOST shared Actor-lease scheduler SOURCE milestone: `ucell-postgres-authority::SharedLeaseScheduler` implements bounded round-robin Host polling with unique ActorKey registration, strict same-Arc authority identity, terminal retirement and no per-Actor thread. Blocking database calls occur outside registry mutex; any failed/ambiguous renewal fences the original `Arc<LeaseSupervisor>` permanently. `GuardedSqlActor::new_registered` shares this SAME lease object and rejects cross-authority or duplicate/capacity registration; post-SQL checks fail closed on midflight retirement. New `FencedDurableTcpHost` binds an existing durable Actor TCP service to the exact registered owner/generation and verifies it before every bounded Host admission turn, shutting down new network intake on loss (not retroactively cancelling external Effects). Lease TTL requires >=3s and <=60s; interval >=100ms and <=TTL/3. Source mock and ignored PG tests added, UNEXECUTED. The Host must still drive the shared scheduler and guarantee external provider epoch-at-commit. `docs/ucell-provider-sql-reconciliation.md` updated.\n- COMP Actor conditional patch SOURCE extension: `.cer` bool if/match after await now pairs unique scalar state writes by stable field ID independent of arm statement order, rejects mismatched/duplicate fields/operators and canonicalizes patches in sorted ID order while preserving the original immutable StateTicket CAS. New native-LLVM source test covers reordering of multiple fields and distinct true/false candidate results. No compilation, test or release acceptance executed.\n\n- HOST independent lease control plane SOURCE milestone: added one per-Host `LeaseControlPlane` worker with bounded/coalesced commands and bounded nonblocking reports; foreground `FencedDurableTcpHost::poll_controlled` validates exact registered lease and conservative `Instant` local deadline WITHOUT synchronous PostgreSQL lease SELECT. `LeaseSupervisor::new` now must renew first; each renewal's safe deadline starts before the DB call and subtracts a heartbeat safety interval; verification never extends it. Missed deadline, worker exit, ownership retire or failed renewal irreversibly fences Actor intake. `SharedLeaseScheduler` stores in-flight ORIGINAL OwnerEpoch to prevent retired epoch completions from disrupting newly registered owner; registration rejects expired leases. Dedicated worker shutdown seals all handles without blocking on wedged DB, requiring finite PG I/O timeouts. NOTE: DurableTcpService fsync/head CAS and SQL Effects remain SYNC; this is not yet an end-to-end nonblocking Host. Source tests written, NOT compiled/executed.\n- COMP .cer async state safety SOURCE milestone: native LLVM snapshot lvalue rewriting now rejects parenthesized `(state.field) += value` as well as direct state assignments, preventing silent mutation of a discarded local snapshot instead of signed Host StateTicket CAS. Negative regression source fixture added, unexecuted.\n\n## Required before claiming a language/runtime release

### Gate S0
- Compile native V1 and V2 on Linux and Windows and run the native-hot-upgrade demo.
- Verify no old code is unloaded while any handler, continuation, callbacks or drop glue remain.
- Audit C ABI buffers/panics and image loader dependencies/TOCTOU.
- Work-stealing fairness, deadlocks, lost wakeups, shutdown and high-volume soak.

### Gate G0-G2
- RFC-0001, RFC-0002 continuation/effect/ownership and memory lifecycle semantics, true compiler-to-Actor lowering, semantic type checking and comprehensive golden tests.
- Durable capacity/overload policies, Timer and RPC cancellation race models, one-for-all/rest supervision.

### Gate G3-G6
- Windows IOCP Overlapped completion + Linux epoll token implementation with cancellation proof.
- Fully interoperable canonical CBOR ARB v1, pinned production trust store and revocation.
- Verified multi-version migration and rollback policies, inter-version wire adapters, epoch-based old code reclaim without UAF.

### Gate G7+ and production
- Persisted Actor recovery and replay / idempotency contracts; cluster routing and owner fencing with actual consensus or storage enforcement.
- Full language front end (generics, match, borrow/move/effect analysis, async MIR, native LLVM objects), stdlib, LSP and source diagnostics.
- HTTP/WS/TLS integration, observability, benchmarks, fuzzing, OS sanitizers and reproducible release gates.

Not run: cargo fmt, cargo check, cargo clippy, unit/integration tests, benchmarks or manual native smoke. Do not merge the draft PR to main until full verification.


## Optional native async ABI and scheduler bridge

Source modules ucell-async-host, ucell-native-async, ucellc-native-async
implement the first native GuestAsyncV1 extension and Actor scheduling
bridge for nonblocking resumes. The byte-frame plan is canonical and
pointer-free; old CodeImage lifetime is classified and protected through
the final continuation/IO/timer event. A restricted .cer async fn/handler
can now generate a Rust cdylib that embeds a checked continuation plan,
but DOES NOT compile async flow into direct LLVM native code. This
implementation has not been compiled/tested and is not production-ready.


## Typed native async and durable inbox checkpoint

ucellc-async-mir now defines a restricted typed intermediate form with
definite-initialization checks and resume transition validation. The
ucellc-native-async direct backend emits compiled Rust match(state)
branches and owned canonical frame serialization; no original parser or
interpreter is linked into a directly generated guest. Direct LLVM async
Guest ABI lowering remains incomplete.

ucell-inbox is a conservative append+fsync local journal and the async
Host now supports durable waiting-frame/intent/response checkpoints.
ReleaseManager may start new work only against the active signed release;
it can reattach committed/pending work against an old retained image,
replaying already committed replies but never blindly reissuing uncertain
effects. This is NOT a distributed exactly-once protocol.

Early scalar MIR/LLVM now also supports typed u64 checked arithmetic and
unsigned ordering. No compiled/tested evidence is available yet.


## Latest source implementation notes

The LLVM async core + Rust GuestAsyncV1 shim generator exists, but is
not compiled or verified. Both direct native scalar backends use a stable
typed-MIR plan fingerprint. Durable Inbox holds an OS exclusive journal
lock and supports external antirollback sequence floors; it is not
distributed exactly-once. TCP Mio adds Waker shutdown; ownership analysis
rejects temporary borrows and Actor state as awaited arguments.

All production gates remain unverified until final source development
and explicit final build/test/hardening phase.


## Latest source-only Actor async reliability work

Bounded-effect worker pool ucell-effects-executor is wired into the
async Host and signed ReleaseManager. Each background job independently
retains the original native CodeImage through callback execution and
drop glue, so cancelling the source Actor does not prematurely unload
the old code version. Typed async MIR now performs complete structural,
expression type and definite-initialization verification before emitting
machine code. Actor StateTickets with release/schema/revision fences
support mailbox-serialized CAS commits and nonblocking receipts, safely
rejecting stale async results after hot migration.

A Cargo-target-aware clang object/link generator and the
async-ticket-demo scenario are added. Everything remains SOURCE-ONLY
and unverified by compilation or runtime tests per current user policy.


## Current source-only I/O and frame identity checkpoint

The new shared multi-socket Mio writer, NativeIo/Callback pinned
completions, nonblocking Actor mailbox notifications and RAII buffer
leases are committed. The source PlanMachine has a canonical tagged
fingerprint separate from the typed Rust/LLVM native MIR profile.
Timer callback destructor lock ordering and LLVM Guest output publication
are hardened, and durable native Guest effects can be offloaded.

Source changes are uncompiled and untested. Real IOCP completion, full
Actor network accept/read transport, distributed persistence, security
and benchmark gates remain outstanding.


## Network Accept/Read and versioned Actor ingress source milestone

The current feature/runtime-s0 branch has new Mio listener/read side
plus an earlier multi-socket write reactor. Incoming bytes are bounded,
Actor-delivered and decoded incrementally into authenticated-SCHEMA
but NOT cryptographically-authenticated ucell-wire envelopes.
WireIngress supports downstream mailbox backpressure and explicit read
credits, and can route directly into VersionedActorRef with in-turn
schema adaptation. Rejected original messages and deferred socket
close commands are retained for later bounded retry.

These code paths have been committed without intermediate compile/test
per user request. They do not establish IOCP/TLS production readiness,
replay-safe distributed delivery or performance figures.


## Latest source-only network development milestone

The Actor Wire TCP transport now includes gated listener startup,
one dedicated bounded retry worker per whole service, exact queued
message byte budgets, global incomplete frame memory accounting,
loopback-only plaintext policy and operator metrics. Read/write Mio
workers seal command admission before shutdown cleanup.

All changes are uncompiled and untested by current user request.
Production TLS, IOCP, distributed ownership, language completeness,
native ABI testing and benchmark gates remain open.


## Current source-only security/correctness checkpoint

Added absolute first-frame/partial-frame timeouts to the one shared
WireRetryDriver, bounded Accept batches, per-IP active connection
quotas and acknowledged two-phase Mio listener activation. Server
shutdown closes its internal read Actor, joins the workers and frees
all local Wire ingress buffers.

ucell-runtime gained explicit ActorRef close with native-safe lock-free
message destruction and checked non-reusable ActorId allocation.
The LLVM async Guest frame identity now includes typed MIR fingerprint,
Actor type, schema version and function identity. C ABI publication
checks output region aliasing before copying bytes.

All code committed to feature/runtime-s0, not compiled/tested.
Production IOCP, TLS identity, distributed durability and complete
compiler/ownership/upgrade acceptance remain future work.


## Current checkpoint: same-socket request/reply integration

The Host networking path now accepts TCP, decodes canonical versioned
Actor requests, forwards RoutedWire plus a safe reply capability into
bounded Actor mailboxes, and writes UCELRPLY response frames back on
the same nonblocking Mio connection. Caller-side WireCallBook checks
request correlation, Actor type, version and timeout. Memory capacity,
send completion and socket failure are reported explicitly.

All code is committed as uncompiled/unexecuted source. Real Windows
IOCP, TLS, distributed fencing and recovery/benchmark gates remain
open.


## Latest source-only milestone: complete outbound RPC client and versioned reply

Added one-worker Mio outbound WireClient, unified bounded call/notify
admission, canonical reply decoder, strict correlation, deadlines,
finite write quotas and cleanup on shutdown. Extended full-duplex
server with per-socket budgets, FIN reply-drain grace and per-turn
submission fairness. VersionedActorRef now has a callback delivery
channel for nonblocking Wire RPC results after state migration lock
release. All corresponding code and tests are SOURCE ONLY; no build
or runtime testing yet. IOCP/TLS/distributed/ABI/QPS gates remain open.


## Latest source-only RPC correctness milestone

Replaced predictable per-client request ID collisions with OS-random
nonzero session namespaces and a checked monotonic sequence, retaining
per-Actor replay isolation across independently connected clients.
Added local best-effort cancellation which drops only untouched wire
frames, preserving already-partially transmitted frames. Fixed stale
ReadError exhaustive matches and the client/server Mio poll starvation
bug under sustained virtual work. Added cross-client and 300-message
pipeline regression sources. No tests/compilation run, all production
gates remain open.
