# Multi-file mixed scalar and tagged private native ABI

```sh
ucellc check-project examples/mixed-project app.main
ucellc emit-project-llvm examples/mixed-project app.main mixed.ll
ucellc build-project examples/mixed-project app.main mixed
```

The static linker emits a single native LLVM image with independent
`i64` returns for imported scalar helpers and `{ i8, i64 }`
for Result-returning functions. This is not dynamic import,
cross-CodeImage hot swap or stable FFI ABI. No compilation,
native test, CI or benchmark was executed.
