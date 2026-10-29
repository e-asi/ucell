# Native Guest C/C++ interop contract

The repository now includes include/ucell_guest_abi.h as a provisional
C11/C++ header mirroring the current Rust ucell-abi crate.

It defines:
- the synchronous GuestV1 (1.1) table exported as ucell_guest_v1;
- the optional async GuestAsyncV1 (1.0) table exported separately as
  ucell_guest_async_v1;
- fixed-width ActorHandle, byte spans, mutable output buffers, async
  events and outcomes;
- status codes, step tags and non-unwinding C function pointers;
- compile-time C/C++ layout assertions including 64-bit offsets/sizes.

The C header has not yet been compiled against MSVC, GCC, Clang or
C++ ABI configurations and must not be advertised as frozen.
C/C++ native guests MUST honor the no-pointer-retention guarantee,
immutable input frames, pure output-buffer retry semantics and
CodeImage lifetime contract.

The native loader still trusts the complete signed DLL/SO dependency
closure, not merely the presence of a valid C table. Final ABI gating
requires cross-platform binary/layout vectors and ASAN/TSAN/UBSAN tests.
