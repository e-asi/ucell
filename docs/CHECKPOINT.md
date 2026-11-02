# ucell development checkpoint

## Single development branch and verification policy

- Plan: ucell_新编程语言_技术设计与开发计划书_v2.2.md (authoritative).
- Only development branch: feature/runtime-s0; target main unchanged.
- Draft PR: https://github.com/e-asi/ucell/pull/1
- No intermediate test/compilation per user request. GitHub Actions workflow is manual-only.
- Source changes have NOT been compiled, tested, fuzzed, profiled or audited for production safety.
- Open task statuses below are distinct from acceptance gates; existence of a source module is not proof it meets its full RFC.

## Implemented source modules (early depth)

Actor/runtime: ucell-runtime, ucell-scheduler, ucell-supervisor, ucell-rpc,
ucell-mailbox, ucell-timer, ucell-memory, ucell-table,
ucell-coro, ucell-app, ucell-code-lifetime.

Packaging/upgrades: ucell-schema, ucell-abi, ucell-arb, ucell-cache,
ucell-loader, ucell-native-adapter, ucell-upgrade, ucell-release.

Compiler/tooling: ucellc-lexer, ucellc-parser, ucellc-hir, ucellc-effects,
ucellc-ownership, ucellc-mir, ucellc-llvm, ucellc-cli, ucell-cli.

Network/IO/storage: ucell-io, ucell-net, ucell-protocol,
ucell-distributed, ucell-store.

Examples: actor-counter (Rust), hello.cer (scalar), hot-upgrade-player.cer
(syntax only), hot-upgrade-game (Rust-only), native-guest (V1/V2 .dll/.so),
native-hot-upgrade (signed ARB-to-native live Actor migration with TCP).

## Incomplete P0 work

1. .cer Actor handler + async continuation lowering and sound ownership
   analysis: only scalar LLVM IR, early MIR, conservative static checks now.
2. The final canonical CBOR ARB v1 binary layout, signature golden vectors,
   persistent trust / revocation and protected native dependency closure.
3. CodeImage guard coverage for native callbacks, timer closures, FFI resource
   destructors and suspended continuations; no-UAF proof and old version leak report.
4. Windows IOCP and Linux epoll actual submit/cancel/complete plumbing.
   Current ucell-io is the operation state machine only.
5. Real mixed-version message schema adapters, cluster directory consensus
   and storage-level owner_epoch fencing, durable transaction and replay.
6. Full supervisor semantics, selective receive reference equivalence, robust
   work-stealing fairness, full HTTP/WS/TLS, memory budget and runtime metrics.
7. Incremental compiler, generics, complete AST/HIR/MIR/LLVM pipeline, LSP,
   stdlib, package manager and robust native debugging.
8. Source code has never run at this checkpoint, hence no quality or performance
   claims can be made.

## Continue on the SAME branch, without requesting intermediate confirmations

A. Finish CodeImage/continuation/callback/destructor pin tracking and lifecycle.
B. Freeze ABI and create genuine .cer Actor->MIR->native guest codegen with
   typed state and wire schema; reject unsupported syntax safely.
C. Finish ownership/effect/generics and control flow native codegen.
D. Finalize ARB canonical CBOR format and cross-version adapters.
E. Native cache hardening and IOCP/epoll backends with cancellation protocol.
F. Supervision, RPC, storage and cluster routing with correct fault semantics.
G. Toolchain CLI, monitoring, LSP, benchmarks, fuzz harness.
H. ONLY AT FINAL GATE: fmt, clippy, cargo build/test, Linux+Windows native
   upgrade torture and network soak, fuzz, sanitizers, performance regressions.
   Resolve failures before marking done or merging to main.

Never claim the complete language or the S0 acceptance gate is achieved until
the integrated tests have actually succeeded.

## October 29 extended implementation checkpoint (source-only, not verified)

New core compiler/upgrade modules and integration:
- ucellc-actor: restricted .cer Actor -> Rust guest cdylib source/backend,
  canonical initial-state.bin, stable Actor type ID, explicit state/handler IDs.
- CLI: actor-generate, actor-build, actor-check-upgrade.
- ucellc-compat: conservative additive schema and message signature compare.
- ucell-lifecycle: classified CodeImage residency pins for guest callbacks,
  continuation frames, destructors, timers and OS operation completions.
- ReleaseManager integrates native pin registration, retention reports and
  guarded retirement, and verifies native state type ID AND version.
- ucell-counter: append-only release floor journal synced before activation,
  with corruption detection but NOT adversarial filesystem rollback resistance.
- examples/cer-player/v1.cer, v2.cer: compiled source Actor V1/V2 examples,
  plus cer-native-upgrade host driver and Linux/Windows scripts.

The user has explicitly requested no intermediate cargo compilation or
test execution. Code remains source-only, unverified and NOT safe for production.

Critical remaining semantic and safety blockers:
1. Complete direct LLVM Actor codegen, stackless async frame lowering, sound
   ownership/borrow/effect rules, generics, patterns and full language stdlib.
2. Fix all compile errors and runtime test failures only at the final gate.
3. Frozen ARB canonical-CBOR format, versioned message adapters, production
   signing trust store and revocation, protected dependency-closure loader.
4. Automated CodeImage guard registration for every native work item,
   complete multi-version rollback and no-UAF proof under concurrent upgrades.
5. Actual Windows IOCP / Linux epoll cancellation and completion safety,
   TLS/HTTP2/WS integration, network throughput and memory efficiency.
6. Durable Actor transaction/replay, consensus-backed cluster routing,
   supervision tree semantics, observability and formal acceptance gates.

Continue on feature/runtime-s0. Never create per-feature branches; leave PR #1
Draft until final user-authorized verification and release readiness.

## Next source-only checkpoint: versioned messages + async VM

Committed and implemented at prototype depth:
1. Replaced the scalar LLVM loop budget comment with actual bounded
   checked decrement/llvm.trap on exhausted loop iterations. This is
   NOT a preemptive scheduler yield.
2. Added ucell-wire canonical message frame (type_id, handler ID, version,
   request ID, payload + integrity digest) and signed deterministic message
   catalogs. SHA256 is NOT network authentication.
3. Implemented cross-version catalog compatibility for published handler
   ID/name, return kind, argument field IDs/types and typed defaults.
4. The .cer Actor generator now emits message-catalog.bin for native guests.
5. ReleaseManager reads catalogs ONLY from verified signed ARB contents,
   rejects malformed/incompatible schemas before native loading and
   atomically publishes version adapters for existing Actor mailboxes.
6. ucell-app applies wire adaptation at the locked execution boundary,
   preventing upgrade races between send-time and handler-time versions.
7. Added bounded per-Actor request-id response deduplication with conflict
   detection and large-reply tombstones. In-memory window only; no durable
   exactly-once or security/replay-authentication guarantee.
8. Added canonical materialized defaults across Actor creation, dispatch
   and migration; forward-only automatic additive state conversions.
9. Improved typed u64 arithmetic with checked native operations and
   explicit nonnegative literal coercions.
10. Introduced ucellc-continuation resume-state/owned-frame IR for
    restricted top-level async awaits; added ucell-async-vm source-level
    nonblocking Frame executor with outbox/reply correlation and budget
    polling, plus async-frame-demo preserving CodeImage pin across V1->V2.

Core uncompleted items remain:
- Actual native .cer async codegen and the scheduler-to-GuestV1 continuation
  ABI, state-lock release/reacquire and native drop glue coverage.
- Sound ownership and borrowing, generics, comprehensive type/effect checks
  and complete compiler pipeline beyond the restricted scalar subset.
- Production ARB canonical CBOR standard, signature/payload golden vectors,
  revocation and signer trust policy, native DLL/SO dependency closure.
- Real Windows IOCP/Unix epoll cancellation and completion, HTTP2/TLS/WS
  integration and mature backpressure/memory/runtime scheduling.
- Durable idempotency inbox, Actor restart/snapshot replay and distributed
  ownership/consensus protocol.
- Complete formal S0/G0-G8 gates; Linux/Windows cargo build, clippy, fmt,
  unit/integration, sanitizers/fuzz/soak and benchmarks intentionally deferred.

The single development branch is feature/runtime-s0; main remains unchanged,
PR #1 remains Draft. Source is NOT compiled/tested during these commits.


## Native async ABI / compiler backend milestone (source-only)

This checkpoint follows the earlier source-level continuation work and
includes new concrete implementation modules:

1. ucell-async-host:
   - Turns each in-flight continuation into an Actor with bounded mailbox,
     serialized Begin / Continue / Reply / Timeout / Cancel events.
   - Uses the existing M:N Runtime scheduler and per-turn budget instead of
     blocking workers at an await.
   - Supports BOTH source-level PlanMachine and native NativeMachine,
     with one-shot external completion and correlation-checked replies.
   - Classifies native code pins and releases them after frame cleanup.

2. ucell-io / ucell-timer / ucell-lifecycle:
   - OS operation pin attached to the generation-tagged buffer token; cancel
     does not release native code until its final completion.
   - TimerService can schedule pinned callbacks and deliver shared
     request timeout events without creating a thread per await.
   - Enforces RetainReason::NativeIo / Timer / Continuation at API boundaries,
     with callback capture destructors preceding pinned library unload.

3. ucell-abi / ucell-loader / ucell-native-async:
   - Optional independent GuestAsyncV1 native ABI extension:
     ucell_guest_async_v1, leaving synchronous GuestV1 unchanged.
   - Serialized pointer-free native frames, typed outcomes, bounds checks,
     effect descriptions and a protected CodeImage guard.
   - Validates schema version/type identity and pure retry-after-buffer-growth
     semantics; no native callback is allowed to keep Host pointers.

4. ucell-async-vm:
   - Canonical frame snapshot/restore with explicit instance ID, program
     counter, statement offset, local scalar slots and pending request ID.
   - Restore validates declared slot types, scope, bounds and correlation.
   - Typed u64 literal coercions now align with synchronous Actor semantics.

5. ucellc-native-async / ucellc-cli:
   - New async-generate / async-build commands producing a Rust native cdylib
     with the optional C ABI exported from a checked .cer async fn/handler.
   - This is a RESTRICTED AOT-packaged interpreter backend; it is not yet
     the final direct LLVM native async state machine.
   - Generated Rust source builds a compiled-plan OnceLock, reconstructs
     only canonical owned frames and lets Host dispatch effects.
   - New examples/continuations/native-source.cer and Linux/Windows
     cer-generated-async scripts define the final-gate demo.

6. ReleaseManager:
   - spawn_interpreted_async and spawn_native_async start ONLY on the active
     signed release; in-flight frames remain pinned to their originating
     library even when the default release changes.
   - The source-level signed native Guest example and generator-produced
     Guest example both exercise the intended two-await path.

7. Fixed release counter replay to seek BOF before reading the persistent
   journal. This avoids assuming append mode starts reads at the beginning.

Current branch: feature/runtime-s0. Latest functional commit before this
checkpoint is f1e511eebd1620e12657300c6ebaa243474d287d.
S0 and ALL production gates remain UNVERIFIED. Cargo compilation, fmt,
clippy, tests, fuzz, sanitizer runs, Windows/Linux native end-to-end runs,
network benchmarks and real concurrency stress tests have NOT been executed
per the explicit source-first workflow.

## Immediate next P0 implementation sequence

1. Replace the AOT-packaged continuation interpreter with direct typed
   MIR/LLVM state-machine generation, including native scheduling safepoints.
2. Bind asynchronous Actor state transactions to the same migration lock
   while forbidding references to mutable state across await.
3. Finish sound borrow/region ownership and pinned native resource/drop glue
   verification, plus reliable error diagnostics from compiler passes.
4. Freeze official canonical-CBOR ARB v1, signer revocation and independent
   antirollback persistence. Harden Windows DLL closure and Linux loading.
5. Implement actual IOCP/epoll completion registration, cancellation and
   socket close under a real OS poller with protected buffers/CodeImages.
6. Implement durable Actor replay/inbox and multi-node consensus/fencing.
7. Only at final verification gate: compile, fix all errors, run all
   conformance, upgrade, fuzz, sanitizer, soak and performance checks.

## C/C++ Guest ABI interop source checkpoint

- Added include/ucell_guest_abi.h matching the provisional Rust
  synchronous GuestV1 and optional GuestAsyncV1 ABI tables.
- Includes fixed-width structs, request/step status tags, exported symbols,
  C/C++ linkage, size/offset assertions for 64-bit targets.
- Resolved C namespace collision by naming typedefs ucell_guest_v1_table
  and ucell_guest_async_v1_table separately from exported function names.
- This header has NOT been compiled on MSVC/Clang/GCC yet; ABI layout and
  safety conformance gates remain open.
- Last source commit before this checkpoint: 16437e9a4277418f144803b4fda8d2ae787ba6e4.


## Development checkpoint: typed async MIR, direct native scalar state machine,
## durable Actor request inbox and restart-safe resumed frames

Source-only implementation added in this cycle:

1. Async event lifecycle correctness:
   - Frame tracks whether Start has already run. Start cannot replay after
     Yield or after restored suspension; an initial Continue is rejected.
   - PlanMachine preserves the pending request correlation on a mismatched
     reply and validates timeout IDs.
   - Frame::from_waiting/from_yielded create resumed frames with the correct
     scheduler state, rather than treating them as new invocations.
   - Source and native frames carry provisional exact compiler-plan hashes.
     These are NOT stable, interoperable authentication signatures.

2. New ucellc-async-mir:
   - Explicit typed slots, checked expressions, statements and await edges;
     definite local initialization and stage-by-stage resume bindings.
   - ucellc emit-async-mir exposes the plan. Original async Rust interpreter
     backend checks the MIR before native guest generation.
   - ucellc-native-async direct.rs emits a real statically compiled Rust
     match(state) GuestAsyncV1 without embedding the .cer source/AST
     parser/interpreter. Commands async-direct-generate/build.
   - Dedicated Linux/Windows source-only signed native DLL/SO scenarios:
     scripts/cer-direct-async-{linux.sh,windows.ps1}.
   - This is native Rust state-machine codegen, NOT final direct LLVM async.

3. New ucell-inbox append-only per-Actor journal:
   - Stable persistent Actor durable_id:u128 and incarnation:u64, never
     the reused process-local ActorId slot.
   - Canonical saved waiting frames, signed release IDs, per-request digests.
   - Prepared / IntentLogged / Committed transitions with append+fsync
     before publication. IntentLogged is explicitly Uncertain on crash.
   - Duplicate committed requests return their saved results. No unsafe
     auto-repeat of an external effect after a crash.
   - 1 MiB payload cap and 64 MiB log cap; hash-chained corruption checks.
     Entire-prefix/suffix rollback, multi-process locking, directory fsync
     and adversarial file replacement are NOT yet solved.

4. Durable effect barrier across the actual Actor scheduler:
   - Continuation::checkpoint and Frame::checkpoint_waiting return
     canonical owned bytes only after Step::Waiting commits.
   - ucell-async-host spawn_durable_pinned/spawn_durable_native_pinned
     first persist waiting-frame + dispatch-intent, THEN invoke effect.
   - Reply is persisted BEFORE Guest state-machine resumption.
   - spawn_durable_restored_pinned and native counterpart restore the
     ORIGINAL pinned signed CodeImage, validate release + exact frame and
     replay committed replies without re-submitting external I/O.
   - Uncertain effects require external idempotency or reconciliation.
   - ReleaseManager has active-only durable spawn and retained-old-release
     durable resume APIs for source and native guests.

5. Scalar compiler fixes:
   - Early MIR and textual LLVM support typed checked u64 literals,
     variables, arithmetic, unsigned comparisons and unsigned division.
   - Signed i64 logic keeps signed arithmetic and comparisons; no silent
     reinterpretation of signed expressions.
   - Existing basic scalar function call signatures remain incomplete;
     full cross-function typed ABI and interprocedural effects pending.

6. Important acceptance status:
   - ALL code is still source-only. No cargo build, fmt, clippy, unit tests,
     Windows/Linux native demo, sanitizers, fuzzers or performance benchmarks
     were executed in this phase at the user's explicit request.
   - This is not a complete language or production-ready hot update/runtime.
   - CI workflow remains manual-only; PR #1 remains Draft, main untouched.

Next engineering implementation sequence:
A. Direct LLVM state-machine ABI lowering from typed async MIR, all
   ownership/region/borrow checks and precise native drop glue.
B. Stable, cross-compiler frame fingerprints, schema migration and
   message/catalog compatibility for suspended calls across deployments.
C. Real Windows IOCP and Linux epoll operations with completion/cancel
   fencing, TLS/HTTP/WS, load testing and native safety auditing.
D. Authenticated distributed transport, durable owner_epoch/consensus,
   protected high-watermarks, replay/storage cleanup/compaction and
   external idempotency contracts.
E. Full stdlib, generics, package manager, LSP/debugger, benchmarks.
F. Only at the final explicit gate: compile/test everything, resolve ALL
   errors, fuzz/conformance/upgrade torture and performance regression.


## Source-only checkpoint: direct LLVM native Guest async + safety work

All work remains on feature/runtime-s0; main stays unchanged.

- New ucellc-async-llvm: direct typed i64/u64/bool scalar state
  dispatch in native LLVM IR; signed/unsigned overflow, division,
  await arguments, effect ordinals, next state and return paths.
- Logical && / || use true LLVM branch/PHI short-circuiting.
- New ucellc emit-async-llvm command and typed effect metadata.
- LLVM GuestAsyncV1 generator: machine.ll, Rust frame/ABI shim,
  Cargo.toml, build.rs (clang object link). Commands:
  async-llvm-generate and async-llvm-build.
- Linux/Windows signed-native two-await scripts created; not run.
- Direct Rust and LLVM native Guests share a deterministic typed-MIR
  SHA256 fingerprint with explicit length/tag/endian encoding;
  no Rust Debug/HashMap order dependence. The older source interpreter
  frame fingerprint remains provisional and incompatible.
- Fixed ucell-inbox append using durable_id/incarnation, not obsolete
  Runtime-local slot/generation fields. Added OS exclusive file lock
  and optional externally trusted minimum journal sequence for rollback
  detection, without claiming distributed consensus.
- Fixed malformed ucell-io Cargo.toml dependency section.
- TCP Mio readiness server drains readable stream to WouldBlock;
  new ServerControl + OS Waker supports immediate reactor stop.
- Ownership checker rejects temporary borrows and live Actor state
  passed directly to an awaiting external effect.

This is SOURCE CODE ONLY, not a verified result. No cargo, clang, tests,
sanitizers, OS native runs or benchmarks were executed by instruction.
Direct LLVM Guest ABI is not production-frozen. All S0/G0-G8 acceptance
gates remain OPEN; draft PR stays unmerged.

Next: fully sound MIR regions/ownership, cross-toolchain native ABI
conformance, production IOCP/epoll completion+cancel, canonical ARB
and revocation, durable actor owner fencing, distributed consensus,
external idempotency contracts, final quality/performance acceptance.


## Next implementation checkpoint: verified async MIR, bounded effects and Actor state CAS

This source milestone adds direct engineering work on the same working
branch feature/runtime-s0 (no main change or extra branch).

1. Bounded external-effect execution:
   - New ucell-effects-executor with fixed worker count and bounded queue.
     Nonblocking try_submit returns Full/Closed instead of blocking
     M:N Actor scheduler workers; panics are isolated and counted.
   - ucell-async-host supports pinned source and signed native Guest
     offloaded spawns, plus a durable source offloaded option.
   - ReleaseManager exposes active-only offloaded spawn variants.
   - An offloaded job now retains its OWN classified ImagePin and Arc
     CodeImage until its callback and captured native drop glue finish.
     Actor cancellation alone cannot unload code still used by a job.
   - Source tests cover cancellation while a worker is still blocked,
     and closed-pool rejection. Real stress/sanitizer runs pending.
   - This transitional blocking pool is NOT a production IOCP/epoll
     completion driver or an unlimited I/O concurrency mechanism.

2. Defensive typed async MIR verifier:
   - Validates recursive operand types, operators, return type,
     exact resume slot birth, local definite initialization, await
     arguments, state transitions and control flow completeness.
   - Rejects malformed or optimizer-constructed MIR before native code
     generation; frame snapshots cannot silently read unborn slots.
   - Limits expression depth and counts to bounded values.
   - Sound ownership/region analysis, native destructor proof and full
     Actor type/effect checking are still incomplete.

3. Revision-fenced Actor async state:
   - New StateTicket contains owned canonical state bytes and original
     signed release ID, Actor type, schema version and monotonic revision.
   - Every successful normal message turn and hot migration increments
     the state revision, while cached duplicate replies do not.
   - Commit arrives via the Actor mailbox, under the SAME state lock as
     normal messages and hot migrations. Rejects stale ticket/release,
     unexpected schema and mismatched original state.
   - Old code destructor/unload is moved OUTSIDE the Actor state lock.
   - Nonblocking submit_ticket returns a CommitReceipt that can be
     polled without blocking scheduler workers.
   - Ticket comparison is optimistic state fencing, not transparent
     distributed exactly-once or rollback of remote side effects.

4. Direct LLVM Guest cross-target build and concrete scenario:
   - Generated build.rs now uses Cargo TARGET to select clang target,
     COFF .obj on Windows and .o elsewhere, and links only the cdylib.
   - New examples/async-ticket-demo demonstrates slow external work
     crossing a schema migration, stale commit rejection, fresh ticket
     acceptance and result 43.
   - These commands and tests exist as source and were NOT EXECUTED.

5. Current acceptance and remaining critical path:
   - NO compilation, clippy, cargo tests, native runs, fuzz, sanitizers
     or benchmarks performed by the user's explicit source-first policy.
   - Direct LLVM async still covers a scalar subset, with full CFG,
     nested waits, ownership/regions/generics and native ABI hardening
     open. Real IOCP/epoll completion and cancellation, canonical ARB
     v1, distributed fencing and consensus remain incomplete.
   - Main untouched, PR #1 Draft. All production safety gates OPEN.

Next implementation priorities: integrate StateTicket with compiler-generated
Actor async effects; build a true async OS completion reactor; finalize
native package dependencies/signing and multi-version resource ownership;
expand typed MIR CFG/nested control-flow and analyze borrow regions.


## Source checkpoint: shared Mio TCP send reactor, native I/O fencing, stable VM frame identity

All changes remain on feature/runtime-s0; main untouched.

1. New multi-socket ucell-net write_reactor (real Mio OS-readiness):
   - One Poll thread manages multiple TCP sockets; no per-write thread,
     idle sockets deregistered rather than continuously listening WRITABLE.
   - Bounded cross-thread commands and native I/O OpToken admission.
   - NativeIo CodeImage pins retained through final byte completion.
   - Handles positive short writes, WouldBlock/Interrupted, cancellation,
     partial bytes, connection close and reactor shutdown.
   - Dirty ConnectionId work scheduling processes only active sockets in
     common path. Cancellation epoch triggers an all-socket scan only
     when required. Each socket has a 256 KiB per-turn byte budget.
   - WriteReceipt can be polled or waited by external threads.
   - send_to_actor maps native write completion directly into ActorRef
     without per-write threads; Callback-classified pins protect mapper
     code and destructor after NativeIo operation completion.
   - Rejected command captures drop outside the admission mutex.
   - Existing EchoServer is a separate readiness prototype.

2. Native buffer and completion correctness:
   - OperationTable now holds immutable, address-stable Arc<[u8]> send bytes.
   - with_buffer uses short token-table locks; OS socket write executes
     outside global mutex with a cloned CodeImage pin.
   - RAII BufferLease tracks outstanding inspections and keeps immutable
     bytes + native code alive through the syscall.
   - complete rejects premature finalization with OpError::Busy until
     all leases have returned. Cancel does not free active buffers.
   - This read-only send API must NOT be used for kernel-writable
     receive buffers; full IOCP overlapped read/write completion fencing
     and exclusive mutable receive leases remain P0 work.

3. Stable source continuation fingerprints:
   - ucellc-continuation implements versioned, deterministic tagged SHA256
     encoding of function/slot/statement/AST/await graph identity.
   - Source PlanMachine uses it instead of Rust Debug serialization.
   - Old Debug-based frames and separate typed native MIR frames remain
     intentionally incompatible without explicit signed migration.

4. Native durable offload and lifecycle correctness:
   - ReleaseManager + Host now expose signed native GuestAsyncV1 with
     durable Inbox and bounded external effect pool.
   - Timer cancellation/shutdown drops native captures outside mutex;
     timer ID wrap/reuse is rejected.
   - LLVM Guest output bridge validates all output descriptors before
     copying bytes, fixing Rust ownership errors.

5. Validation and next critical work:
   - No cargo build, clang, unit tests, fuzz/sanitizers, native Linux/Windows
     runs or benchmarks executed per source-first user instruction.
   - All S0/G0-G8 production safety/build/performance gates remain OPEN.
   - Next: actual kernel IOCP overlapped completion plus shared TCP read/
     accept, Actor networking and overload policies, TLS/HTTP2/WS,
     full LLVM control-flow/nested await/ownership, canonical signed ARB,
     durable distributed ownership/consensus and final comprehensive tests.


## Source-first checkpoint: network Accept/Read, Wire framing and live Actor delivery

All commits remain on feature/runtime-s0. Main remains untouched.

1. Actual nonblocking shared Mio TCP Accept/Read Reactor:
   - New ucell-net/src/read_reactor.rs owns listener + many nonblocking
     TCP connections on one OS readiness thread, using a registered Waker.
   - Bounds max client count, max read chunk (64 KiB), 256 KiB read work
     per socket/turn and finite command queue. Pauses/rearms listener
     at connection capacity and drains accept to WouldBlock.
   - Every socket has at most ONE pending event when the recipient Actor
     mailbox is Full. The socket's readable registration is disabled
     until the message can be admitted; a bounded retry timer runs
     only while such pending events exist.
   - Offers both automatic mailbox backpressure (bind) and manual
     per-chunk credit flow control (bind_credit_controlled). The Actor
     must call ReadHandle::resume(conn) to permit the next Data chunk.
   - Closed notifications preserve order after previously queued Data.
     Errors, shutdown, limited mailbox and OS close are explicit paths.
   - Added source-only TCP loopback and backpressure/credit tests.

2. Stream framing and versioned Actor wire delivery:
   - New wire_frames streaming codec implements 4-byte little-endian
     length prefix for the existing canonical ucell-wire format.
   - Handles fragmented/coalesced TCP segments, full checksum validation,
     1 MiB wire packet cap and 64 KiB input-per-feed bound. A malformed
     frame poisons its decoder; it is never partially dispatched.
   - New WireIngress keeps one incremental decoder and a bounded FIFO
     per connection. It forwards verified WireEnvelope objects directly
     into a target Actor mailbox and WITHHOLDS read credits on Full.
   - New VersionedActorRef::try_send_wire returns original WireEnvelope
     on mailbox rejection (Full/Closed/RuntimeStopped), making retry
     correct; the existing send_wire error behavior is preserved.
   - WireIngress::new_versioned sends directly to the upgrade-safe Actor.
     WireRegistry adaptation still runs in the Actor execution turn under
     its migration mutex, never at a guessed network receive version.
   - Close rejection by the bounded reactor command channel is retained
     in close_pending; retry_all can progress both message backpressure
     and deferred Close/Resume work. Host should schedule retry_all only
     while needs_retry() is true.
   - Added source-only end-to-end scenario: old v1 wire message over one
     TCP connection, live Actor v1->v2 additive migration, second old v1
     request over same connection, expected counter 7 -> 14.

3. Safety boundaries still OPEN:
   - Mio readiness is NOT complete native Windows IOCP overlapped I/O.
     No kernel-owned mutable receive buffers, final completion fencing,
     TLS/QUIC, authenticated peers, anti-replay owner epochs or consensus.
   - Wire SHA256 checksum verifies accidental corruption, NOT authenticity.
   - Ingress needs host-managed bounded retry scheduling when a downstream
     Actor remains full. Delivery is not globally exactly-once and
     an abrupt process crash may lose in-memory queued messages.
   - Source-only acceptance: NO Rust build, unit tests, Linux/Windows
     native runs, fuzzing, ASAN/TSAN or performance benchmarks executed.
     This work is not claimed ready for production.

4. Next implementation work:
   - Host lifecycle for retry timers, explicit connection ownership
     generation and distributed routing/fencing.
   - Production async OS drivers: Linux epoll and Windows IOCP send/recv
     submission, completion queue, cancel/close and resource lifetimes.
   - Native TLS, protocol upgrades and Actor frame backpressure metrics;
     signed ARB dependency closure, code lifecycle and hot migration.
   - Continue compiler CFG/await, ownership and region proof, generics,
     packaging, debugger, library and final comprehensive acceptance.


## Source checkpoint: Host-integrated Actor Wire TCP + resource safety

All work remains on feature/runtime-s0. Main is unchanged. This checkpoint
documents committed source changes; none has been compiled or tested.

1. New ucell-net::wire_service::ActorWireServer:
   - Builds a real Mio TCP read/accept reactor, bounded ReadEvent Actor,
     one WireIngress and ONE shared WireRetryDriver per service.
   - Allows regular Actor mailboxes or hot-upgradable VersionedActorRef
     targets; Wire schema adaptation remains under the Actor migration lock.
   - Two-stage listener startup: the new bind_credit_controlled_paused
     factory disables listening until routes and retry driver are published.
   - A coalesced Condvar wakeup and configurable retry interval restore
     denied read credits, deferred closes and backpressured Actor sends.
   - Idle retry threads sleep and do NOT exist per connection.
   - Exposes IngressStats (connections, queued frames, pending bytes,
     incomplete decoder bytes, deferred close count) and RetryStats.

2. New resource and security policies:
   - Exact pending Wire bytes are charged on decode and refunded on
     accepted Actor delivery, closure or parser failure. Defaults: 2 MiB
     per connection, 32 MiB total queued decoded envelopes.
   - Incomplete decoder buffers have a SEPARATE global 16 MiB budget;
     each decoder retains at most a 1 MiB unfinished canonical frame.
   - Deferred Close IDs are bounded. Saturation fails closed by
     stopping the whole reader, not leaking unbounded close entries.
   - ActorWireServer binds loopback-only by default; remote plaintext
     requires explicit allow_unauthenticated_remote=true. Wire SHA256
     integrity is NOT a peer authentication mechanism. Do NOT deploy
     remote plaintext in production.
   - Source-only tests cover memory accounting, partial-frame memory,
     fragmented TCP messages, mailbox saturation, automatic retry and
     ordered delivery after the consumer is unblocked.

3. Read/write reactor lifecycle hardening:
   - Corrected the read Reactor event-loop credit_controlled parameter
     mismatch (would otherwise prevent compilation).
   - Graceful EOF after explicit read credits and stale Resume protection.
   - OS worker exit now seals new command admissions under the same lock
     as producers BEFORE the final queued-operation drain.
   - Accepted write OpTokens drain with terminal Cancelled status, so
     stopped reactors do not indefinitely retain CodeImage native pins.

Remaining P0: real Windows IOCP overlapped send/recv completion, safe
kernel-writable receive buffers, TLS/QUIC, authenticated distributed
Actor routing/fencing and durable replay; LLVM full async CFG, ownership,
ARB signed packaging, final Linux/Windows ABI and performance acceptance.

Verification policy unchanged: no cargo, clang, tests, sanitizers, fuzz
or benchmarks executed. PR #1 Draft; all production gates OPEN.


## Source checkpoint: bounded TCP lifetime, safe Actor stop and LLVM frame identity

This milestone is on feature/runtime-s0 only; main remains untouched.

1. Bounded TCP peer and frame lifetime:
   - Every incomplete Wire frame now has a monotonic, ABSOLUTE
     assembly deadline (default 10s). Sending trickle bytes does
     not reset it; completing one frame and starting another in the
     same TCP chunk establishes a new deadline for the new frame.
   - Accepted peers must deliver their first complete Wire frame
     within 15s by default. The first-frame clock is independent of
     downstream mailbox backpressure and the subsequent frame clock.
   - The ONE shared WireRetryDriver computes nearest timeout across
     all sessions, so even without queued Actor work it wakes to
     reclaim incomplete buffers and close offending connections.
     No per-connection timer thread is created.
   - The Mio read reactor limits admitted sockets by source IP
     (ActorWireServer default 64 concurrent sockets per IP, with
     global session cap 1024). Closed sockets return the IP slot.
     A bounded 128-accept-attempt budget per turn prevents a stream
     of rejected peers from starving existing socket I/O.
   - StartReceipt now confirms the listening socket is actually
     registered with the Mio kernel poll registry before
     ActorWireServer::bind returns success; route publication remains
     two-phase and start-paused.
   - ActorWireServer has deterministic shutdown, rejecting new
     ReadEvents, joining its socket/retry threads and clearing
     queued/partial bytes and pending Close records.

2. Actor process correctness:
   - ActorRef::close explicitly marks mailbox admission closed,
     returns a status on first close and preserves terminal reason
     StopReason::ExplicitClose. In-flight handlers can finish.
   - Both close and ActorTask termination drop queued message
     payloads OUTSIDE the mailbox mutex to avoid reentrant native
     destructor or callback deadlocks during hot upgrade/unload.
   - Runtime::spawn uses checked atomic ActorId allocation; after
     exhausting the u64 slot range it fails with ActorIdExhausted,
     rather than wrapping to a stale Actor address.
   - Source-only tests cover explicit close under reentrant drop
     and ID exhaustion.

3. Direct native LLVM async ABI:
   - Generated native FRAME_ID is now SHA256 domain-separated v2 over
     verified typed MIR plan, Actor type ID, schema version and
     qualified function name. Wrong-type/wrong-version suspended
     frames cannot be accidentally accepted despite identical MIR.
   - Generated GuestAsyncV1 output publication rejects aliased
     output descriptors/outcome and overlapping payload memory,
     validating all regions before copying any bytes.
   - Output arrays remain borrowed with std::array::from_fn rather
     than moved, avoiding a new Rust code-generation compile error.
   - Old plan-only LLVM async frame IDs require explicit version
     migration; the new digest is an identity guard, NOT a signing
     or OS memory-isolation proof.

4. Not yet implemented or verified:
   - NO intermediate build, cargo tests, clang, native Windows/Linux
     runs, sanitizers, fuzzing or QPS benchmarks executed per the
     user's source-first policy. All S0/G0-G8 gates remain OPEN.
   - Production TLS mutual authentication, Windows overlapped IOCP,
     Linux readiness conformance, distributed owner fencing and
     durable redelivery remain missing. The current network is
     still plaintext loopback by default.
   - Full LLVM nested async CFG, borrow/region ownership proof,
     native destructor ABI, ARB signing/dependency closure,
     compiler/stdlib completeness and benchmarking remain P0.

Next work: native IOCP completion and exclusive kernel-write buffers;
Actor outbound response path and complete request/reply session routing;
distributed actor epoch/ownership, compiler control-flow and native
ownership, crash/upgrade/sanitizer acceptance and performance tests.


## Source checkpoint: bidirectional Actor Wire request/reply transport

All changes are on feature/runtime-s0 only. Main is unchanged.

1. Same-socket nonblocking TCP response path:
   - TcpReadReactor now also owns bounded outbound nonblocking WRITABLE
     work on the EXACT TCP sockets accepted by its READABLE loop.
   - ReadHandle::send(connection, bytes) enqueues a write with a
     SendReceipt that reports OS socket bytes written or WriteFailure.
     One send caps at 1 MiB + 4-byte prefix, with a shared default
     32 MiB outbound queued memory reservation.
   - Positive short writes progress until WouldBlock or a per-socket
     256 KiB work budget; pending output can progress even when inbound
     Actor credits are paused and no per-connection thread is created.
   - Normal send completion, rejection, closed/unknown connection and
     shutdown return owned-byte reservations and terminalize receipts.
     Socket errors propagate their OS error code.
   - This is readiness-based Mio, NOT an IOCP overlapped write driver.

2. Separate canonical versioned reply protocol:
   - New wire_replies.rs uses UCELRPLY (distinct from request UCELWIRE)
     with major version, reply status, actor type ID, schema version,
     nonzero request ID and canonical ucell-schema Value payload.
   - Length-prefixed reply frames (4-byte LE) carry an unkeyed SHA256
     corruption check. Wire replies cannot be decoded as Actor invokes.
   - ReplyDecoder handles fragmented and coalesced TCP frames with
     bounded single-feed input, strict max frame and fail-closed
     poisoning on invalid checksum or malformed payload.
   - SHA256 is NOT authentication; production network use requires
     peer-authenticated TLS and anti-replay/ownership fencing.

3. Business Actor request routing and reply port:
   - WireIngress::new_routed and ActorWireServer::bind_routed deliver
     a RoutedWire{connection,envelope,reply_port} to a business Actor.
   - WireReplyPort contains no raw fd or native pointer: only a typed
     ReadHandle, unchanging connection ID, Actor identity/schema and
     request ID. request.reply(status, value) emits UCELRPLY on the
     same socket without a global application connection table.
   - Mailbox Full errors recover the ORIGINAL owned WireEnvelope for
     FIFO retry under credit-controlled backpressure.
   - request_id 0 is fire-and-forget and cannot be replied to.
   - Real-loopback SOURCE tests cover correlated reply decoding and
     request_id 0 refusal, in addition to the existing migration case.

4. Caller-side bounded correlation:
   - WireCallBook tracks at most configured pending requests; each
     registered request ID is checked and never reused.
   - Completed replies must match request ID, Actor type and Schema
     version; wrong identity leaves the pending call active.
   - CallReceipt supports nonblocking polling or Host-side waiting.
     Shared expire(now), next_deadline(), cancel(id) and close()
     reclaim timed-out/rejected/shutdown pending calls without
     a separate thread per request. Duplicate/late replies rejected.

5. Unverified/next:
   - No cargo compile, LLVM/clang, tests, native Linux/Windows sessions,
     sanitizers, fuzz, network stress or performance benchmarks were
     executed per user instruction; all S0/G0-G8 gates remain OPEN.
   - There is no complete async TCP client connector/reader yet, nor
     a durable request/reply network resume/retransmit protocol.
     WireCallBook is the bounded correlation primitive, not a
     completely wired outbound client.
   - Writable-interest Mio is not Windows native overlapped IOCP.
     TLS peer authentication, caller identity, distributed Actor
     fencing, ownership migration, exactly-once external effects,
     fairness tuning and hard QPS benchmarks remain future P0.
   - Further areas: per-socket outbound queue byte ceilings, graceful
     TCP half-close response drain, native async CFG/ownership and
     C ABI/dynamic library validation, signed ARB trust.


## Source checkpoint: bounded outbound Mio RPC client, versioned Actor response

All source changes are on feature/runtime-s0 only. Main is unchanged.
No intermediate build/tests/sanitizers/native runs/benchmarks executed.

1. A new ucell-net wire_client owns ONE Mio nonblocking outbound TCP
   worker and one WireCallBook. The loopback-by-default Host connect
   accepts finite connect timeout and explicit unsafe remote opt-in.
   ClientHandle.call registers monotonic request IDs and deadline,
   reserves finite send bytes, enqueues UCELWIRE without blocking an
   Actor and returns a CallReceipt. ReplyDecoder decodes UCELRPLY and
   CallBook matches request ID, Actor type and schema. Malformed or
   mismatched identity replies fail closed; late/duplicate replies
   cannot take another call's slot.
   ClientHandle.notify sends request_id=0 one-way messages with the
   same outbound quota and no pending CallReceipt. Shutdown or socket
   failure settles pending calls as Closed and refunds all write bytes.
   The worker uses at most 256 commands per event turn and 256 KiB
   per I/O direction, not one thread per request.

2. Server connection correctness: full-duplex Mio accepted socket
   remains writable for a finite two-second interval after a peer FIN
   (shutdown Write); pending Actor replies can still flush over the
   same connection. The absolute drain timeout prevents a peer
   holding buffers forever. Fatal socket errors do not receive grace.
   WireReplyPort supports one successful response admission across
   ALL cloned ports, with failure resetting its atomic state for retry.
   A new 4 MiB PER-CONNECTION output reservation complements the
   shared 32 MiB Reactor budget. Admission/completion/close/shutdown
   refund the exact payload bytes. Both server/client command intake
   are capped at 256 submissions per event turn for socket fairness.

3. Hot-upgradable Actor RPC: VersionedActorRef now supports
   try_send_wire_with_callback with original WireEnvelope returned on
   mailbox rejection. It dispatches under the normal ProgramCell
   migration/state lock and invokes a nonblocking, panic-isolated
   completion callback after dispatch. Channel-based synchronous
   call_wire, call and commit receipt paths remain supported.
   ActorWireServer.bind_versioned_routed connects this API to the
   original TCP WireReplyPort, returning UCELRPLY Ok(Value) or
   GuestFailure(Null) without exposing Guest internals.

4. Source-only acceptance scenarios include: pipelined RPC calls
   over a single connection; one-way notify; timeout and terminal
   shutdown refund; cloned reply port duplicate prevention;
   full-duplex client FIN then Actor response; live V1->V2 Actor
   additive migration while the old client remains connected and
   sends a second original-schema request.

5. Open critical gates: this code has NOT been compiled/tested,
   checked under Windows/Linux native sockets, fuzzed or benchmarked.
   Mio is NOT Windows native overlapped IOCP. TLS/QUIC authenticated
   peer transport, distributed owner epochs, durable Inbox replay
   and exactly-once external effects remain incomplete. Typed
   response schema migration, full native compiler async CFG,
   ownership, dynamic-library ABI, signed ARB and hot-upgrade
   torture/performance gates also remain OPEN.

Next: native IOCP completion lifecycle with exclusive kernel receive
leases, safer cross-node identity/routing, client cancellation and
proper graceful connection drain, response schema adapters, then
broad cross-platform build and validation in the final phase.


## Source checkpoint: RPC replay isolation, cancellation and poll starvation fixes

One development branch only: feature/runtime-s0. Main is not modified.

1. Cross-client idempotency key correctness:
   - The previous WireCallBook gave EVERY new TCP client request IDs
     1,2,3,..., which collides in the shared per-Actor replay window:
     the second client can incorrectly receive ReplayConflict.
   - Production WireCallBook::new now obtains an OS CSPRNG random
     nonzero 64-bit session namespace via getrandom 0.3. The low 64
     bits contain a strictly increasing per-book sequence counter:
       request_id = (namespace << 64) | sequence
   - Counter exhaustion fails explicitly. A zero namespace is rejected;
     with_namespace remains for deterministic tests and externally
     managed trusted recovery only.
   - The source TCP upgrade acceptance now includes TWO independent
     WireClient instances calling one live V1->V2 Actor, with expected
     counter sequence 7 -> 14 -> 21 and no cross-client ID conflict.
   - This is probabilistic session isolation, NOT cryptographic actor
     authentication, durable cluster-wide ID allocation or a proof
     against malicious replay.

2. Safe best-effort RPC cancellation and deadline-driven send queue:
   - ClientHandle::cancel removes a pending call and resolves its
     CallReceipt as CallError::Cancelled, without stopping the socket.
   - Each outbound SendCommand now records its optional request_id.
     The Mio worker checks the CallBook before writing the first
     byte and discards expired/cancelled UNSENT frames, releasing
     their full pending byte reservation.
   - A frame which already transmitted a prefix MUST be completed
     even if the caller cancels; otherwise the TCP byte stream would
     become corrupted for every subsequent request.
   - Remote effects may still execute: cancellation is not a
     server acknowledgement, a rollback or exactly-once guarantee.

3. Confirmed source-level integration correction:
   - The expansion of ReadError for outbound writes left exhaustive
     matches in WireIngress::close_or_defer and retry_all incomplete.
     Both now cover TooLarge, OutboundBudget and ConnectionBudget,
     fixing a compiler-blocking non-exhaustive pattern.

4. Mio kernel readiness fairness under sustained producer work:
   - Bounded accept and command batches were insufficient because
     both client and server loops could continuously 'continue'
     without calling poll.poll when virtual readiness remained true.
   - Both loops now use ZERO-timeout Poll whenever there is pending
     virtual work, refreshing socket I/O and connection readiness
     instead of starving OS events indefinitely.
   - A source-only loopback test sends 300 one-way Wire notifications
     and then an RPC on the SAME socket, requiring the correlated
     result and all 300 notifications to complete.

5. Remaining critical engineering and acceptance:
   - All changes committed SOURCE ONLY per user instruction.
     No cargo build, unit tests, Windows/Linux runs, sanitizers,
     fuzzing, load tests or benchmarks have been executed.
   - Mio readiness is not native Windows IOCP overlapped completion.
     Authenticated TLS/QUIC, durable cross-node replay, owner epochs,
     reply schema migration, full LLVM async CFG and ownership,
     native ABI correctness, signed ARB and production benchmarking
     remain OPEN.

This milestone is NOT a verified or production-ready implementation.

## Source checkpoint: outbound Mio RPC partial reply lifetime

- Added a nonzero configurable absolute incomplete-reply deadline
  (default 10s) in ClientLimits. Trickle bytes do not reset its clock.
- Poll uses the earlier of call expiry or partial reply expiry even
  with no outstanding RPC calls; terminal teardown frees the decoder,
  queued write reservations and settles unfinished receipts as Closed.
- New source tests: prefix-only peer with no active calls and
  invalid zero-timeout configuration.
- Design note: docs/outbound-rpc-partial-reply-deadline.md.
- Commits: abe2387a (implementation), acd6e50c (documentation).
- All code remains uncompiled and untested on feature/runtime-s0.

## Source checkpoint: outbound TCP write lifetime

- `ucell-net/WireClient` now has independent configurable nonzero
  `partial_write_timeout` (default 30s, absolute per frame)
  and `write_stall_timeout` (default 30s, reset only on actual
  TCP write progress). The latter also covers wholly unsent notifications
  that have no registered RPC deadline.
- The Mio poll timeout is the earliest active call, partial reply,
  partial write or no-progress deadline. Timed out writes close the
  socket and use existing terminal cleanup; never truncate a partial
  length-prefixed frame and then reuse the same connection.
- Source-only deterministic clock and invalid-configuration regressions
  were added in wire_client.rs; see docs/mio-outbound-write-lifetime.md.
- Commits: 7fefe6ee, 66db787d, b6662dbf.
- Same single branch feature/runtime-s0. NOT compiled or tested.

## Source checkpoint: ordered RPC deadline index

- WireCallBook uses a HashMap for request correlation plus an exact
  BTreeSet<(Instant, request_id)> secondary deadline index.
- next_deadline() no longer scans all pending calls. Expiration visits
  only due deadlines, and all terminal paths remove index entries:
  reply completion, cancellation, receipt drop, expiry, and close.
- Index memory is bounded by max_pending_calls with no stale tombstones.
  Source regression covers identical deadlines and each removal path.
- Source: crates/ucell-net/src/wire_calls.rs.
  Rationale: docs/rpc-deadline-index.md.
- Commits: c0ab10b0, 27a45391.
- Same feature/runtime-s0 branch, main unchanged. Source-only,
  without compilation, tests, Windows/Linux runs or benchmark proof.

## Source checkpoint: structured supervision and child lifecycle

- `ucell-supervisor` now provides OneForOne (existing default),
  OneForAll and RestForOne group restart strategies.
- Per-child Permanent / Transient (existing default) / Temporary
  restart policies distinguish normal, panic and administrative exits.
  Group restart never resurrects Temporary, ExplicitClose, or a
  normally exited Transient child.
- All affected children close in reverse declaration order before
  eligible replacements are published in forward order. The *full
  replacement batch* is checked against the sliding restart budget
  before touching healthy siblings. Any restart budget overflow,
  spawn failure or restart factory panic becomes sticky terminal state.
- SupervisedRef admission holds its shared address read lock across
  send so it cannot pick an obsolete Actor after pointer publication.
  Drop/explicit shutdown closes owned child admission idempotently;
  no additional children are accepted afterward.
- Added source-only tests for all strategies, policy interactions,
  group-budget rejection, factory panic, and shutdown ownership.
- Source: crates/ucell-supervisor/src/lib.rs.
  Design: docs/supervisor-restart-strategies.md.
- CRITICAL GAPS: polling rather than monitors, no preemption of
  already-running old handlers, no transactional sibling restart or
  multi-node lifetime guarantees. Initial add factory is not yet
  panic isolated. No compilation/tests/benchmarks run.
- All commits stay on feature/runtime-s0. Do not merge main yet.

## Source checkpoint: checked initial Supervisor child construction

- Added `Supervisor::try_add` and `try_add_with_policy`, preserving
  legacy add/add_with_policy signatures for compatibility.
- Checked variants catch initial child factory unwinding panics,
  report `FactoryPanicked` without publishing partial child specs or
  Actor addresses, and propagate typed Runtime spawn/closed errors.
  The Host may retry an *initial* factory failure; failed multi-child
  restarts remain terminal-fenced.
- Added regression source for initial factory panic, healthy later
  child creation, and stopped-tree child-admission rejection.
- Design: docs/supervisor-restart-strategies.md.
- Code is SOURCE ONLY; no build/tests/benchmarks have run.

## Source checkpoint: event-driven Actor exits and quiescent supervision

- Actor mailbox tracks handler execution and outstanding concurrent
  queued-message destruction, and publishes one terminal exit event
  only AFTER both have completed. `ActorRef::watch_exit` supports
  late subscriber notification, a per-Actor cap of 1024 observers,
  and nonblocking `try_send` on finite/coalesced channels.
  `ActorRef::is_quiescent` tests the final exit publication state.
- Panic payload destructors are released outside the Actor mailbox
  mutex to avoid reentrant status/CodeImage drop deadlocks.
- Supervisor registers monitored child exits before publishing their
  addresses. A single bounded (capacity 1) channel wakes Host
  `wait_and_poll(timeout)`; a wakeup always scans authoritative
  child status because notifications may coalesce or be stale.
- OneForAll/RestForOne groups CLOSE all affected old Actors before
  replacement and wait for handler+message-drop quiescence. No new
  group replacement is published while an affected old handler runs.
  Pending restart age is exposed; restart-intensity timestamps are
  recorded at actual replacement, not at initial shutdown detection.
- On a replacement failure, the supervisor becomes terminal and
  closes every managed child's ingress, including partially published
  replacements. Source regression tests cover pause-in-handler
  group restart, bounded/late exit watches, panic exits, reentrant
  panic payload drops and abandoned-message destructor gating.
- Implementation: crates/ucell-runtime/src/lib.rs and
  crates/ucell-supervisor/src/lib.rs. Design:
  docs/actor-exit-supervision.md and docs/supervisor-restart-strategies.md.
- Scope: this is a PROCESS-LOCAL exit barrier for Handler execution
  and queued message Drop. Detached background effects, callback/
  handler captures retained by external ActorRef clones, OS kernel
  operation completion and CodeImage unloading are NOT implied
  quiescent by this API. There is no force-preemption of hung handlers,
  production IOCP, distributed consensus or complete supervision FSM.
- All changes remain on feature/runtime-s0 and are SOURCE ONLY:
  no intermediate compilation, tests, sanitizers or benchmarks run.

## Source checkpoint: native CodeImage safe drop paths

- Hardened ProgramCell dispatch and migration panic handling:
  release the Actor state/migration mutex before disposing of owned
  Rust panic payloads, while retaining the exact old GuestProgram
  and CodeImage strong guards. No failed migration commits state.
- ReleaseManager retirement detaches inactive, unpinned, unreferenced
  Prepared programs under its state mutex, then drops ALL detached
  guest handlers outside that lock before attempting CodeImage
  residency reclamation. Tests cover reentrant handler destructors,
  active releases, extra Actor refs and native callback pins.
- EffectExecutor rejection paths drop unsent Task closures and their
  potentially native-owned capture destructors outside its sender
  admission lock; atomic admission vs shutdown is preserved.
- Offloaded async effect panics dispose their panic payload BEFORE
  releasing the callback's classified CodeImage pin / handle.
- Added source-only regressions for reentrant panic/destructor paths
  in ucell-app, ucell-release, ucell-effects-executor and
  ucell-async-host. Design: docs/native-drop-lock-safety.md.
- Commits: 853eea79, e9b820f2, e9bf9317, 11284e67,
  922a07ae, daa0b909.
- OPEN: FFI/raw symbol ownership, native DSO unload, async OS
  completion lifetime, migration across detached effects and full
  verification gates. No compilation or tests run by request.

## Source checkpoint: pinned callback return and timer panic lifetime

- PinnedCallback::run now returns PinnedResource<R> instead of R:
  moved native callbacks or result captures can no longer silently
  outlive the original CodeImage guard after run() returns.
  This is a deliberate SOURCE API change before the ABI freeze.
- TimerService::schedule_pinned was updated to consume/drop the
  returned PinnedResource<()> inside the timer action, and an
  independent Timer ImagePin remains held while any unwind panic
  payload is disposed of.
- TimerService::schedule now destroys rejected task closures after
  releasing the state mutex, preserving admission vs shutdown
  serialization and preventing reentrant native destructor deadlocks.
- Added source tests for an escaped callback, result drop glue,
  rejected timer callback destructor reentrancy, shutdown rejection,
  and timer panic payload destructor with CodeImage pin diagnostics.
  Added ucell-timer's direct CodeImage test-only dependency.
- Rationale: docs/native-drop-lock-safety.md.
  Commits: 2947a0a4, 73af6c35, aed1591f, 1557d915, 285c9b1d.
- Changes remain SOURCE ONLY on feature/runtime-s0. No build,
  unit tests, native DSO unload, sanitizers or benchmarks have run.

## Source checkpoint: kernel-async I/O lifetime and registered native callbacks

- ucell-io now distinguishes synchronous Mio nonblocking operations
  from stricter future kernel async operations. Strict slots move
  Prepared -> Armed -> final completion; a cancel request NEVER
  frees a pinned native buffer. Rejected OS submission and confirmed
  completion require explicit unsafe OS-ownership attestations.
- Final strict completion transfers RetainReason::NativeIo to
  RetainReason::Callback with no unpinned interval and returns
  ConfirmedCompletion. Its dispatch invokes guest result mapping
  outside the table mutex, destroys any panic payload while pinned,
  and returns PinnedResource<R> retaining the exact old CodeImage.
  Duplicate/stale tokens and inspection/completion races are guarded.
- The ordinary Mio TcpWriteReactor still uses synchronous complete();
  its Actor completion mapper has a separate Callback pin which
  outlives panic payload Drop. Native OS-specific IOCP / epoll
  implementations have NOT been added yet.
- PinnedCallback::with now returns PinnedResource<R>, matching run(),
  so even borrowed callback invocation cannot return an unguarded
  native-owned result. Both paths destroy original panic payloads
  while the image is pinned, then resume a sanitized Rust panic.
  This is a pre-ABI-freeze API compatibility change.
- New ucell-lifecycle callbacks.rs provides bounded CallbackRegistry,
  process-scoped monotonic IDs, acquisition leases, safe unregister
  vs in-flight invocation, no destructor work under registry mutex,
  and pinned callback results. ReleaseManager::register_callback
  pins the signed release before registering external Host callbacks.
- Regression test SOURCE includes strict phase and cancel/complete
  paths, replayed/stale tokens, callback result lifetime, callback
  panic, callback unregister racing invocation, and reentrant
  registration cleanup. These tests were NOT compiled/executed.
- Design: docs/io-async-completion-lifecycle.md and
  docs/native-drop-lock-safety.md.
- OPEN production gates: real Windows IOCP OVERLAPPED and explicit
  Linux epoll completion backends; retention of Busy completion
  notifications until outstanding inspectors finish; foreign
  callback trampolines and deregistration acknowledgements; DSO
  hot-unload stress tests; no untracked native pointers.
- All commits remain on feature/runtime-s0. No intermediate build,
  tests, benchmarks, fuzzing, native smoke, CI or main merge.

## Source checkpoint: reliable BUSY kernel completion staging and shutdown drain

- Completed ucell-io per-operation final-ack staging for future
  OS-native async drivers: unsafe acknowledge_async(token,result)
  stores one authoritative OS completion in its ARMED slot. An
  overlapping BufferLease may still be active; the slot retains
  its CodeImage NativeIo pin and stable buffer until the LAST short
  lease drops. That RAII release enqueues the token exactly once.
- The capacity-bounded ready FIFO and Condvar provide
  try_take_ready_async / wait_ready_async(timeout) on the Host
  completion management thread. Final delivery transfers NativeIo
  residency into a Callback-classified ConfirmedCompletion; duplicate
  acknowledgements and new inspections after acknowledgement are
  rejected, with no slot generation reuse until final claim.
- shutdown seals new admission, requests cancellation but NEVER
  treats cancellation as OS completion. ShutdownPending lists live
  Prepared, Armed and synchronous tokens; OperationStats reports
  awaiting-kernel, deferred-by-inspections, queued-ready, prepared,
  synchronous and total counts. abort_prepared_after_shutdown can
  reclaim ONLY never-submitted Prepared operations without active
  inspectors and drops native pins outside the table mutex.
- Fail-closed Drop: if a buggy Host abandons an Armed operation
  without authoritative OS completion, its stable buffer and image
  pin are intentionally leaked rather than freed during possible
  kernel access. This is NOT the normal lifetime strategy: native
  OS backends must own Arc<OperationTable> until completion drain.
- New regression SOURCE: completion ack before lease exit, duplicate
  and stale ack fences, cancelled/shutdown snapshot semantics, leaked
  table fallback, timeout/wake of management waiter, 3-op bounded
  completion burst FIFO, and pin counters after reclaim.
- Design updated docs/io-async-completion-lifecycle.md, status
  updated docs/implementation-status.md. Commits: 9fd35189,
  7aab842e, fc94d16d, d94335dc, d6293fe6, 0927508c,
  b1ad773a.
- OPEN: actual Windows IOCP OVERLAPPED heap context and final
  dequeue/cancel proof, Linux kernel-native completion driver,
  portable driver cancellation acknowledgements and OS resource
  tests; no builds, tests, runtime validation, CI or benchmarks run.

## Follow-on source hardening: pinned buffer returns and concurrent waiters

- OperationTable::with_buffer_pinned is available when a buffer
  inspection returns native-owned guest objects or callable wrappers.
  It returns PinnedResource<R> with the exact old CodeImage pin,
  unlike ordinary with_buffer intended for short scalar syscall
  results. Returning guest objects cannot silently release the last
  CodeImage pin when the original I/O slot completes.
- wait_ready_async(timeout) now retries within the caller's own
  deadline when a concurrent waiter steals a queued completion.
  Such queue contention is not reported as a timeout.
- Added regression source for resource result destruction after
  token finalization and two simultaneous waiters claiming two
  distinct final kernel notifications without loss or duplication.
- Source commits: e4368de2, 2eb3d85e, 6916559c, 1074fb3c.
  No compilation/tests/CI/benchmarks were executed.

## Windows IOCP native send backend — source-only milestone

- Implemented `crates/ucell-io/src/windows_iocp.rs` behind
  `cfg(windows)`, using Windows CreateIoCompletionPort, per-write
  WSASend / heap-stable UnsafeCell<OVERLAPPED> / WSABUF,
  GetQueuedCompletionStatus, CancelIoEx and WinSock error handling.
  Target-only dependency: windows-sys 0.61 with Win32 Foundation,
  System IO and Networking WinSock features.
- Each native send holds a KernelBuffer Arc, an Arc<TcpStream> and
  an OpToken until the authoritative OS completion is dequeued.
  The OperationTable pins the exact signed CodeImage through that
  final event, then transfers native residency into callback result
  and Actor mailbox PinnedResource lifetimes.
- Socket registration, in-flight writes and single-write payload
  have separate finite quotas. Socket IDs are monotonic, and
  per-operation OVERLAPPED pointers are owned by the in-flight map.
  Synchronous definitive WSASend rejection is separate from
  WSA_IO_PENDING and normal success; neither accepted state frees
  native memory until the IOCP packet is actually dequeued.
- Stop seals new submissions and requests CancelIoEx; it does NOT
  count as final OS completion. drain_until(timeout) returns pinned
  acknowledgements and a boolean indicating whether the entire
  operation table has reached zero active tokens. Timed-out shutdown
  must keep the driver alive for later drain.
- The catastrophic Drop fallback intentionally retains/forgets
  unacknowledged native OVERLAPPED contexts and OperationTable's
  CodeImage-backed buffers instead of risking use-after-free.
  This fallback is not a normal OS resource reclamation strategy.
- `ucell-net` now exports the Windows-only IocpWriter and a
  native completion -> pinned Actor mailbox adapter. If mailbox
  admission fails, the original PinnedResource message is returned
  for retry without repeating a side-effecting Guest mapper.
- Windows-target regression source added for localhost IOCP
  WSASend/GQCS send, shutdown cancellation races, pinned Actor
  message delivery and independent admission quotas. NONE of the
  tests has been executed.
- Full explanation: docs/windows-iocp-driver.md.
- OPEN: compiling and executing on Windows; IOCP WSARecv,
  AcceptEx, native read/accept server integration, TLS, end-to-end
  choice of transport backend, Linux native io_uring, sustained
  performance/QPS and OS kernel cancellation/close stress testing.
- Entire change set remains committed on the ONE branch
  feature/runtime-s0. No compilation, tests, CI, benchmarking
  or merge to main was performed in this session.

## Windows IOCP follow-up: quotas, drain preservation and mailbox backpressure

- IOCP writer now exposes new_with_limits(max_inflight,max_sockets,
  max_send_bytes). It enforces finite socket count and maximum
  per-send memory before creating an OS submission context; default
  convenience configuration uses max_inflight socket quota and a
  1 MiB maximum write.
- Explicit source-level fix: unsubmitted native SendContext allocation
  failure, after an operation is armed, completes via the guaranteed
  no-kernel-submission rejection path rather than leaking the token.
- Kernel-mutated OVERLAPPED is housed in UnsafeCell, with raw pointers
  passed to WSASend and CancelIoEx; Rust shared references never claim
  immutable ownership of kernel-mutated bytes.
- drain_until now returns DrainFailure{completed,error} on OS errors
  instead of dropping previously acknowledged pinned completions.
  Native/guest business messages are retained even when a later
  GQCS operation fails.
- IOCP Actor bridge now formats admission errors without requiring
  Debug from guest-owned payloads. Windows regression source checks
  that a saturated Actor mailbox returns the original
  PinnedResource<Message>, which can be retried exactly once without
  rerunning its Guest mapper, preserving signed CodeImage residency.
- Updated docs/windows-iocp-driver.md and IO lifecycle status.
  All source changes remain on the single feature/runtime-s0 branch.
- Windows IOCP backend is SEND ONLY and is NOT the project's default
  network transport. No target compilation, tests, CI, OS stress,
  benchmarks, throughput comparisons or formal native unload proof
  were executed.

## Windows IOCP full-duplex WSARecv and per-socket concurrency — source milestone

- The Windows IOCP transport now implements real `WSARecv` as well
  as `WSASend`, both sharing one completion port and one
  generation-tagged `OperationTable`. `IocpTransport` aliases the
  preexisting `IocpWriter` name during the source API transition.
- Added `begin_async_receive_pinned(capacity,pin)`: the operation
  slot records the receive byte limit and original CodeImage without
  making a second copy of the kernel-writable buffer. Send bytes
  remain immutable `KernelBuffer`; each native WSARecv context
  owns exactly one writable, heap-stable `Box<[u8]>` and its
  flags/OVERLAPPED inside UnsafeCell. No Rust shared reference
  aliases a kernel-writable region.
- A definitive GQCS packet now records direction plus owned
  receive bytes before publishing the final operation-table ack.
  `try_take_ready()` returns typed `IocpEvent { token, direction,
  completion, received }`; `IocpEvent::dispatch` runs the mapper
  while retaining the original CodeImage pin and wraps its result
  in `PinnedResource<R>`.
- Shutdown drain and `DrainFailure` preserve the entire typed
  IocpEvent (including receive payload) rather than dropping
  received data on OS errors. `OperationTable::wait_for_ready_signal`
  allows the IOCP management thread to await events without
  stealing token metadata needed to assemble these results.
- Socket-local ordering: at most one in-flight WSASend and one
  in-flight WSARecv per socket, while different sockets can submit
  concurrently. Both admission lanes clear only after a definitive
  OS completion or synchronous rejection.
- Connection close: `close_socket` seals a socket for admission
  and requests cancellation for all outstanding operations. It
  does NOT free the socket or native buffers until final GQCS
  acknowledgement. Existing `unregister` semantics are unchanged
  (admission removal without proactively canceling accepted work).
- Windows-only regression SOURCES cover concurrent send/receive
  on one socket, receive payload delivery to a typed Actor mailbox,
  zero-length successful receive as EOF, cancellation race,
  direction-specific bounds, per-socket duplicate receive
  rejection, and connection-close fencing.
- Design: docs/windows-iocp-driver.md,
  docs/io-async-completion-lifecycle.md.
  All changes continue on feature/runtime-s0, with no new branches.
- Not complete: Windows AcceptEx / native accept loop, integration
  as EchoServer/Wire default, Linux kernel-native async driver,
  real scheduler-backed completion dispatch, and measured IOCP
  performance. No source build, Windows execution, tests,
  benchmarks, CI or native DSO safety verification performed.

## Source milestone: Windows AcceptEx admission and Linux native epoll readiness

- Windows: added `crates/ucell-io/src/windows_acceptex.rs`.
  Bounded native AcceptEx listener uses dynamically fetched provider
  function pointer (WSAIoctl + WSAID_ACCEPTEX), heap-stable OVERLAPPED
  contexts, separate listener completion port, zero initial receive
  bytes, required dual-address output buffer, SO_UPDATE_ACCEPT_CONTEXT,
  explicit final GQCS retirement and per-operation CancelIoEx.
  Quota counts BOTH posted and completed-but-unclaimed accepts.
- `IocpAcceptor::replenish(target)` enables Host-driven refill of
  pending accepts without exceeding global posted+ready capacity.
  `drain_until` retains all accepted sockets/outcomes across errors
  and reports whether the kernel accept queue actually reached zero;
  cancel/stop alone never frees an unacknowledged native context.
- `IocpWriter::register_owned` returns the unchanged TcpStream on
  admission/OS association error. The accepted socket is associated
  once with the full-duplex writer's IOCP after SO_UPDATE_ACCEPT_CONTEXT.
  The listener owns its own IOCP; this is NOT a single unified
  accept/send/recv port yet.
- Windows `ucell-net/src/iocp_accept.rs` adds a version-pinned
  AcceptEx -> IOCP registration -> Actor mailbox bridge. Guest
  mapper panic payload Drop is fenced while the Callback ImagePin
  is live; rejection returns the original accepted socket or
  PinnedResource Actor message for retry.
- Linux: added `ucell-net/src/linux_epoll.rs` and
  `ucell-net/src/epoll_actor.rs`. Uses native epoll_create1,
  epoll_ctl/epoll_wait, bounded EPOLLONESHOT readiness,
  generation-coded 64-bit token payloads, per-event old CodeImage
  Callback pins, explicit rearm, stale-event rejection, and Actor
  mailbox admission with pinned error ownership.
- Linux direct epoll is READINESS, not an IOCP-style kernel-owned
  buffer/completion path. The Host still performs ordinary
  nonblocking syscall I/O and must rearm after draining to EAGAIN.
  Existing Mio network services are unchanged.
- New source-only regression fixtures include Windows AcceptEx
  loopback -> owned IOCP socket -> WSARecv, cancellation/stop,
  accept ready/backlog quotas, idempotent capacity refill and
  Actor handoff failure/retry; Linux loopback epoll writable/readable,
  EPOLLONESHOT rearm, generation recycling, no-image Guest dispatch
  rejection, shutdown image retention and pinned Actor delivery.
- Updated docs/windows-acceptex-listener.md,
  docs/windows-iocp-driver.md,
  docs/linux-native-epoll.md and docs/implementation-status.md.
- Remain OPEN: unified production listener/transport lifecycle,
  autonomous bounded Host I/O worker service and Actor routing;
  native Linux stream-level read/write queues; TLS/HTTP2; native
  upgrade unload proof; direct compiler-generated Actor handlers;
  canonical ARB v1 packaging and complete v2.2 plan acceptance.
- NO compiler check, test execution, OS integration run, CI,
  benchmark, sanitizer or final release gate was performed. All
  changes use one existing branch feature/runtime-s0; main
  remains untouched and PR #1 remains a draft.

## Additional Windows Host admission pump, after AcceptEx/epoll milestones

- Added `crates/ucell-net/src/iocp_server.rs`:
  `IocpServerPump::bind` creates the Windows native AcceptEx listener
  and full-duplex IOCP transport, preposts a bounded number of accepts,
  and `poll_once` replenishes the backlog and attaches completed
  sockets to the I/O transport without an Actor scheduler block.
- Lossless transport-capacity backpressure: `PumpEvent::Backpressured`
  retains the ORIGINAL TcpStream in one blocked slot; the next
  Host poll retries that same connection before accepting more.
  A supervisor may explicitly `take_blocked` to assume ownership.
  No synthetic new accept or Guest mapper replay occurs.
- `PumpEvent::Attached` carries AcceptToken and SocketId for typed
  Actor notification. Pinned Actor acceptance and response forwarding
  are provided separately by iocp_accept and iocp_actor; any
  callback path MUST protect the native CodeImage until handler and
  message destructor finish.
- Windows loopback source fixtures cover accept->WSARecv, bounded
  wait and retry of blocked accepted connection after a transport
  socket slot is released.
- Host workers are still required to drive both the dedicated
  AcceptEx completion port and the full-duplex transport's GQCS
  queue. This pump does not yet constitute a unified one-port
  native server or automatic replacement for the Mio EchoServer.
- Source-only: no compilation, tests, CI, OS ABI verification,
  benchmarks, memory sanitizer or performance tuning executed.

## Linux native TCP Host server source milestone: socket lease + bounded I/O

- Fixed a previous native old-image escape route:
  `EpollReactor::socket` now returns `EpollSocketLease` instead of
  a bare Arc<TcpStream>. The lease retains an independent original
  native CodeImage pin and a per-socket I/O gate; unregister revokes
  all future reads/writes through old leases while waiting for a
  currently executing short nonblocking syscall to finish.
  The stream Arc and guest drop glue are released before the pin.
- Added `crates/ucell-net/src/linux_stream.rs`:
  `EpollWriteQueue` has global, per-connection, per-message and
  per-turn byte limits, FIFO partial write offsets, explicit EAGAIN,
  error and cancellation paths, and release of completed/aborted
  ImagePins outside the queue mutex.
- Added `EpollIoDriver` read turns with bounded allocation,
  short nonblocking kernel syscalls, max read bytes, EAGAIN,
  EINTR retry cap, EOF and error reporting. `EpollIoTurn` owns the
  ready event's original version pin while carrying the completed
  read bytes and write receipt. `forward_io_turn` places that
  complete resource into a bounded Actor mailbox.
- Added `crates/ucell-net/src/linux_accept.rs`:
  native accept4 with SOCK_NONBLOCK/SOCK_CLOEXEC, EPOLLONESHOT
  listener, bounded ready queue, accept fairness budget,
  reactor handoff retaining original socket on capacity rejection,
  stop fence and owned pending socket drain.
- Added `crates/ucell-net/src/linux_server.rs`:
  `LinuxServerPump` combines accept4/epoll, TCP read/write turns,
  bounded output memory, capacity-backpressured accepted sockets,
  explicit Host close and shutdown ownership returns. Linux network
  Host code is now able to transfer real localhost TCP payloads
  through a source-only echo-style test fixture.
- New regression SOURCE for socket lease unregister, actual bounded
  nonblocking read/write, partial FIFO writes, global/per-connection
  memory quotas, read fairness budgets, native Actor data delivery
  while retiring old code, accept queue pressure and full server
  loopback response. No regression source was run.
- Updated docs/linux-native-epoll.md and
  docs/implementation-status.md. Existing Mio EchoServer/Wire remains
  unchanged, as do the older public branch and PR layout.
- OPEN: production-safe per-poller sharding (current queue uses one
  global mutex for nonblocking write turns), autonomous Host worker
  fairness and bounded Actor message credit, OS-native integration
  testing, true compiler-to-native-Actor lowering and remaining
  canonical hot-reload/ARB/wire/consensus acceptance gates.
- As requested, NO compilation, tests, CI, benchmarks, sanitizer or
  native DSO unloading validation has been performed. One branch:
  feature/runtime-s0, main untouched.

## Compiler typed scalar call graph — source-only milestone

- MIR Builder now accepts exact scalar bool function parameters and
  bool results, rejects generic-looking scalar types rather than
  accidentally treating them as plain i64/u64/bool.
- `lower_functions(Program)` constructs an exact module-level
  signature table before lowering ANY function body. MIR Call
  arguments and return registers use the callee's actual
  i64/u64/bool type, including context-known positive integer
  literal coercion to u64. Unknown names, incorrect call arity and
  incompatible argument/return types fail before LLVM emission.
- LLVM function declaration and entry stores now emit `i1` for
  bool and `i64` for i64/u64 instead of emitting hardcoded i64 for
  every parameter. Typed Call instructions check their MIR operand
  kinds and produce correctly typed LLVM signatures. A bool main
  returns `i32` through `zext i1`; numeric main returns through
  the existing i64-to-i32 truncation.
- `ucellc emit-mir` now collects all synchronous scalar functions
  from a module and resolves their signatures together. Actor/async
  entries remain on their separate codegen paths and are not
  mislabeled as scalar MIR.
- New regression SOURCE includes bool local/function arguments,
  bool main return, nonnegative literal passed to u64 parameter,
  exact i1/u64 LLVM call signatures, and mismatched call rejection.
- The native Actor GuestV1 Rust shim and LLVM async GuestAsyncV1
  bridge remain experimental and separate. No direct LLVM lowering
  of Actor state handlers, full generic/aggregate/indirect function
  calls or ownership-safe FFI interface is claimed.
- Updated docs/compiler-status.md and implementation status.
  All commits remain on the existing feature/runtime-s0 branch.
  No build, tests, CI, benchmarks or intermediate verification run.

## New direct LLVM synchronous Actor Guest backend — source-only checkpoint

- Added `ucellc_mir::lower_actor_handler`: verified per-Actor scalar
  state-field rewriting to private MIR bindings; state fields become
  first native inputs/outputs, followed by typed Handler message
  parameters. Arbitrary `state` expressions, unsupported fields,
  arbitrary calls, async and constructor-based Actors fail before
  native code is emitted.
- Added `ucellc_llvm::emit_actor_core`: each Handler body emits a
  real LLVM `ucell_actor_<Actor>_<Handler>_core` native function.
  A simple i64 scalar C boundary transports i64/u64 bits and
  normalized bool 0/1 into typed native LLVM CFG. On success its
  only observable output is private state/reply cells and status 0.
  Checked arithmetic, divide/rem and loop-budget failure return
  GuestStatus Failed (3) instead of process-fatal llvm.trap.
- Reused existing `ucellc_actor` canonical GuestV1: the Rust ABI
  shim still validates TypeId/schema/Handler ID/message fields,
  serializes canonical state/reply and performs additive migration.
  Native LLVM bodies are linked into the SAME cdylib/CodeImage,
  not separately reloaded or linked to an unpinned function pointer.
  The original generated Rust Actor Handler remains the fallback.
- Added `ucellc-actor/src/llvm_guest.rs` project generator,
  linking target LLVM `actor.ll` via Clang in `build.rs`. Added
  `ucellc actor-llvm-generate` and `actor-llvm-build` CLI commands,
  and examples/cer-llvm-actor/main.cer with instructions.
- Generic scalar MIR now lowers true Boolean short-circuit `&&`/
  `||` to CFG branches and a join slot. The unselected RHS
  cannot trigger arithmetic traps or further computation.
  Native Actor Handler uses the same CFG machinery.
- Generated GuestV1 Rust state/reply output now rejects aliased
  output span descriptors, metadata overlaps, and overlapping
  canonical output buffers before copying bytes, using checked
  pointer interval arithmetic. Both the bootstrap and LLVM Actor
  generated bridges share this safety correction.
- Source regression fixtures assert canonical Schema, initial
  state and MessageCatalog byte parity between bootstrap and
  LLVM Actor implementations, independent native symbols for
  multiple handlers, bool and unsigned scalar FFI, nontrapping
  status errors, invalid source rejection, and short-circuit CFG.
- Source docs: docs/native-llvm-actor.md,
  docs/compiler-status.md, docs/implementation-status.md.
- OPEN: native async Actor Handler continuation integration,
  a real cooperative yield/resume scheduler ABI, generic/aggregate
  state/values, effect-safe direct calls, signed CodeImage hot
  upgrade execute/unload validation, Windows+Linux Clang ABI tests,
  QPS/latency/allocator benchmarks and end-to-end compiler
  acceptance. Direct LLVM Actor is a restricted scalar subset,
  NOT a fully completed production language.
- All changes committed to one existing feature/runtime-s0
  development branch. As requested: NO compilation, tests,
  CI, native execution, performance measurements or merge to main.

## LLVM Async Actor read-only snapshot + signed hybrid CodeImage (source milestone)

- Added `ucellc-native-async/src/actor_llvm.rs`: `.cer`
  `async on` Handler can read immutable `state.field` scalar
  snapshots (i64/u64/bool) across `await`. The compiler rewrites
  field reads to reserved typed frame parameters, rejects mutable
  state writes, raw field dereference, unsupported constructor/async
  constructs, duplicate Actor-wide Handler message IDs and reserved
  argument identifiers. Async Handler machine code is generated
  through the existing verified native async MIR / LLVM / GuestAsyncV1
  state-machine stack.
- Added `ucell-schema/src/async_snapshot.rs`:
  `AsyncActorSnapshotContract` is a canonical portable bounded
  manifest with exact u128 Actor type ID, Schema version, qualified
  Handler, Handler message ID, ordered state fields and ordered
  message parameter kinds. It supports strict encode/decode and
  produces canonical `Record{1:U64(instance),2:Array(snapshot+args)}`
  START frames only after Schema materialization and typed message
  admission. A snapshot is owned data; it stores no Actor pointer.
- New CLI `actor-async-llvm-generate` and `-build` output
  `machine.ll`, native GuestAsyncV1 bridge and
  `actor-async-contract.bin`.
- Added `ucell_async_host::spawn_native_actor_snapshot_pinned`:
  manifest, exact CodeImage.schema and canonical state/message
  are validated before native resume; a Continuation ImagePin
  protects async frames through suspended effects, replies,
  timeouts and cancellation.
- Added `ReleaseManager::spawn_native_actor_snapshot`:
  obtains a Continuation-classified pin under the release mutex,
  verifies atomic `StateTicket` release_id/type/schema/revision
  against the PREPARED CodeImage, decodes original state bytes and
  launches via Host. Already-running old Actors may start old-code
  continuations after a new default release is activated, provided
  their old release remains prepared and unretired.
- **ARB signature provenance implemented:** `ReleaseManager::prepare`
  reads `metadata/actor-async-contract.bin` (resource kind 2)
  only from the Ed25519 VerifiedBundle, requires manifest-schema
  identity and a compatible native `ucell_guest_async_v1` export
  before publication, and retains exactly those signed bytes in
  Prepared. High-level spawn no longer accepts user-supplied
  loose metadata. A lower-level Host API still exists for callers
  that independently authenticate native release metadata.
- Added `ucellc-actor/src/hybrid_llvm.rs`: one source-only
  **Hybrid Actor** profile compiles >=1 synchronous LLVM Handler
  and exactly one LLVM async Handler, combines original canonical
  GuestV1 + async GuestAsyncV1 bridges, and links both native LLVM
  `actor.ll` + `machine.ll` objects into ONE cdylib CodeImage.
  The duplicate async-only reject_sync GuestV1 export is suppressed.
  Sync and async actor schemas and type IDs are checked for equality
  before generating the hybrid project.
- New CLI `actor-hybrid-llvm-generate` / `-build` outputs the
  combined ABI project and the signed-ARB-ready async contract.
  Updated examples/cer-llvm-async-actor with a synchronous state
  mutation Handler and a read-only asynchronous quote Handler.
- Source-only regressions cover state snapshot frame encoding,
  schema/type/version/Handler mismatch rejection, native Host
  admission, old release StateTicket matching, Ed25519 ARB metadata
  tamper rejection, and hybrid GuestV1/GuestAsyncV1 export identity.
- Updated docs/native-llvm-async-actor.md,
  docs/compiler-status.md and docs/implementation-status.md.
- OPEN: multiple async handlers under one hybrid guest,
  automatic ordinary Actor mailbox -> async dispatch, async state
  mutation via StateTicket/CAS at resumed mailbox turn, automated
  ARB packaging/manifest placement, general native Effect ABI,
  complete hot-code upgrade/rollback, parallel scheduler load
  integration, compiler and OS-native end-to-end validation.
- All changes in feature/runtime-s0 only. No new branch, merge,
  compiler invocation, test execution, CI, benchmarks or final
  production unload/security proof was performed. All claims
  refer to committed, UNVERIFIED source implementation.

## Multi-handler Hybrid Actor LLVM native routing (source milestone)

- Added `ucell-schema/src/async_directory.rs`:
  bounded `AsyncActorDirectory` admits 1–64 native async Handlers
  with distinct MethodIds and qualified names, EXACT same u128 Actor
  type ID and schema version, declaration-order state/argument kinds,
  canonical encoding/decoding and type-safe START-frame construction.
  The Hybrid START format extends the legacy owned frame with
  `Record[3]=U64(method_id)`; per-handler GuestAsyncV1 still uses
  the untagged two-field START after dispatch.
- Updated `ucell-async-host` and `ReleaseManager::prepare` to
  accept either legacy single-handler metadata OR a signed async
  directory from the verified ARB resource
  `metadata/actor-async-contract.bin`. Directory and all entries
  must validate against the original prepared signed CodeImage
  schema/type before publication or any native resume.
- Reworked `ucellc-actor/src/hybrid_llvm.rs` to compile one or
  more synchronous scalar LLVM Handlers and 1–64 distinct native
  LLVM async continuations into ONE CDylib CodeImage:
  * each child Guest source owns its own compiled frame ID, native
    step symbol, and private Rust GuestAsyncV1 bridge;
  * only one top-level GuestV1 export and one GuestAsyncV1 export
    are published; duplicate child exports are hidden in nested
    Rust modules;
  * START dispatch uses the signed MethodId and strips only the
    routing selector before per-Handler canonical frame admission;
  * REPLY/TIMEOUT dispatch uses EXACT `FRAME_ID` from suspended
    frame field 5, never a mutable function pointer, method guess or
    a newly activated release. Unknown/corrupt identities fail;
  * native LLVM core declarations are emitted once, with an
    independent LLVM step definition for each Handler in machine.ll;
  * the compiler rejects duplicate frame IDs and wrong shared
    schema/type identities.
- New `ReleaseManager::spawn_actor_async_message` explicitly
  accepts a VersionedActorRef and canonical Value message, atomically
  obtains the existing StateTicket, and launches the signed method
  on that Actor's PREPARED release with a Continuation pin.
  This is a nonblocking Host admission API, NOT yet a transparent
  replacement for synchronous `VersionedActorRef::send`.
- Updated examples/cer-llvm-async-actor to include sync Deposit,
  async Quote, and independent async Audit Handlers in one native
  signed CodeImage.
- New regression SOURCE covers canonical bounded method directory,
  MethodId conflicts, state/schema validation, hybrid multiple
  GuestAsyncV1 child isolation, exact single exported ABI table,
  unique per-handler frame dispatch, unknown/tampered state frame
  rejection and Host signed admission.
  Also generated internal tests in each Hybrid guest project for
  START selection, selector removal and FRAME_ID restart routing.
- No tests, compilation, CI, link, OS execution, sanitizer,
  native DLL/SO upgrade/unload or QPS benchmark has been run.
  Existing default branch and the single feature/runtime-s0
  development branch remain unchanged except for these commits.
- OPEN: automatic Actor mailbox async send routing, message-credit
  and effect cancellation quotas, async state changes with CAS
  mailbox commit, signed ARB packaging convenience commands, full
  async FRAME_ID/version compatibility and multi-version hot swap
  end-to-end native tests, OS compiler ABI verification and
  production performance acceptance.

## Mailbox-ordered async Actor routing and optimistic post-await state commit

- Extended `ucell_app::Inbound` with a new Snapshot mailbox command:
  `VersionedActorRef::submit_snapshot()` captures a
  `StateTicket` (original CodeImage ID, Actor type/schema,
  exact state bytes and revision) IN the serialized Actor mailbox
  turn, after all earlier synchronous messages. `SnapshotReceipt`
  exposes nonblocking `try_result` and Host-thread-only
  `wait(timeout)`.
- Extended `ucell_app::Inbound` with release-bound synchronous
  dispatch: `submit_release_bound(release_id,message)` checks
  the expected CodeImage ID INSIDE the same ProgramCell lock
  used for normal handler execution and migrations. Wrong-release
  messages fail explicitly instead of being reinterpreted as a
  different version's Handler. `BoundCallReceipt` exposes a
  nonblocking acknowledgment.
- Added `ucell-release/src/actor_router.rs` and the opt-in
  `ReleaseManager::route_actor_message`: classifies canonical
  MessageId only against a previously VERIFIED signed prepared
  method directory. Sync messages get a release-bound mailbox
  turn; Async messages enqueue a mailbox-ordered snapshot turn
  and return `PendingAsyncRoute`. Host pollers call
  `try_start` or `try_start_for_commit` once the queued
  snapshot resolves; migration to a different release before
  the snapshot is rejected. Mailbox admission failures return
  `RouteReject` with the ORIGINAL Value intact for retry.
- Added `AsyncSession::try_result()` to collect the finished
  native continuation outcome nonblockingly rather than blocking
  an Actor scheduler worker on its mpsc receiver.
- Added `ucell-release/src/actor_async_commit.rs`:
  `AsyncCommitSession::poll_with` decodes terminal native
  result into a canonical Value, runs a trusted Host mapper
  ONCE to create candidate Actor state, and submits the
  ORIGINAL StateTicket + candidate to the Actor mailbox CAS.
  On `CallError::Full`, candidate is retained for retry; no
  duplicate async effects or mapper invocation. Accepted
  mailbox CAS is observed through a nonblocking CommitReceipt,
  and the new committed revision is a terminal idempotent
  polling result.
- Added `ReleaseManager::spawn_actor_async_message_for_commit`:
  native START and delayed optimistic commit share the same
  immutable StateTicket; no post-await re-snapshot that could
  mislabel stale work as current. Original ProgramCell CAS
  requires release ID, Actor type/schema ID, state revision
  and exact previously serialized state to all match before
  applying the schema-materialized candidate. Hot-updated
  Actors cannot be overwritten by old await completion.
- Hardened signed ARB prepare: when both MessageCatalog and
  AsyncActorDirectory/legacy contract exist, all sync and
  async Handler IDs must be disjoint. Conflicting signed
  resources are rejected BEFORE loading the native library.
- Added source regression fixtures for mailbox snapshot
  ordering, release-bound sync refusal on migration, successful
  and stale async CAS, signed route lookup and invalid metadata,
  and sync/async Handler ID collision rejection.
- New detailed documentation:
  `docs/async-actor-mailbox-cas.md`; updated
  `docs/native-llvm-async-actor.md` and
  `docs/implementation-status.md`.
- OPEN: ordinary Actor send() default async dispatch, full
  network/wire ingress integration, persistent unique async
  instance allocation, per-Actor/global effect credits,
  compiler-generated .cer async state commit syntax, native
  multiversion upgrade resume tests, allocator/scheduler
  performance, final language/type safety and ABI closure.
- SOURCE ONLY: no compilation, tests, CI, native DLL/SO
  execution, hot-upgrade stress or benchmarks were run. All
  commits in existing feature/runtime-s0; main untouched.

## Durable Actor Async IDs, admission quotas and native terminal fencing

- Added `crates/ucell-release/src/async_admission.rs`:
  one shared `AsyncAdmission` ledger uses atomic Mutex-protected
  global and per-(ActorId slot+generation) active counts. It
  reserves quota BEFORE the Actor mailbox snapshot turn, so pending
  routes count toward Host overload protection. Default limits
  in ReleaseManager are 1024 total, 32 per Actor; live
  `set_actor_async_limits` updates do not invalidate running work.
  `AdmissionStats` reports active permits and next ID.
- Each admitted native continuation receives a distinct nonzero
  `u32` instance ID; its await request ID combines this with its
  per-machine 32-bit ordinal. No wrap/recycle on cancellation,
  same-slot new generation, hot upgrade or failed start.
- ReleaseManager now opens a PRIVATE, separate
  `actor-async-instances.counterlog` alongside the signed release
  journal. Allocating a new batch reserves at most 4096 IDs using
  `CounterJournal::advance` (durable sync) BEFORE any member ID
  is published. Restart recovers the recorded high water and
  skips the remaining reserved range. Any journal error fails
  admission closed. This is not safe for multi-process shared
  filesystems, whole-disk rollback, or cluster identity
  without an external epoch/fence.
- `PendingAsyncRoute` owns a quota permit from Host ingress
  through mailbox snapshot admission. Full global/Actor capacity
  rejects admission with the original canonical Value intact.
  Abandoning or `cancel_pending()` on an unstarted route
  immediately refunds the permit but never recycles its ID.
- The preferred `try_start_allocated` /
  `try_start_for_commit_allocated` methods consume the permit
  and attach it to the AsyncHost's native effect closure.
  The callback remains owned by the continuation Actor through
  actual final cleanup, including in-flight offloaded callbacks.
  Caller result-receiver Drop alone does not release the quota
  early or allow CodeImage unload while native code still runs.
  The older manual-ID route methods now require exact equality
  with the allocated reservation.
- AsyncHost gained opt-in `AsyncSession::cancel_when_dropped`.
  Signed routed sessions use it to request cancellation if the
  owner disappears. A queued cancel is best effort and is NOT
  proof of external effect rollback or continuation termination.
  Standalone legacy sessions preserve explicit-cancel behavior.
- Added quota-safe direct compatibility helpers:
  `spawn_actor_async_message_allocated` and
  `spawn_actor_async_message_for_commit_allocated`. The
  ordinary mailbox-ordered routing path remains preferred.
  Low-level legacy manual-ID APIs still bypass this pool and
  require their own quota/identity guarantees.
- Regression SOURCE now includes concurrent 128-instance
  reservation with unique IDs, Actor/global backpressure,
  quota reset on release/drop, dynamic limit shrink, durable
  journal recovery skipping crashed block, unstarted-route
  cancellation and attempts to start using a stale ID.
- Technical docs: `docs/async-instance-quota.md`,
  `docs/async-actor-mailbox-cas.md` and
  `docs/implementation-status.md`.
- OPEN: in-flight effects per Actor, active deadline enforcement,
  parent Actor exit-triggered cancellation, fully signed durable
  restoration and multi-node epoch fencing, automatic send() Async
  dispatch, compiler-generated state-CAS syntax, complete native
  code hot-swap/LLVM ABI tests, native network QPS acceptance.
- All changes on feature/runtime-s0 only; no new branch or main
  merge. User-requested source-first mode retained: no build,
  compilation, test execution, CI, sanitizer or benchmark.

## Bounded native Async Actor Effect execution and deadline fencing (source only)

- Added `ucell-release/src/effect_admission.rs`: one bounded
  `EffectAdmission` ledger for queued AND running Host callbacks,
  separate from native continuation admission. Default per-process
  caps are 4096 callbacks globally, 64 per ActorId. Nonzero live
  limits, active Actor/callback counts and quota/queue/panic/deadline
  rejection counters are exposed from ReleaseManager.
- New `PendingAsyncRoute::try_start_offloaded` and
  `try_start_for_commit_offloaded` take a caller-managed bounded
  `EffectHandle`. The Actor scheduler only tries bounded queue
  admission; blocking external callbacks run in worker threads.
  Queue Full/Closed, Effect quota exhausted, or callback panic
  requests continuation cancellation; blocking I/O is NEVER run
  inline as a scheduler fallback.
- Added timed versions `try_start_offloaded_timed` and
  `try_start_for_commit_offloaded_timed` accepting a shared
  `TimerService` and deadline. Timer is scheduled at await Effect
  ADMISSION rather than worker dequeue. Worker checks both the
  absolute Instant deadline and timer's expired AtomicBool before
  executing the external callback, refusing queued work that
  timed out before pickup. Timer scheduling failure fails closed;
  worker pool rejection cancels the newly reserved timer slot.
  Every timeout carries the exact await request_id; Frame filters
  stale/duplicate events. Active blocking OS calls require their
  own provider/socket deadline and cancellation.
- CodeImage lifetime hardening: offloaded Effect wrappers now
  obtain an INDEPENDENT RetainReason::Callback pin from the
  original signed release after the mailbox StateTicket resolves.
  That pin is captured inside the bounded worker callback and
  remains available if the continuation times out or is cancelled
  before the external callback's native drop glue finishes.
  A newly activated CodeImage is never substituted for that pin.
- `VersionedActorRef::is_closed` exposes Actor mailbox termination
  status without a blocking Actor turn. Before running an offloaded
  callback, the worker checks its original Actor incarnation:
  already-closed parents cause cancellation instead of starting
  unnecessary external I/O.
- `AsyncSession::cancel_when_dropped` still tries cooperative
  Cancel first. On a full/stopped continuation mailbox it closes
  that PRIVATE continuation actor directly rather than ignoring
  an undeliverable cancellation. In-flight workers still retain
  their own callback CodeImage pins and credits until termination.
- Fixed durable Actor instance reservation block from 4096 to
  **65536** IDs to let the entire finite u32 namespace fit within
  the CounterJournal's bounded 8 MB record log. Restart still
  skips an unconsumed reserved block, never recycles an old ID.
- New regression SOURCE for global/Actor Effect caps under parallel
  reservations, safe dynamic quota shrink and credit refund
  after blocking worker completion; parent Actor closure check
  fixture added to ucell-app. Existing timer/executor tests remain.
- New `docs/async-effect-execution.md`; updated instance quota,
  mailbox CAS and implementation-status documents.
- REMAINING: default ordinary Actor send() routing; callback
  completion-aware timer cancellation instead of stale timers;
  OS-level cancellable I/O and effect outstanding (not just
  worker-callback) credits; automatic parent Actor exit event
  supervisor rather than only worker-start checks; multi-node
  epoch fencing; native CodeImage hot-unload and full acceptance.
- User-selected source-only phase: NO compiler invocation,
  Cargo build, test execution, CI, benchmark, sanitizer, or
  production deployment performed. All commits remain on
  feature/runtime-s0; main is untouched.

## Detachable parent Actor exit links and request-scoped timer cleanup — source only

- `ucell-runtime/src/lib.rs`: introduced bounded, detachable
  `ActorExitWatch<M>` for one-shot Actor exit callbacks alongside
  existing channel watchers. The Runtime invokes callbacks ONLY
  after Actor mailbox draining, handler return and quiescent
  exit publication, entirely outside mailbox/handler locks.
  `ActorExitWatch` unregisters on Drop so long-lived parents
  cannot accumulate child-completion listeners. Registration
  against an already-exited Actor invokes the callback at once.
  Rejected callback/drop glue is destroyed outside mailbox locks;
  the callback is panic-contained. Global MAX_EXIT_WATCHERS
  applies to channel watchers and callback subscribers together.
- `ucell-app::VersionedActorRef::watch_exit_callback`: exposes an
  erased, detachable watcher handle without making private
  `Inbound/Envelope` types part of the public Actor API.
- `ucell-async-host`: every continuation now owns a shared
  `SessionControls` record with a terminal flag, per-request
  tracked TimerId registry, and detachable parent exit handles.
  Registry holds WEAK TimerService references to prevent
  callback/timer ownership cycles. `ReplyPort::reply` cancels
  the specific request TimerId AFTER accepted mailbox admission.
  Timers racing with replies still carry the original request_id
  and are rejected as stale by the Frame.
- Child terminal cleanup sets the terminal flag BEFORE removing
  timers and parent subscriptions. A late watcher registration
  checks the terminal flag and drops the subscription immediately,
  closing the fast-completion/late-registration window. Each
  private continuation ALSO registers a quiescent exit hook to
  clean controls when its own mailbox is forcibly closed after
  Cancel admission fails. A queued Cancel is not misreported as
  terminal: links remain until actual child termination.
- `ucell-release::actor_router::link_parent_exit`: installs an
  Actor-exit callback which holds only a WEAK child ActorRef,
  sends Cancel nonblocking on parent exit and closes the
  private continuation if its mailbox cannot accept Cancel.
  Both signed mailbox-routed AsyncSessions and the quota-safe
  direct-start compatibility APIs now use this link; it is
  removed automatically as the child terminates.
- `ucell-release::EffectAdmission`: timed worker offload now
  uses `ReplyPort::schedule_tracked_timeout`. A successfully
  admitted Reply cancels its corresponding timer immediately;
  rejected worker admission cancels the timer as well, and
  every child terminal/forced close cancels outstanding timers.
  A worker still refuses effects whose admission-time deadline
  passed before dequeue; actual running OS I/O requires
  explicit provider-specific cancellation/deadline.
- Regression TEST SOURCE covers detachable callbacks under
  repeated registration, rejected callback Drop outside
  mailbox locks, parent exit after child has awaited, parent
  already exited before linking, late watch after fast
  completion, early timer cancellation after reply, and forced
  child Actor close timer+subscription cleanup.
- Docs: docs/async-effect-execution.md,
  docs/async-actor-mailbox-cas.md and implementation status.
- OPEN: OS cancel/abort of already executing external I/O,
  provider-level request in-flight quota accounting, Actor
  send()/wire automatic async route, fully durable multi-node
  supervision and .cer compiler-generated post-await CAS;
  all compiler/native ABI/hot-unload and race stress acceptance.
- Source-only milestone, no compilation, tests, CI, performance
  measurements, sanitizer or executed native unload proof.
  Only existing feature/runtime-s0 development branch changed.

## Unified signed Actor send / Wire ingress / bounded route pump (source-only)

- Added `ReleaseManager::bind_actor(&VersionedActorRef)` and
  `RoutedActorRef::send(Value)`: one explicit Host-facing
  `send` API automatically classifies signed GuestV1 synchronous
  vs GuestAsyncV1 asynchronous Handler IDs, preserving the
  original bounded mailbox, StateTicket and release fences.
  Legacy `VersionedActorRef::send` remains compatible and
  synchronous; no silent background worker or auto session leak.
- Added `RoutedActorRef::send_wire(WireEnvelope)` and
  `ReleaseManager::route_actor_wire`: validated client Wire
  arguments are normalized by `WireRegistry::adapt_to_guest`
  against the Actor's exact schema/type. Routing then checks
  the SAME original release ID again before enqueueing:
  a concurrent migration during argument conversion refuses
  admission instead of misrouting a transformed old message
  to a new release. `RoutedWireMessage` includes the original
  128-bit request_id, Handler ID and client schema version.
  `WireRouteReject` preserves the original envelope.
- Added `RoutedActorRef::send_packet(Vec<u8>)`: canonical wire
  decoder validates format, frame bounds and SHA256 integrity
  before signed routing. `WirePacketReject` retains the EXACT
  inbound bytes on checksum/version/schema/mailbox failures;
  it does NOT confer authentication or anti-replay protection.
- New `ucell-release/src/actor_route_pump.rs`:
  `ActorRoutePump` is a bounded Host-owned, explicitly-polled
  ingress adapter. It holds synchronous mailbox receipts,
  pending async snapshot tickets and active AsyncSession owners
  under one in-flight capacity. `poll(max_steps)` visits
  at most the specified number of entries round-robin without
  waiting on a pending Effect, and emits typed `RouteCompletion`
  events with original request_id/handler/client schema metadata.
  It uses the existing bounded EffectHandle, shared TimerService,
  admission-time deadlines and original CodeImage Callback pins.
  Caller Drop of pump triggers existing routed session
  cancel-on-drop behavior rather than orphaning native tasks.
- Fixed `ReplyPort::schedule_tracked_timeout` registration race:
  `ReplyPort::reply` publishes its accepted request ID before
  registry cancellation. If the timer is scheduled after a
  same-ID response was already admitted or the continuation
  went terminal, the registrar cancels the newly scheduled
  timer OUTSIDE the control mutex instead of leaving a
  stale timer occupying capacity. Original request-id Frame
  validation remains authoritative.
- Regression source fixtures for exactly preserved Wire envelopes
  and rejected raw packet bytes, checksum corruption, signed
  sync/async dispatch, correlation ID retention, bounded pump
  backpressure, round-robin sync completion, no-NativeCode
  async start rejection and admission-permit refund. New timer
  race source test covers reply-before-timer registration.
- Technical guide `docs/unified-actor-send.md`; updated
  `docs/async-actor-mailbox-cas.md`,
  `docs/async-effect-execution.md` and
  `docs/implementation-status.md`.
- OPEN: transport-specific response encoding and authentication,
  automatic `VersionedActorRef::send` redirection (deliberately
  not changed), production Host event-loop wiring, durable
  deduplicated external effects, .cer post-await state update
  compilation, OS-I/O cancel/close, all Rust/LLVM/ABI/hot-upgrade
  execution testing, memory and network performance acceptance.
- As requested, no compilation, tests, CI, benchmark or new
  branch was performed; only existing feature/runtime-s0
  was updated and main remained unchanged.

## Canonical Actor WireResponse + bounded durable request/replay ingress (source milestone)

- Added `ucell-wire/src/response.rs`: separate `UCELRESP` V1
  reply format with version/flags, exact Actor u128 type identity,
  Handler ID, client schema version, original 128-bit request ID,
  stable public status, bounded canonical result Value and SHA-256
  checksum. Non-OK packets MUST have Value::Null to prevent leaking
  internal Guest/Host error strings. Unknown statuses/flags,
  invalid metadata, checksum failures, truncation, noncanonical
  values and oversized payloads are rejected. SHA256 is NOT client
  authentication, authorization or replay protection.
- Extended `RoutedWireMessage` and `RouteCompletion` to retain
  Actor type identity. `RouteCompletion::into_wire_response`
  exposes a finite public failure taxonomy without native/Host
  diagnostic strings. `ActorRoutePump::poll_frames(max_steps)`
  emits correlated canonical WireResponse bytes. Success results
  exceeding a valid wire frame receive a compact Internal error
  frame with their original request ID rather than no reply.
- Added in-flight `request_id` dedup inside bounded
  `ActorRoutePump`, including canonical packet sender path.
  It rejects duplicate IDs before Actor mailbox admission and
  frees keys at terminal completion. This protection lasts ONLY
  while that pump holds the request, not across process restart.
  Errors preserve the exact original WireEnvelope or raw bytes.
- Added `ucell-release/src/durable_wire_gate.rs`:
  an opt-in typed adapter over the EXISTING fsync-backed
  `ucell-inbox::DurableInbox`. Requests are bound to authenticated
  stable ActorKey (durable_id+incarnation), exact signed release,
  SHA-256 canonical Wire fingerprint and original 128-bit request
  ID. The journal persists typed canonical Value metadata,
  not pointers or native handles. Returned intent tokens own the
  same Arc<DurableInbox> so they cannot accidentally commit to
  another journal. Successful responses are wrapped as canonical
  Value::Bytes and fsync-backed before the Host may replay them.
- Enforced the explicit durable sequence:
    New/Prepared -> fsync IntentLogged -> Actor/Effect dispatch ->
    fsync Committed reply -> client send.
  On repeated admission, previously Committed requests return
  the identical reply bytes without reexecution; IntentLogged
  returns Uncertain and MUST NOT automatically rerun external I/O.
  Prepared after restart may be advanced to IntentLogged since
  no dispatch marker has yet been saved. Key, release or request
  fingerprint conflicts are rejected. This is NOT an atomic
  transaction with external databases/providers.
- Added `ucell-release/src/durable_route_pump.rs`:
  optional `DurableActorRoutePump` couples the fsync gate to the
  existing bounded route pump. Capacity checks, exact original
  signed PREPARED CodeImage/type/schema admission, and typed
  WireRegistry request adaptation are performed BEFORE any
  journal fsync. Unregistered/incompatible packet types cannot
  poison the durable uncertainty log. For accepted new requests,
  fsync IntentLogged
  always precedes Actor mailbox admission. A later mailbox
  rejection is conservatively Uncertain, not silently retried.
  Only a known successful Actor outcome can be completed in the
  journal and returned as a confirmed response; failed/ambiguous
  external effects remain for explicit reconciliation.
- Test SOURCE covers exact u128 response correlation, checksum
  errors, unknown status/flags, no internal error-text leaks,
  oversized-result fallback, in-flight duplicate rejection,
  successful bounded sync completion, journal crash/reopen
  Committed replay, Prepared vs Uncertain recovery, Handler/schema/
  release mismatches, and bounded durable pump replay with no
  second Actor dispatch. Tests were NOT executed.
- Docs: `docs/durable-wire-ingress.md`,
  `docs/unified-actor-send.md` and implementation status updated.
- OPEN: real transport-specific response writing and auth;
  durable journal compaction/rotation, multi-node stable Actor
  ownership fencing, provider idempotency and reconciliation,
  OS-level I/O cancellation, first-class .cer post-await CAS
  compilation, complete Rust/LLVM native ABI and DSO unload
  validation, benchmark/QPS acceptance.
- Original feature/runtime-s0 only; no build, tests, CI,
  sanitizer, live native execution, new branch or main merge.


## Durable Wire recovery and reconciliation follow-up (source-only)

- On the EXISTING `feature/runtime-s0` branch, expanded
  `ucell-release/src/durable_wire_gate.rs` with
  `lookup_existing`: read-only, complete request fingerprint/frame
  comparison and validated committed response identity; returns
  Prepared / Uncertain / Committed with originating release ID.
- `DurableActorRoutePump::send_wire/send_packet` can replay a verified
  committed response despite a saturated execution pump or a retired
  native CodeImage, and can return Uncertain without re-dispatch.
  Unknown/Prepared work still needs execution capacity and signed
  current-release/schema preflight BEFORE any irreversible fsync.
- New `reconcile_with` requires Host-verifiable external effect
  evidence for the exact stable ActorKey, request fingerprint,
  originating release and positive response. After successful
  verification it uses the same append+fsync Committed transition.
  The bounded wrapper refuses reconciliation while the matching
  request is active; no timeout/failed network call is considered
  evidence of non-execution. Verification is explicitly Host policy.
- Added test SOURCE for lookup phases, conflicting replay, journal
  reopening + verifier rejection/acceptance, in-flight capacity-
  independent replay and packet replay. None of the test code has
  been executed. Original source branch only; main/CI unchanged.
- Added `DurableInbox::pending_reconciliation_page` and forwarding
  Host gate/pump APIs: stable request-ID cursor, actor-scoped and
  bounded to 512 returned contexts per scan; only selected frames
  are cloned. No snapshot-isolation or constant-time indexing claim.
- Still OPEN: complete transport response writer and auth, external
  idempotency integration and proof signatures, retained journal
  rotation/compaction with independent antirollback floor, .cer
  post-await transactional codegen, production OS I/O cancellation,
  all final Rust/LLVM/ABI/hot-unload and concurrency acceptance gates.


## Canonical UCELRESP over bounded Mio same-connection transport (source only)

- Added `WireReplyPort::send_canonical_packet` and `send_canonical`
  to the existing network reply capability. Before enqueueing the
  original durable UCELRESP bytes, the Host verifies SHA256 and
  Actor type/schema/Handler/request correlation against the original
  socket capability, without replacing or re-encoding committed bytes.
- Unified legacy and canonical one-shot reply-port reservation with
  shared bounded `ReadHandle::send` admission and write receipt.
  Accepted means queued to the reactor, not delivered to the client.
- Added `CanonicalReplyDecoder` for 4-byte-length-framed UCELRESP,
  split/coalesced TCP reads, size bounds and terminal frame poisoning.
  UCELRPLY remains supported as a separate legacy wire profile.
- Source fixtures added, but no compile/test/actual socket execution
  has been performed. Full transport integration with the durable
  request pump, client authentication, TLS and disconnect/failure
  ownership policy remains OPEN. Windows IOCP/Linux epoll runtime
  conformance and hot-reload safety likewise unverified.


## Host-owned durable TCP bridge source checkpoint

- Added `ucell-release/src/durable_tcp_bridge.rs` and a release->net
  dependency without changing `main` or introducing a new branch.
- `DurableTcpBridge` accepts authenticated Host-supplied `RoutedWire`
  and preserves exactly one same-connection reply port for each Actor
  route pump admitted request; no unbounded connection reply map.
- Existing fsync-completed or replayed UCELRESP packets are sent
  through the bounded Mio writer, with their original unmodified
  bytes, and no second native Guest/Effect dispatch.
- Failed TCP queue admission returns the exact packet and original
  reply capability for transport-only retries. Successful queue
  admission does NOT imply the remote peer got the bytes.
- Explicit poll(max_steps), no background worker; in-flight and
  uncertain reconciliation fences remain enforced. Client auth,
  automatic WireServer orchestration, TLS, lifecycle teardown and
  compiled integration tests still OPEN.
- All changes are source-only and unverified. No cargo build, tests,
  CI, runtime smoke, performance benchmark, Windows/Linux acceptance
  or merge was performed in this development interval.


## Host-integrated durable TCP service and canonical ingress optimization (source-only)

- Same development branch `feature/runtime-s0`, no `main` changes.
- New `ucell-net::RoutedWireInbox` with bounded count+wire bytes,
  FIFO ownership and a coalesced retry wakeup. `WireIngress` now
  supports a direct `Sink::RoutedInbox` which does no disk/network
  sync or Guest execution within an Actor read event.
- New `ActorWireServer::bind_routed_inbox` registers the route and
  retry worker BEFORE activating the TCP listener; shutdown seals
  and drains pending unjournaled Host messages. Permanently oversized
  packets are refused, rather than stalling read credits forever.
- New `ucell-release::DurableTcpService` wraps the real TCP listener,
  bounded Host inbox, signed durable Actor pump and original TCP
  response ports. Its Host-controlled `poll(max_completions,
  max_admissions)` processes completions first and then FIFO admission;
  one extra pre-dispatch Full request may be held for retry. Original
  rejected envelope and port are retained on non-capacity errors.
- Fixed `DurableTcpBridge::admit` request-ID duplicate shortcut:
  same-ID incoming requests ALWAYS hit the durable fingerprint
  check, so conflicting payloads cannot masquerade as an ordinary
  uncertain retry while the original request is in flight.
- `ucell_wire::decode` rejects noncanonical signed-checksum wire
  representations. `WireDecoder::feed_sized` returns the already
  verified incoming wire length; ingress and Host byte accounting
  reuse that length, avoiding repeated large-payload encoding/hashing
  under backpressure. Original `WireDecoder::feed` remains compatible.
- Added SOURCE fixtures for real TCP Host FIFO/backpressure and
  loopback Actor dispatch -> fsync -> canonical UCELRESP -> another
  connection's identical request replay, with one Guest execution.
- ALL additions remain UNCOMPILED and UNTESTED. No CI, benchmarks,
  Windows/Linux I/O runs, sanitizers, fuzzers or runtime hot-update
  torture were executed, and none of the G0-G9 / S0 gates is claimed.
- OPEN: TLS/mTLS and principal-to-stable-ActorKey authentication,
  full production daemon polling, portable I/O callback teardown,
  durable journal compaction/rotation with secure rollback floors,
  actual external provider idempotency integration, `.cer` ownership
  and post-await codegen, protected multi-node owner fencing, all
  source compile repairs and cross-platform conformance/performance.


## Journal poisoning and Host TCP observability (source-only)

- Introduced `DurableInbox::checked_find` for authoritative replay
  inspection: returns `Error::Poisoned` after any failed write/sync
  instead of allowing cached committed records to be sent as trusted.
  Updated `DurableWireGate::lookup_existing/reconcile_with` to fail
  closed when the original journal is poisoned. Legacy `find` is
  explicitly inspection-only and may not authorize effect dispatch.
- Added fault-injection test SOURCE for poisoned cached-commit lookup;
  test not executed.
- `DurableTcpStats` now tracks admitted, replayed, uncertain,
  rejected, capacity deferral attempts, committed results and
  outbound write-retry outcomes for Host diagnostics. The bridge
  still does not count confirmed client deliveries.
- Optimized WireDecoder so both the legacy and new sized API return
  only one output vector allocation (generic monomorphized builder).
- Uncompiled / untested by explicit source-first policy; remain on
  feature/runtime-s0. Full integration, rollback, hot-unload and
  performance gates remain OPEN.


## Offline durable journal full-state checkpoint (source-only, not verified)

- Added `crates/ucell-inbox/src/checkpoint.rs`: canonical sorted
  `UCELSNAP` v1 carrying all ActorKey/RequestKey fingerprints, signed
  release IDs, Prepared / IntentLogged / Committed phases, full request
  frames, and exact committed response bytes. The independently anchored
  original chain sequence/tip are bound to the new checkpoint digest;
  ordinary UCELINBX append transitions continue afterward without
  resetting the sequence. A checkpoint cannot silently authorize a
  duplicate external Effect after restart.
- `DurableInbox::export_checkpoint` first validates size and state,
  seals the original writer, fsyncs, writes a new exclusive path and
  leaves the original journal intact. Unresolved effects block the
  safe default export; `export_checkpoint_preserving_uncertain`
  requires explicit Host quiescence and keeps those effects uncertain.
- `open_checkpoint` REQUIRES externally protected CheckpointAnchor.
  `open_checkpoint_with_floor` rejects tail rollback below an
  independently advanced sequence; `open_checkpoint_with_verified_head`
  checks a separately protected exact final hash-chain tip and
  sequence. Unanchored checkpoint opens are rejected, and a missing
  checkpoint path is never created as an empty replacement.
- Added SOURCE tests for phase survival, replay, sequence continuity,
  original-file retention, sealed writer safety, tamper detection,
  existing destination refusal, wrong anchors, and strict chain-head
  checks. Nothing has been compiled or executed.
- Operator runbook: `docs/durable-inbox-maintenance.md`. OPEN:
  actual external owner/epoch fencing and trust-store integration,
  multi-segment automatic online rollover, retention/tombstone policy,
  Windows/Linux power-loss validation and all S0/G0-G9 acceptance.


## Read-only checkpoint preflight (source-only)

- Added allocation-free `checkpoint::estimated_size` and
  `DurableInbox::maintenance_status` with phase counts,
  original bytes, projected full-state checkpoint bytes,
  journal sequence and sealed/poisoned indicators.
- Source test compares projected and exported exact byte sizes for
  Prepared/IntentLogged/Committed mixed requests. No execution.
- This is a maintenance tool, not a license to evict unique request
  IDs or claim online hot rotation. All final gates remain OPEN.


## .cer v0.1 syntax baseline + scalar match compilation (source-only)

- Authoritative direction remains v2.2 language plan, with new scoped
  syntax/acceptance artifact `docs/cer-language-spec-v0.1.md`. This
  documents the parser's actual executable subset separately from
  future enum/struct, Result/?, Actor send/call and hot-upgrade syntax.
- `ucellc-parser`: dotted Unicode `module game.world.player;`
  declarations; `Statement::Match` with bool, i64-range literal and
  wildcard pattern arms with scoped block bodies; retained nonzero
  `@state_version(N)` for Actor; rejects duplicate/unknown top-level
  attributes and attributes applied to functions.
- `ucellc-hir`: pattern type/exhaustiveness and unreachable/duplicate
  coverage, stable nonzero/unique numeric state-field and handler IDs,
  upgrade edge 0 < from < to and `to <= state_version` when provided.
- `ucellc-effects` and `ucellc-ownership`: scan all match branches
  for illegal await/external migration effects; conservative move-state
  join across branches rather than dropping analysis.
- `ucellc-mir`: lower match statements into typed equality/branch CFG;
  enforce exhaustive bool or fallback integer match even when HIR was
  skipped; handle native Actor state field rewriting recursively;
  explicit trap on an unreachable final comparison edge.
- `ucellc-llvm` source fixtures cover i1/i64 comparison and branch
  generation. Additional parser/HIR/ownership/effects/MIR fixtures
  added; zero tests/builds/CI were executed.
- OPEN: match expression results, enum/struct declarations, ADT guard
  and destructuring, full `let mut` contract, async/await and post-await
  transactional state codegen, full Actor API grammar, stable field/handler
  schema ABI, compiler error locations and full S0/S1/S2 gates.


## Restored development priority: online segments -> owner epoch -> .cer Actor/async (source-only)

- User explicitly corrected a priority drift to standalone .cer syntax.
  Resume the committed original sequence without switching main branch:
  online journal rotation, independent owner fencing, then Actor/async
  continuation and transactional post-await semantics.
- `ucell-inbox::owner_fence`: `OwnerEpoch`, `OwnerEpochAuthority`,
  `OwnerFence` bind a durable Actor to an independently verified owner
  epoch/nonzero token. On each prepare, intent, completion and
  authoritative replay, the journal checks its owner while holding
  the journal mutex. Revocation permanently seals the instance; a
  new owner must reopen under an external authority.
- `ucell-inbox::DurableInbox::rotate_online` retains ALL dedup phases
  and response bytes; encodes a new immutable checkpoint, fsyncs,
  publishes its path/anchor under caller-provided CAS, then swaps the
  same Arc-owned OS file/hash head with no fallible operation after
  publication. Writes/replay are blocked only while holding the mutex;
  old segments are not deleted. An ambiguous publication error
  poisons the current instance to prevent unsafe old-path writes.
- `ucell-inbox::segmented`: `SegmentAuthority` and `ActiveSegment`
  define external generation/path/anchor/floor selection. Managed
  rollover verifies the currently selected path, owner and next
  generation; `open_latest_from_authority` uses the external record
  instead of filesystem guessing. Optional exact final head requires
  independent tail-head publication after later transitions.
- SOURCE tests cover existing Arc replay/late completion through
  rollover, uncertain request retention, original file preservation,
  revoked owner rejecting admission/replay, ambiguous external CAS
  poisoning, managed successor activation and authority-selected
  crash recovery. No code was compiled/run.
- `ucellc-continuation` now includes match arms in nested await
  rejection and source frame-plan fingerprints. `ucellc-async-mir`
  lowers finite match to typed bounded Conditional trees, including
  resumed post-await scalar assignments. `ucellc-native-async` limits
  these additions to verified direct Rust/LLVM backends and keeps
  the legacy interpreter fail-closed. The Actor snapshot rewriter
  recursively validates match branch reads and refuses state writes.
- Read `docs/durable-inbox-online-rotation.md` for crash windows,
  independent provider fencing, limit of 64MiB snapshots, Windows
  durability gap, and actual external authority prerequisites.
- STILL OPEN: production linearizable CAS/lease implementation,
  provider-side epoch enforcement, continuous high-watermark/head
  publication, automatic bounded segment retention, real power-loss
  conformance, near-zero-pause rollover, .cer post-await StateTicket
  transactional mutation, ownership/async codegen acceptance and
  cross-target compilation. All S0-G9 gates remain UNVERIFIED.


## Provider owner-epoch propagation (source-only follow-up)

- Exposed `owner_epoch()` from DurableInbox, DurableWireGate,
  DispatchedWireIntent and DurableActorRoutePump so Host-native Effect
  adapters can forward the independent owner epoch to external providers.
- This accessor alone does NOT verify a live lease and does NOT enforce
  provider-side fencing. Any actual SQL/payment/queue commit must check
  the epoch atomically in that system; full external provider adapters,
  continuous exact head anchors and distributed leader CAS are OPEN.
- Development stayed on feature/runtime-s0; no compilation, tests,
  CI or benchmark were executed. Continue planned transactional
  .cer Actor state updates after await and complete rollover acceptance.


## Online segment recovery + signed .cer post-await Actor StateTicket CAS (source-only)

- Same branch `feature/runtime-s0`, main untouched, zero builds/tests/CI as requested.
- `ucell-inbox`: `open_latest_from_authority` re-reads the FULL
  externally selected ActiveSegment record AFTER disk parse/OS file
  lock; if generation/path/owner/anchor/floor changed in the interim,
  it refuses to serve work. Supports externally fenced first-gen
  `UCELINBX` genesis (explicit all-zero checkpoint marker ONLY at
  generation 1) with external monotonic floor and optional exact tip.
  Missing authority-selected paths NEVER auto-create empty logs.
  Source tests cover both genesis recovery and same-epoch race.
- `ucell-schema::async_state_patch`: bounded canonical
  `AsyncStatePatchPlan` (signed metadata) maps native final scalar
  result / typed constants into unique stable field-ID Set/Add/Sub
  operations. Checked arithmetic, strict schema/handler identity
  and schema.materialize produce a COMPLETE candidate state from
  the ORIGINAL snapshot without touching the live Actor.
- `ucellc-native-async::actor_post_await`: deliberately limited
  compiler lowering for TOP-LEVEL contiguous state.field = / += / -=
  writes immediately before `return result` and strictly after a
  top-level await. Strips these writes from native LLVM continuation;
  rejects nested state writes, mid-handler writes, unknown fields,
  duplicate patches, mismatched scalar types and nonresult RHS.
- `ucellc-native-async::actor_llvm`: exports canonical patch bytes
  alongside existing signed Actor async snapshot contract. CLI
  `actor-async-llvm-generate` emits `actor-async-patch.bin` to be
  bundled as signed `metadata/actor-async-patch.bin`; generated
  loose sidecars are never authorized at runtime.
- `ucell-release::prepare` reads patch ONLY from Ed25519 verified
  bundle and validates Actor schema/async contract + message ID
  before any native image loading. `signed_async_state_patch` and
  `poll_actor_async_patch` obtain original signed CodeImage plan.
  `AsyncCommitSession` now retains the original handler_id in
  direct, allocated AND mailbox-ordered PendingAsyncRoute start paths,
  refusing cross-handler signed patch reuse. `poll_with_patch`
  produces a candidate via original StateTicket and delegates the
  only real mutation to the existing Actor mailbox CAS; stale
  message/hot migration means StateConflict, no Effect reexecution.
- SOURCE unit fixtures cover parse/extraction, rejected unsafe
  post-await writes, signed metadata linkage/handler mismatch,
  canonical patch roundtrip/overflow/duplicate fields, stale ticket,
  authority first-gen recovery and directory generation races.
  NO test was executed and no successful build is claimed.
- OPEN: signed packager automatic inclusion and signed multi-handler
  patch directory, hybrid LLVM Actor patch support, nested/CFG async
  transaction generation, mailbox-ordered-only production Host API,
  external CAS/lease provider, provider-side epoch rejection, tail
  high-watermark publication, Windows/Linux crash/power-loss acceptance,
  automatic segment retention and full S0/S1/gates.


## PostgreSQL linearizable Actor authority + per-write journal head (SOURCE ONLY)

- Branch `feature/runtime-s0` is still the only development branch.
  Continue durable journal and Actor/async priority; do NOT switch to
  standalone .cer syntax cleanup ahead of outstanding safety gates.
- New `SegmentAuthority::publish_head(owner,generation,expected,updated)`
  contract: exact head and rollback floor must advance through one
  external durable compare-and-swap for EACH locally fsynced inbox
  transition BEFORE acknowledgement. A failed/ambiguous remote CAS
  poisons the process-local writer (local unacknowledged tail may
  remain and needs authoritative reconciliation).
- `DurableInbox::with_segment_authority` pins same Actor owner,
  exact active segment path, generation and head. Every prepare,
  dispatch intent, complete and checked replay re-verifies active
  segment identity AND independently held lease. A newer generation
  under the SAME epoch seals an obsolete writer. Offline/manual
  legacy APIs remain weaker and must NOT be advertised as strongly
  fenced. `rotate_online_managed` uses an exact successor checkpoint
  head and updates local generation; manual rotate is forbidden when
  a managed segment authority has been bound.
- Concrete new crate `crates/ucell-postgres-authority`:
  `schema.sql` uses binary u64/u128 identifiers and chain counters;
  `PgAuthority` has external row-locked lease claim, renewal, release,
  current generation selector, journal exact-head CAS and rotation
  CAS. `bootstrap` exclusively inspects an EXISTING original journal
  and verifies exact original head before first ledger registration;
  it never creates a new empty file. Lease expiries rely on PostgreSQL
  server clock; caller supplies a CSPRNG nonzero u128 token.
- `PgAuthority::with_fenced_sql` holds owner-row lock in the SAME
  database transaction as application SQL and rechecks lease before
  commit. This is NOT generic network/payment/other-DB effect
  fencing; those providers still require independent enforcement.
- Source tests: stale same-epoch generation, failed attestation never
  returns success, managed rollover with continuous externally
  advancing head/floor, strict genesis inspection, opt-in real
  PostgreSQL lease/CAS/SQL-effect integration. All remain UNEXECUTED.
- Deployment and limitations: `docs/ucell-postgres-authority.md`;
  require independent trusted PostgreSQL with durable WAL and
  synchronous failover, protected TLS/roles, accessible journal files
  and no insecure provider out-of-transaction effects.
- STILL OPEN: compile/test; real PostgreSQL multi-node concurrency;
  network partition and crash/power-loss fault injection; orphan-tail
  proof/reconciliation protocol; PostgreSQL HA promotion semantics;
  independent provider epoch fencing; lease renewer supervision;
  high-load latency and bounded online compaction; Actor/async
  transactional CFG and signed release packager acceptance.


## Fenced orphan-tail forensics + Host-triggered space-aware rollover (SOURCE ONLY)

- Continue existing `feature/runtime-s0`; no branch change, no compilation,
  tests, CI, live database, cross-OS or power-loss validation executed.
- `crates/ucell-inbox/src/tail_recovery.rs`: bounded first-64 forensic
  transitions plus total tail count; independently verifies checkpoint
  base and every local appended hash chain and classifies exact aligned,
  unmatched extra tail, rollback/authority-ahead, and digest fork.
  `inspect_authoritative_tail` opens only the designated existing
  segment with OS exclusive lock, validates full recovered phases,
  rereads forensics and rechecks the authoritative generation/owner.
- `adopt_single_tail_from_authority`: REVIEW/APPROVAL REQUIRED and
  exactly ONE complete append beyond the independently pinned tip;
  maintains the OS file lock through fsync and compare-and-publish,
  then reopens under full owner/segment fencing. It does not truncate,
  re-execute any Effect, or automatically settle IntentLogged requests.
  Multi-record orphan, hash fork and authority-ahead states remain
  quarantined and fail closed; ambiguous external CAS returns error.
- `rotate_if_needed_managed`: poll-driven Host option with strict
  bounded threshold and checkpoint-savings estimate. Below threshold
  returns BelowThreshold; insufficient room reclamation (<4096 bytes)
  returns NoSpaceBenefit; only then invokes existing atomic managed
  segment generation CAS. No timer, automatic background work or
  deletion of retained journal segments is introduced.
- Source tests cover explicit approval denial, single-record adoption
  and prepared replay, multi-record fail-closed, fork and rollback
  classification, below-threshold/no-benefit no-op. Ignored real
  PostgreSQL test case covers authorized orphan CAS reconciliation.
- New operator runbook: `docs/durable-inbox-tail-recovery.md`.
- STILL OPEN: real test execution, ambiguous PostgreSQL commit fault
  injection, concurrent Host multi-owner churn, Windows/Linux fsync
  and abrupt power-fail, provider-side epoch idempotency, retention
  cutoff proof, lease renewer and .cer Actor/async continuation work.


## PostgreSQL Actor Effect request-level idempotency (SOURCE ONLY)

- Continue branch `feature/runtime-s0`. No compile, tests, CI,
  PostgreSQL integration, Linux/Windows or crash experiments executed.
- New permanent `ucell_actor_effect_once` table keyed by stable Actor
  identity + request_id (not owner epoch or release). Stores original
  release ID, request fingerprint and response bytes atomically with
  the same-PostgreSQL business SQL transaction; no automatic eviction.
- New `PgAuthority::execute_once_sql(owner,request_key,release_id,
  fingerprint,callback)` runs only under a current owner epoch and
  row lock. First call applies SQL and records response in one tx;
  subsequent matching request replays the exact original bytes and
  never invokes the effect callback. Conflicting release/fingerprint
  is rejected, including after a new owner takes over.
- The operation reuses `with_fenced_sql` and its lease check before
  commit; ambiguous DB commit is handled by checking/replaying the
  same immutable ledger key on a later authorized attempt.
- Ignored PostgreSQL tests now include original effect execution,
  same-owner replay, cross-Epoch replay and conflict. Not executed.
- HARD BOUNDARY: only same PostgreSQL transactional SQL is covered.
  External payments, queues, file I/O and detached callbacks MUST
  use their own provider-side fencing/idempotency and evidence.
- See `docs/ucell-postgres-authority.md`. Still OPEN: multi-record
  orphan reconciliation, safe evidence retention, lease renewal
  supervision, external provider adapters, fault injection and
  complete .cer Actor/async transactional compilation/acceptance.


## Multi-tail CAS + SQL evidence + bool conditional/hybrid post-await Actor CAS (source only)

- Branch continues `feature/runtime-s0`; `main` untouched. No build,
  tests, CI, live PostgreSQL, Linux/Windows filesystem, crash, network
  partition or production verification was executed.
- `ucell-inbox::tail_recovery` now retains every orphan transition
  for complete operator review when count <=256, including original
  Actor/request ID, phase, release ID, fingerprint and record hash
  tip. `adopt_reviewed_tail_from_authority` requires 2–256 complete
  transitions, validates the full hash chain and exact external prefix,
  demands explicit approval of ALL transitions, then commits ONE
  authority CAS under original exclusive OS file lock. It never
  truncates or re-runs an Effect. Single-record adoption remains
  separate. >256 and divergent/authority-ahead orphans fail closed.
- `SegmentAuthority::publish_reconciled_tail` defaults to Unresolved
  for providers without atomic jump support. `PgAuthority` implements
  bounded multi-tail conditional UPDATE guarded by current owner,
  generation, exact head and lease, with exact head + rollback floor
  written together in one transaction. Source tests cover approved
  3-record CAS, denied approval, 257-record limit and ignored live
  PostgreSQL multi-tail fixture.
- `PgAuthority::confirmed_sql_response` is positive-only evidence:
  a matching committed same-PostgreSQL effect row returns original
  bytes under current owner SQL row-fence; no record is NOT proof an
  external Effect never executed, nor authorization to reexecute.
- `ucell-schema::AsyncStatePatchPlan` now encodes version 2 only when
  a `SelectBool` choice exists, with canonical true/false scalar
  operands. Legacy unconditional version 1 stays supported.
  Native Guest still cannot mutate Actor state after await: the
  result-driven signed Host mapper builds a candidate from original
  ticket snapshot and submits mailbox CAS once.
- `ucellc-native-async::actor_post_await`: recognizes restricted
  exhaustive top-level `if returned_bool { state.field op= literal }
  else { ... }` or `match returned_bool {true/false}`, both arms with
  exactly the same state fields/operators/order, a preceding top-level
  await and final bool return. Hoists both choices into signed
  conditional patch and strips writes from Guest. Fails closed on
  mismatched/one-sided/nested/nonliteral fields or guards.
- `ucell-schema::AsyncStatePatchDirectory`: sorted/unique
  multi-handler patch metadata up to 64 native async handlers, with
  strict canonical encode/decode. `ucellc-actor::hybrid_llvm` and
  CLI emit `actor-async-patches.bin` when any handler writes state.
  `ReleaseManager::prepare` recognizes signed
  `metadata/actor-async-patches.bin` and binds every patch to the
  same signed multi-async Handler directory + Actor schema, rejects
  unknown handler or both single/multi entries. Getter selects patch
  by the ORIGINAL session handler ID.
- Documentation updated: `docs/durable-inbox-tail-recovery.md`,
  `docs/ucell-postgres-authority.md`,
  `docs/cer-language-spec-v0.1.md`.
- OPEN: actual compilation and fault testing, 257+ orphan incident
  plan, signed ARB packager integration, arbitrary transactional
  post-await CFG and state ticket semantics, provider-side
  cross-system epoch enforcement, safe segment retention, lease
  renewer, Windows/Linux acceptance and S0/S1/etc release gates.


## Native Actor signed ARB packaging chain (SOURCE ONLY)

- Continue one `feature/runtime-s0` branch; main untouched. User
  requested continuous source-first work with no intermediate
  compile/test/CI/benchmarks. NONE was executed this turn.
- New `crates/ucellc-packager` collects only a bounded explicitly
  provided compiled native library, message catalog, initial
  state, async contract and either single-handler or multi-handler
  state patch metadata. Validates generated files are regular
  non-symlink artifacts, exact Actor schema, async/sync Handler
  ID disjointness and patch->contract message ID bindings; rejects
  both patch modes, stale or unsigned metadata and oversized files.
- `NativeActorArtifacts::sign_with_expected` accepts the complete
  expected metadata freshly regenerated from the source and
  compares it with the actual collected IN-MEMORY Bundle before
  Ed25519 signing. No second read after comparison (avoids a
  metadata swap between checking and signing). Self-verifies the
  actual signed ARB and stores native bytes+metadata in one
  authenticated root.
- `ucellc actor-arb-sign` CLI now supports sync/hybrid/async:Handler
  source profile, native binary + target + explicit Ed25519 key
  file + monotonic counter. Recomputes source expected metadata;
  key file must contain exactly 32 raw bytes, must not reside in
  generated project, Unix group/other permissions rejected.
  Writes with create_new and sync_all, and Unix parent fsync.
- Source-only tests: signed binary/conditional multi-patch
  package roundtrip, tampering, missing contract, conflicting
  single/multi patch formats, and schema-compatible but
  source-mismatched patch swap rejection.
- See `docs/ucell-native-arb-packaging.md` for CLI usage, key
  handling and unresolved native toolchain/build provenance.
- OPEN: actual native artifact reproducibility, signed build
  provenance, key security on Windows, integrated ReleaseManager
  prepared native load + StateTicket CAS, ABI/security acceptance,
  PostgreSQL and filesystem fault injection, plus remaining
  complete .cer Actor/async semantics.


## Long orphan journal tail + fenced SQL provider bridge + lease monitor (source-only)

- Work continued solely on `feature/runtime-s0`, with no changes to main.
  The requested source-first rule was preserved: no Rust compile, unit
  test, PostgreSQL integration, CI, Windows/Linux failure-injection
  or benchmark was run. These are committed source changes only.
- `ucell-inbox/src/tail_recovery.rs`: all raw orphan records must
  belong to the externally selected Actor; checkpoint-loaded entries
  must ALSO match the owner. For suffixes >256, first validate the
  complete hash chain and external prefix, then re-scan the same
  locked file emitting original ordered record evidence in bounded
  1–256-entry pages for an operator callback. Any rejected page fails
  without externally publishing partial heads.
- `DurableInbox::adopt_paged_tail_from_authority` requires the
  complete review of every page, original OS lock held throughout,
  source fsync, fresh owner+active-generation confirmation and ONE
  external CAS of the WHOLE tail. It never truncates the file,
  replays an IntentLogged Effect, guesses a failed provider Effect or
  returns a writer after ambiguous CAS failure.
- `SegmentAuthority::publish_reconciled_long_tail` defaults to
  fail-closed for unsupported providers. `PgAuthority` supplies an
  owner-token/generation/previous-exact-tip guarded UPDATE of the
  final head and rollback floor, bounded by the 64 MiB source-record
  count. Source tests cover 257 transitions in 64-record pages and
  operator denial on page 2 without partial CAS. No power-loss test.
- `PgAuthority::confirmed_sql_response` remains positive-only
  evidence. New `ucell-provider-sql` `reconcile_confirmed_sql`
  correlates original signed release ID + exact wire fingerprint +
  stable Actor/request ID to one immutable canonical UCELRESP
  stored inside the same PostgreSQL transactional SQL effect ledger.
  It validates status, schema, Actor type, handler and request ID,
  then calls `DurableWireGate::reconcile_with`; NO duplicate native
  call or database side effect is initiated. Unknown SQL result is
  still UNCERTAIN, not permission to retry.
- `ucell-postgres-authority::LeaseSupervisor` is Host-polled,
  bounded TTL and renewal interval (<= TTL/3), with epoch check and
  permanent seal on ambiguous/failing renew. New
  `ucell-provider-sql::GuardedSqlActor` binds the SAME
  `Arc<PgAuthority>`, current lease monitor and strongly owner-
  fenced `DurableWireGate` to execute a canonical successful wire
  response once per original request within a PostgreSQL transaction,
  or return immutable previously committed bytes. Shared Host
  scheduler integration must still be implemented; no automatic
  per-Actor background thread exists.
- Added isolated PostgreSQL end-to-end optional/ignored source test
  covering durable IntentLogged -> fenced SQL once-only -> exact
  committed canonical reply -> original journal reconciliation and
  replay; also pure negative tests for corrupted/mismatched response
  and lease mock tests for normal due renewal, stale epoch and
  terminal seal. All tests UNEXECUTED.
- New/update docs:
  `docs/durable-inbox-tail-recovery.md`,
  `docs/ucell-provider-sql-reconciliation.md`,
  `docs/implementation-status.md`.
- OPEN: actually compiling/testing all workspace changes,
  scheduled Host multi-Actor renewer, provider-side fencing for
  external payments/queues/other databases, idempotent real network
  delivery, distributed failure/race/power-loss testing, Windows
  directory durability, segment retention, long-tail streaming I/O
  and near-zero-pause compaction, and full general .cer Actor/async
  control-flow transaction codegen and native binary provenance.


## Shared Host lease polling + fenced TCP and conditional Actor multi-field commits (source-only)

- Continued exclusive use of `feature/runtime-s0`, main untouched.
  Per user request, NO cargo compile/test/CI/benchmarks, real PostgreSQL,
  Linux/Windows crash/power-loss or failover experiment was run.
- Added `ucell-postgres-authority::SharedLeaseScheduler<A>`: one
  bounded round-robin Host control-plane registry keyed by ActorKey.
  At most configured Actor capacity; polls at most max_checks owners
  per turn. Only the matching Arc authority can register; duplicate
  actors/epochs fail, retirement seals old lease Arc permanently
  before a new epoch can register, and no per-Actor thread starts.
  Database I/O occurs outside the registry mutex; concurrent retirement
  cannot requeue or revive the old lease. Source mock tests cover
  fairness, capacity, authority mismatch, exact-epoch retirement,
  reconnect after sealing, and shutdown.
- Extended LeaseSupervisor with exact-Arc authority binding and
  revoke_local(); near-zero lease durations no longer bypass rounded
  millisecond renewal safety limits (TTL 3s–60s, heartbeat >=100ms
  and <=TTL/3). Successful renewal/health return still checks
  one-way local fenced state against concurrent revocation.
- `ucell-provider-sql::GuardedSqlActor` stores a shared
  `Arc<LeaseSupervisor<PgAuthority>>`; `new_registered` installs
  that exact Arc in a Host SharedLeaseScheduler before granting
  provider capabilities. Post-SQL lease verification fails closed on
  concurrent retirement, retaining original durable evidence for
  later reconciliation. Ignored PostgreSQL source integration fixture
  now drives the scheduler, tests registered identity and verifies
  old adapter cannot execute again after retire.
- New `ucell-provider-sql::FencedDurableTcpHost` wraps an existing
  durable TCP Actor service ONLY if its owner epoch matches the
  scheduler's exact registered lease Arc. Before any Host poll/admission
  it runs bounded shared lease polls, checks registration and the
  live authority; on failure shuts down network intake and permanently
  fences the local handle. Existing IntentLogged requests are NOT
  automatically retried; external/native Effects still need provider-
  side epoch checks at irreversible commit points.
- Source-level repo fixture audit repaired missing `async_patch:None`
  in `ucell-release/src/durable_route_pump.rs`, which otherwise did
  not initialize the complete Prepared structure.
- `ucellc-native-async::actor_post_await` now merges conditional
  bool if/match patch arms by stable field IDs rather than positional
  statement order, rejecting duplicates/different fields/ops, and
  emits deterministic sorted signed FieldPatch entries. LLVM source
  test covers two fields in reversed arm order and checks true/false
  candidates. This is still only the restricted result-driven profile.
- Updated `docs/ucell-provider-sql-reconciliation.md`,
  `docs/cer-language-spec-v0.1.md`, and implementation-status.
- OPEN: actual workspace compilation/testing; real Host scheduler
  process integration and nonblocking PostgreSQL control-plane
  executor; TCP authentication/TLS, per-provider epoch-at-commit
  protection for external networks/queues/payments; power-fail
  and multi-Host failover tests; safe bounded online journal
  compaction and historical retention; generic `.cer` Actor async
  transaction CFG, exception handling and type/ownership integration;
  native source-to-binary provenance and signed release validation.


## Dedicated Host lease control plane + conservative expiry and Actor assignment guard (SOURCE ONLY)

- Continued exclusively on branch `feature/runtime-s0`; main untouched.
  Per source-first instruction, NO compilation, tests, CI, PostgreSQL
  integration, platform power-loss verification, or benchmarks ran.
- New `ucell-postgres-authority::LeaseControlPlane<A>` encapsulates
  ONE Host-level lease worker, not per-Actor threads. Bounded
  1-command queue coalesces repeated poll requests and never
  blocks the caller; a bounded 2-batch report channel may drop
  telemetry without changing the original owner lease safety state.
  A worker/connection failure causes next request to fail closed.
  Explicit shutdown fences all registered leases and closes channel
  without waiting for a potentially wedged PostgreSQL query.
- `LeaseSupervisor::new` now performs an initial authoritative
  RENEWAL, because a SELECT/verify alone cannot establish remaining
  lease duration. Each renewal calculates a conservative local
  `Instant` deadline measured BEFORE the SQL request and subtracts
  an interval margin. Pure verification never extends deadline.
  `check_local` is zero-database-call Actor/TCP preflight and
  permanently revokes overdue leases; stale database replies never
  revive them. Mock tests cover deterministic expiry without sleep.
- `SharedLeaseScheduler` now binds in-flight checks to exact full
  `OwnerEpoch` so an obsolete polling completion after a new epoch
  is registered cannot clear its in-flight marker. Registration
  also rejects an expired but not-yet-polled lease.
- `FencedDurableTcpHost::poll_controlled` uses the control-plane
  nonblocking poll request, exact registered shared lease Arc and
  local monotonic safety deadline before intake. On stale/worker
  failure, stops admitting and seals the local owner. This only
  avoids the synchronous PG OWNER-LEASE read; the underlying
  durable journal fsync/PG head-CAS, HTTP/TCP reactor and SQL
  Provider transaction remain synchronous and need separate I/O
  execution to avoid Actor worker stalls.
- `ucellc-native-async::actor_llvm` blocks grouped lvalue
  `(state.field)+=...` that would otherwise be rewritten to a
  mutable snapshot variable without a signed StateTicket CAS.
  Added source-only negative regression fixture.
- Documentation updated in
  `docs/ucell-provider-sql-reconciliation.md`,
  `docs/implementation-status.md`; source tests unexecuted.
- OPEN: real Host service scheduler integration and bounded async
  durable I/O/PG execution, network partition and misordered
  deadline/failover tests, Windows/Linux abrupt power loss, provider
  epoch-at-commit enforcement outside PostgreSQL, full online
  segmented log retention, generic .cer async CFG and signed
  binary build provenance.
