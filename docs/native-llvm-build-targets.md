# Cargo-target-aware LLVM Guest DLL/SO linking

The generated LLVM Guest build.rs now reads Cargo's TARGET and passes that
target triple to clang, instead of assuming the build machine default.
It uses a COFF .obj extension for Windows and .o for non-Windows targets,
and emits rustc-link-arg-cdylib to link the machine object only into
the target Rust cdylib.

Set UCELL_CLANG to select an explicit clang executable for toolchain
reproducibility. The actual clang binary/version, target availability,
C runtime, linker and signed native dependency closure remain the
responsibility of the final build/test toolchain policy.

This is source-level multi-target support. Windows GNU/MSVC and Linux
native Guest load/conformance checks have not yet been executed.
