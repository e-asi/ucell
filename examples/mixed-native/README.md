# .cer mixed scalar / tagged native LLVM (source-only)

```sh
ucellc check examples/mixed-native/main.cer
ucellc emit-mir examples/mixed-native/main.cer
ucellc emit-llvm examples/mixed-native/main.cer mixed.ll
ucellc build examples/mixed-native/main.cer mixed
```

`twice` has LLVM signature `i64 (i64)`; `read` and `main`
return the private tagged aggregate `{ i8, i64 }`.
The scalar function can be called inside `Ok(twice(...))` and the
successful `read()?` branch without using integer sentinel
encodings. Native success returns process exit status 0.

This path accepts ONLY synchronous functions with explicit scalar
or shallow `Option/Result` return types. It rejects implicit
sum-to-scalar unwrapping, `?` from a scalar-returning function,
unsupported generic/Actor/async/FFI signatures and unit-return
functions in a heterogeneous tagged compilation unit.

These are committed but UNCOMPILED/UNEXECUTED compiler sources,
tests and demonstration files, not a verified binary release.
