# ucellc compiler status (experimental)

Language files use the .cer suffix; compiler executable: ucellc.

Implemented: UTF-8 lexer with byte spans, function/Actor/upgrade syntax, preliminary name/type checking, i64 arithmetic lowering with explicit overflow checks, clang-based native build for the scalar function subset.

Usage:

    cargo run -p ucellc -- check examples/hello/main.cer
    cargo run -p ucellc -- emit-llvm examples/hello/main.cer
    cargo run -p ucellc -- build examples/hello/main.cer
    cargo run -p ucellc -- run examples/hello/main.cer

Missing: Actor codegen, stackless continuation ABI, comprehensive HIR/MIR, borrowing/ownership, generic functions, all match/effect checks, semantic state-schema generation, official ABI, LSP, and complete ARB integration. No compile/test performed at this stage.
