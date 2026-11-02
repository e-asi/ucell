# Native Option / Result and ? (restricted AOT profile)

This is an experimental **source-only** `.cer` compiler milestone.
It is not a stable Actor/FFI/hot-upgrade ABI and has not been
built, linked or executed.

```sh
ucellc check examples/tagged-native/main.cer
ucellc emit-llvm examples/tagged-native/main.cer tagged.ll
ucellc build examples/tagged-native/main.cer tagged
```

The compiler routes a compilation unit with tagged return
types through `ucellc-mir::tagged` and
`ucellc-llvm::tagged_llvm`, not scalar MIR.

The private native ABI uses an explicit 1-byte discriminant plus
independent aligned scalar payload (LLVM `{i8,i64}` for a wide
scalar, `{i8,i1}` for bool-only payloads). `?` emits a tagged
test, a failure branch that returns the exact failure family,
and a success branch that extracts the payload. Invalid tags trap;
checked integer arithmetic also traps on overflow.

For the example, `Result<i64,bool>` uses `Ok(7)`, then calls
`read()?` and `process()?`; the internal native result is
`Ok(12)`. The executable entry exits with status **0 on Some/Ok**
and **1 on None/Err**. `option.cer`
illustrates `Some/None` with a two-armed if and optional
propagation.

Limitations: one compiled unit must use tagged result functions
exclusively; synchronous scalar or shallow tagged parameters, shallow
`Option<scalar>` or `Result<scalar,scalar>`, explicit typed
scalar locals, variant return, direct tagged calls, checked
`+`, unary ops and exhaustive returning if. No nested sums,
sum arguments/locals, generic tagged functions, loops, match
destructuring, async Actor frames, sum-to-C ABI, stable cross-image
ABI, drop semantics or mixed scalar/sum calls. Unsupported code
must fail closed. The old scalar MIR keeps its separate path.

Acceptance is pending: actual Rust compilation, emitting LLVM IR
through clang, runtime checks, cross-platform ABI, fuzzing and
native tests. Nothing has been executed yet.
