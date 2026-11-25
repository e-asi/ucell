This crate provides a JIT library that uses
[Cranelift](https://crates.io/crates/cranelift).

This crate is extremely experimental.

See the [example program] for a brief overview of how to use this.

[example program]: https://github.com/bytecodealliance/wasmtime/blob/main/cranelift/jit/examples/jit-minimal.rs

ucell uses the 0.116.1 crate sources with one Windows memory-management fix.
`PtrLen` releases its `VirtualAlloc` reservation on drop when the owning
module explicitly calls `free_memory`. The regression runs with
`cargo test -p cranelift-jit --lib explicit_free_releases_finalized_windows_code_pages`.
