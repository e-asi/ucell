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
