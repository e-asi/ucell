# ucell

An experimental native Actor language, signed single-file packaging and versioned hot-upgrade runtime. Design authority: the v2.2 Chinese plan in the repository root.

STATUS: early prototype, not production-ready. New code has not yet been compiled/tested, per development workflow request.

Modules:
- ucell-runtime: typed Actor IDs/addresses, bounded FIFO mailbox and cooperative worker threads.
- ucell-schema: canonical bounded state values with stable numbered fields.
- ucell-code-lifetime: pinned CodeImage registry and guarded reclamation.
- ucell-upgrade: shadow-state migration and minimal release coordinator.
- ucell-abi: provisional C ABI for native handlers/migrations.
- ucell-loader: trusted native .dll/.so loader with SHA256 check and code pinning.
- ucell-arb: deterministic signed ARB prototype, not frozen canonical CBOR v1.
- ucellc-lexer/parser/hir/llvm/cli: early language front-end and scalar AOT path.
- examples/hello/main.cer: LLVM scalar subset demo.
- examples/hot-upgrade-player/main.cer: Actor syntax-only demo.
- examples/actor-counter: Rust Actor runtime demo.

Native clang build example:

    cargo run -p ucellc -- check examples/hello/main.cer
    cargo run -p ucellc -- emit-llvm examples/hello/main.cer
    cargo run -p ucellc -- build examples/hello/main.cer
    cargo run -p ucellc -- run examples/hello/main.cer

Pending: work stealing, async, supervision, native callback lifecycle, complete official ARB v1, secure staging, IOCP/epoll, full Actor codegen, wire adapters, distributed runtime, fuzz and benchmark gates. See docs/compiler-status.md and docs/adr/0001-runtime-spike.md. All work remains on feature/runtime-s0 until verified.
