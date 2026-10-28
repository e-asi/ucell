# ucellc compiler status (experimental)

Language files use the .cer suffix; compiler executable: ucellc.

Implemented: UTF-8 lexer with byte spans, function/Actor/upgrade syntax, preliminary name/type checking, i64 arithmetic lowering with explicit overflow checks, clang-based native build for the scalar function subset.

Usage:

    cargo run -p ucellc -- check examples/hello/main.cer
    cargo run -p ucellc -- emit-llvm examples/hello/main.cer
    cargo run -p ucellc -- build examples/hello/main.cer
    cargo run -p ucellc -- run examples/hello/main.cer

Missing: Actor codegen, stackless continuation ABI, comprehensive HIR/MIR, borrowing/ownership, generic functions, all match/effect checks, semantic state-schema generation, official ABI, LSP, and complete ARB integration. No compile/test performed at this stage.

## Native Actor bootstrap

A temporary codegen backend now translates synchronous scalar Actor handlers
to a Rust cdylib implementing the same trusted guest ABI as the handwritten
native example. This is an incremental bridge, not the final LLVM Actor
compiler. The generated source is explicit and inspectable; it rejects
unsupported async handlers, function calls, constructor parameters, custom
upgrade blocks and non-scalar state rather than silently ignoring them.

All state fields and handlers require stable, unique nonzero IDs:
- state { @id(1) gold: i64 = 0 }
- on @id(1) Deposit(amount: i64) -> i64 { ... }

A conservative, source-only compatibility command checks previously
published field IDs and handler signatures. Versioned default migration
adds only fields with typed defaults and verifies the canonical result.

The generated ABI descriptor carries the native Actor TYPE ID in two 64-bit
C-compatible halves and a schema version. The host refuses a mismatched
type identity, even when schema version matches.

Source-only demonstrations and scripts are in examples/cer-player,
examples/cer-native-upgrade and scripts/cer-native-spike-*.
