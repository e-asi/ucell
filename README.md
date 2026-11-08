# ucell

An experimental native Actor language, signed single-file packaging and versioned hot-upgrade runtime. Design authority: the v2.2 Chinese plan in the repository root.

STATUS: early prototype, not production-ready. New code has not yet been compiled/tested, per development workflow request.

## 当前开发方向：编程语言本体优先（2026-11-02）

**开发路线：[docs/CORE-ROADMAP.md](docs/CORE-ROADMAP.md)**

当前按顺序推进：**.cer 编译器（语法、泛型、类型系统、错误处理、LLVM）→ Actor 运行时与高并发 → 单文件热更新 → 系统性能优化 → 标准库生态**。

已删除 `ucell-postgres-authority` 与 `ucell-provider-sql` 两个 SQL 特化包（以及对应配置、测试和文档）。**ucell 语言核心、Actor 默认运行、消息传递和热更新不依赖 PostgreSQL、SQL 或远端数据库**；数据库未来只作为可选的标准库驱动。早期强持久化/日志对账实验不再阻塞核心语言开发。

本次的核心源码变化包括均摊 O(1) 的带标签选择性接收邮箱、非 unit 函数全路径返回校验、checked 数字字面量解析；另外增加同步标量 `fn id<T>` 类型推断/LLVM 单态化，以及通过 `ucellc check-project`、`ucellc build-project` 构建的多文件 `module/import`。对应示例见 `examples/generic-scalar/` 和 `examples/module-project/`。所有这些仍是未运行验收的源码原型。



Modules:
- ucell-runtime: typed Actor IDs/addresses, bounded FIFO mailbox and cooperative worker threads.
- ucell-schema: canonical bounded state values with stable numbered fields.
- ucell-code-lifetime: pinned CodeImage registry and guarded reclamation.
- ucell-upgrade: shadow-state migration and minimal release coordinator.
- ucell-release: verified native release manager with prepare/activate/migrate/retire.
- ucell-abi: provisional C ABI for native handlers/migrations.
- ucell-loader: trusted native .dll/.so loader with SHA256 check and code pinning.
- ucell-arb: deterministic signed ARB prototype, not frozen canonical CBOR v1.
- ucellc-lexer/parser/hir/effects/ownership/mir/llvm/cli: conservative static semantics, CFG MIR and restricted scalar LLVM AOT.
- examples/hello/main.cer: LLVM scalar subset demo.
- examples/hot-upgrade-player/main.cer: Actor syntax-only demo.
- examples/native-guest: V1/V2 Rust cdylib C ABI modules.
- examples/native-hot-upgrade: signed ARB + native loader + same TCP connection migration (source-only).
- examples/actor-counter: Rust Actor runtime demo.

Native clang build example:

    cargo run -p ucellc -- check examples/hello/main.cer
    cargo run -p ucellc -- emit-llvm examples/hello/main.cer
    cargo run -p ucellc -- build examples/hello/main.cer
    cargo run -p ucellc -- run examples/hello/main.cer

Pending: work stealing, async, supervision, native callback lifecycle, complete official ARB v1, secure staging, IOCP/epoll, full Actor codegen, wire adapters, distributed runtime, fuzz and benchmark gates. See docs/compiler-status.md and docs/adr/0001-runtime-spike.md. All work remains on feature/runtime-s0 until verified.

## Native hot upgrade S0 prototype

Source-level Linux and Windows scripts, not yet executed:

    bash scripts/native-spike-linux.sh
    ./scripts/native-spike-windows.ps1

The example uses an intentionally insecure embedded development signing key. NEVER deploy it as a production signer.

Compiler partial MIR tool:

    cargo run -p ucellc -- emit-mir examples/hello/main.cer

See docs/CHECKPOINT.md for exact implementation boundaries and remaining P0 work. Automated CI runs have been deferred to manual triggering at the final verification gate.

## Native .cer Actor bootstrap (source-only)

The compiler now includes a restricted synchronous native Actor guest backend.
It produces a Rust cdylib project implementing the provisional GuestV1 C ABI.
State fields and handlers require explicit stable @id annotations.

    cargo run -p ucellc -- actor-check-upgrade examples/cer-player/v1.cer examples/cer-player/v2.cer Player 1 2
    cargo run -p ucellc -- actor-build examples/cer-player/v1.cer Player 1 target/cer-player-v1
    cargo run -p ucellc -- actor-build examples/cer-player/v2.cer Player 2 target/cer-player-v2

The full upgrade demonstration includes a single live TCP connection, signed
experimental ARB bundles, versioned OS dynamic loading and canonical state
conversion. Intended scripts:

    bash scripts/cer-native-spike-linux.sh
    ./scripts/cer-native-spike-windows.ps1

No compiled binaries or tests were executed at this checkpoint. Generated code,
the ABI and the ARB file layout remain provisional. See docs/actor-compat.md,
docs/actor-wire.md, docs/native-abi-v1.md and docs/counter-journal.md.

## Versioned messages and async continuation (experimental)

The v0.1 source now includes:
- ucell-wire: bounded, canonical versioned Actor message frames;
  deterministic handler catalogs and additive schema adapters.
- ucellc actor-build: emits message-catalog.bin from .cer Actor handler
  declarations, alongside the native guest and initial-state.bin.
- ucell-release: loads signed catalog entries from verified ARB during
  prepare, validates old/new messages and atomically updates a shared
  version directory.
- ucell-app: applies incoming wire adapters under the SAME Actor lock
  as dispatch/migration, with bounded request-ID deduplication retained
  across in-place hot upgrades.
- ucellc-continuation and ucell-async-vm: restricted top-level await
  state-machine plans and a nonblocking owned-Value source-level executor
  that uses ucell-coro::Frame and CodeImage pins.
- ucellc-llvm: a real finite loop budget check, rather than an inert
  safepoint comment.

Source-only examples and intended commands:

    cargo run -p ucellc -- emit-async examples/continuations/async.cer
    cargo run -p async-frame-demo
    bash scripts/cer-native-spike-linux.sh
    ./scripts/cer-native-spike-windows.ps1

The above commands have not been run or validated. The async executor
is not a native GuestV1 async backend; true stackless Actor scheduling,
direct LLVM async lowering and supported I/O completion are still pending.
The source-level implementation checkpoint is in docs/CHECKPOINT.md.

## New native async milestone (experimental)

The codebase now includes ucell-async-host, ucell-native-async and
ucellc-native-async. The runtime supports bounded Actor mailbox resumes
for BOTH interpreted and trusted native async Guest frames. A separate
GuestAsyncV1 extension passes canonical byte state frames across the
DLL/SO boundary; CodeImage pinning protects suspended old versions.

The compiler can now generate a restricted native async guest project:

    cargo run -p ucellc -- async-generate examples/continuations/native-source.cer Work 1 target/cer-async-work
    cargo run -p ucellc -- async-build examples/continuations/native-source.cer Work 1 target/cer-async-work

Source-level native end-to-end scripts (NOT EXECUTED):

    bash scripts/cer-generated-async-linux.sh
    ./scripts/cer-generated-async-windows.ps1

A handwritten optional native async ABI example also exists:

    bash scripts/native-async-spike-linux.sh
    ./scripts/native-async-spike-windows.ps1

The compiler-emitted native crate remains an AOT-packaged interpreter
over a restricted ContinuationPlan. Direct LLVM async generation,
real OS IOCP/epoll integration and complete async Actor state migration
are not yet implemented. Tests, compiles and benchmarks are deferred.

Provisional C/C++ native guest interop is available in
`include/ucell_guest_abi.h`; see `docs/native-abi-c-interop.md`.
The header has not been conformance-tested across toolchains.


## Direct async native compiler and durable effect journal (prototype)

The new ucellc-async-mir pass emits typed, explicit frame/await transitions.
The direct native scalar backend generates compiled Rust state-machine
GuestAsyncV1 code, not the older AOT-packaged interpreter:

    cargo run -p ucellc -- emit-async-mir examples/continuations/native-source.cer
    cargo run -p ucellc -- async-direct-generate examples/continuations/native-source.cer Work 1 target/cer-direct-work

Final-gate example scripts (not executed):

    bash scripts/cer-direct-async-linux.sh
    ./scripts/cer-direct-async-windows.ps1

The new ucell-inbox provides durable per-request Prepared -> IntentLogged ->
Committed records. The Actor async Host checkpoint barrier flushes the
waiting frame and intent BEFORE executing an external side effect, and
persists the response BEFORE Guest resume. It replays committed responses
instead of redispatching effects after a restart. IntentLogged requests
without a response are uncertain and MUST be reconciled externally.

ReleaseManager exposes separate durable new-spawn and old-release restore
entry points for both source and native continuations. Durable Actor IDs
must be stable and fenced; Runtime-local ActorId slots are not durable keys.

Important: this is NOT globally exactly-once, secure against disk rollback,
or a finished native LLVM backend. No intermediate builds/tests were run.


## Direct LLVM native async compiler, experimental

The typed scalar .cer async compiler now emits an LLVM state-machine
execution core plus a Rust C ABI GuestAsyncV1 frame/marshal shim.
The compiled Guest has no parser/interpreter for native scalar execution.

    cargo run -p ucellc -- emit-async-llvm examples/continuations/native-scalar-llvm.cer Work target/work.ll
    cargo run -p ucellc -- async-llvm-generate examples/continuations/native-source.cer Work 1 target/cer-llvm-work
    cargo run -p ucellc -- async-llvm-build examples/continuations/native-source.cer Work 1 target/cer-llvm-work

Final-gate example scripts only (NOT executed):

    bash scripts/cer-llvm-async-linux.sh
    ./scripts/cer-llvm-async-windows.ps1

See docs/llvm-async-native-guest.md. This restricted backend still lacks
full language/ABI conformance and production performance validation.


## Bounded external effects and Actor async state fencing

New crate ucell-effects-executor provides a fixed worker pool with a
bounded work queue. Optional ucell-async-host and ReleaseManager APIs
offload blocking callbacks instead of running them on M:N Actor scheduler
workers. Queued/running callbacks keep their own signed CodeImage guard,
even if their originating Actor is cancelled.

The ucell-app StateTicket/CommitReceipt API enables optimistic async
Actor state updates that cannot silently overwrite state changed by a
concurrent message or a hot migration. CAS commits are serialized through
the same Actor mailbox and state lock as normal Guest handlers. New
examples/async-ticket-demo demonstrates conflict-safe old-version
completion and success using a fresh ticket:

    cargo run -p async-ticket-demo

These examples and regression tests have NOT been run. Sound compiler
ownership, native resource/drop lifetime verification and production
network I/O still require substantial engineering.


## Shared Mio native-pinned multi-socket TCP writes (prototype)

ucell-net now provides write_reactor with one readiness-driven poll thread
for many sockets, a bounded write queue, generation-tagged OpTokens,
Callback/NativeIo CodeImage pins and per-connection byte fairness budgets.
WriteHandle.send_pinned returns a WriteReceipt; WriteHandle.send_to_actor
delivers completion to a typed Actor mailbox without one thread per I/O.

ucell-io uses immutable stable Arc byte buffers and RAII BufferLease
inspection counters: early complete() returns Busy instead of freeing
bytes still in a synchronous nonblocking socket call. The source VM now
uses a deterministic, versioned ContinuationPlan fingerprint.

Final-gate commands (NOT RUN):
    cargo test -p ucell-io -p ucell-net
    cargo test -p ucellc-continuation -p ucell-async-vm

This is NOT yet a full IOCP-overlapped or production TCP/TLS driver,
nor evidence of measured high-QPS throughput.


## Actor-aware TCP Read + Wire ingress (experimental source)

ucell-net/read_reactor is a nonblocking Mio TCP accept/read driver.
It emits Accepted/Data/Closed events into bounded Actor mailboxes.
The optional manual-credit mode waits for ReadHandle::resume(id)
before reading the next chunk after a delivered event.

ucell-net/wire_frames reconstructs length-prefixed ucell-wire
envelopes from arbitrary TCP fragmentation/coalescing. WireIngress
limits queued decoded messages and stops granting read credits when
the downstream Actor mailbox is full. The versioned Actor adapter
preserves rejected WireEnvelopes for retry and performs schema
adaptation only in the Actor execution turn under the migration lock.

At the final verification phase only (NOT RUN):
    cargo test -p ucell-net -p ucell-app -p ucell-wire
The new source tests include a continuous TCP stream that spans a live
Actor v1->v2 upgrade and verifies correct old-message compatibility.

This is not a TLS-authenticated or benchmarked production network stack.


## Host-managed Actor Wire TCP ingress (source prototype)

New ucell-net::wire_service::ActorWireServer joins real Mio sockets,
Actor read credits, bounded incremental Wire decoding, direct
VersionedActorRef dispatch and one shared conditional retry worker.
Listener startup is gated until routing state is published.

InboundLimits defines finite decoded/uncompleted frame budgets, maximum
connections, commands, read chunk, retry interval and remote-plaintext
policy. By default only loopback listeners are allowed. IngressStats
and RetryStats expose resource limits and backpressure.

Final acceptance only (NOT EXECUTED):

    cargo test -p ucell-net -p ucell-app -p ucell-wire

Relevant notes are in docs/host-actor-wire-server.md,
docs/actor-wire-memory-budgets.md,
docs/actor-wire-incomplete-budget.md and
docs/reactor-stop-admission-fence.md.


## Recent source work: connection lifetimes, Actor shutdown, LLVM frame v2

ActorWireServer now enforces absolute deadlines for a partial Wire
frame and for the first complete frame after accepting a peer.
Per-IP connection limits and a fixed accept-attempt budget protect
the existing Mio sockets against unfair connection floods.
Host startup waits for kernel listener-registration confirmation.

The Actor runtime now supports explicit address close, drops queued
native-owned messages outside its mailbox lock and never reuses an
overflowed ActorId. The native LLVM GuestAsyncV1 frame fingerprint is
bound to the signed Actor type and schema identity, while output
publication rejects overlapping ABI buffers.

Source-only final acceptance targets (NOT EXECUTED):

    cargo test -p ucell-runtime -p ucell-net
    cargo test -p ucellc-async-mir -p ucellc-async-llvm
    cargo test -p ucellc-native-async

These changes do not imply a completed or benchmarked production
Windows IOCP / Linux epoll / distributed networking implementation.


## Bidirectional Actor TCP Wire (source-only prototype)

TcpReadReactor is now full-duplex on its accepted sockets: bounded
nonblocking writes run alongside credit-gated reads on ONE Mio Poll
thread, with SendReceipt completion and finite outbound memory.

ActorWireServer::bind_routed delivers a RoutedWire to a business Actor.
The Actor can call request.reply(ReplyStatus::Ok, Value) to queue a
canonical, request-correlated UCELRPLY response on the SAME socket.
The independent ReplyDecoder reconstructs TCP reply frames, and
WireCallBook offers bounded client-side identity and deadline matching.

Final gate commands, NOT EXECUTED:

    cargo test -p ucell-net
    cargo test -p ucell-app -p ucell-wire

Source: crates/ucell-net/src/read_reactor.rs,
crates/ucell-net/src/wire_routed.rs,
crates/ucell-net/src/wire_replies.rs,
crates/ucell-net/src/wire_calls.rs,
docs/wire-reply-v1.md.

This remains a plaintext-loopback-by-default prototype; native
Windows IOCP, authenticated TLS/QUIC, complete async client transport,
durable delivery and production benchmarking are NOT complete.


## Mio outbound Actor Wire RPC and upgrade-safe replies (source prototype)

The new ucell-net WireClient drives a single nonblocking TCP connection,
bounded FIFO sends and an incremental reply decoder with one OS poll
worker. ClientHandle.call returns request-correlated CallReceipt values
without blocking an Actor thread, and ClientHandle.notify handles
fire-and-forget messages. Request ID, Actor type and schema are checked.

ActorWireServer.bind_versioned_routed enables a hot-upgradable Actor to
reply after its serialized state turn via an owned callback, while the
server's WireReplyPort enforces one admitted response per request.
Server connections also support finite FIN drain and isolated outgoing
memory budgets.

Final-only validation commands (NOT EXECUTED):
    cargo test -p ucell-net -p ucell-app -p ucell-wire
    cargo test -p ucell-runtime

See docs/mio-async-rpc-client.md,
docs/versioned-actor-tcp-reply-bridge.md,
docs/wire-rpc-live-actor-upgrade.md,
docs/tcp-fin-half-close-reply.md.

No real IOCP, TLS authentication or benchmarked throughput yet.


## RPC replay correctness and Mio poll fairness (unverified source)

The outbound client now generates OS-random nonzero 64-bit request
namespaces and monotonic 64-bit per-connection sequences. Distinct
clients no longer predictably collide in a hot-upgradable Actor's
per-process replay cache. ClientHandle.cancel can discard requests
that have not begun writing; a partially sent frame is always
finished so subsequent TCP frames stay intact.

Both Mio client and server now refresh OS readiness with zero-timeout
Poll while command/accept/socket work remains, instead of letting
virtual backlog bypass Poll indefinitely.

Final-only acceptance cases (NOT RUN):
    cargo test -p ucell-net -p ucell-app -p ucell-wire

See docs/wire-rpc-session-namespace.md,
docs/mio-rpc-cancel-safe.md,
docs/mio-poll-fairness.md,
docs/wire-rpc-multiclient-cancellation-tests.md.
