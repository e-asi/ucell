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
