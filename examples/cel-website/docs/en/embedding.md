# Embedding Cel and native extensions

Rust can host Cel source, a Cel project can load a native implemented function (NIF), and the runtime can load actors through a guest ABI. The integration boundary determines who owns each resource and how execution can suspend.

## Host Cel from Rust

Use [`cel-eval`](../../src/cel-eval/src/lib.rs) for `evaluate`, `evaluate_with_runtime`, or `evaluate_project_with_runtime`. Choose `Mode::Program` or `Mode::Snippet`. `Options` bounds stack depth, logical memory, output, deadline, and cancellation. Configure `Runtime` when the caller needs I/O, actors, nodes, or native segments.

Inspect front-end diagnostics and the `Execution` result, output, and runtime error separately. If the host provides its own event loop, wire it to completion and wake interfaces. Pin the crate revision and consult the [runtime API index](../runtime-api/README.md) and [VM/actor bridge](../../examples/vm-actor-bridge/).

## NIF

Declare a trusted shared library in the project with a term such as `{nifs, [{native_math, "native/math"}]}.`. Cel calls it through a module-qualified name. The library exports `cel_nif_abi_version` and `cel_nif_<func>` and follows the ABI for outputs and release hooks. Borrowed arguments are valid for the documented call interval. The returned tag and value layout must match the signature.

Use `run-project` and provide the library for the target platform. Native code runs with the host process's permissions and shares its failure boundary. Confirm the ABI, target architecture, platform libraries, and whether callbacks block a runtime worker. See the [Rust NIF example](../../examples/rust-nif/) and [loader](../../src/cel-nested-vm/src/nif.rs).

## C ABI and native actors

| Concern | Synchronous guest | Resumable guest |
| --- | --- | --- |
| Entry symbol | `cel_guest_v1` | `cel_guest_async_v1` |
| Descriptor | Magic, version, callbacks, size, and layout | Magic, version, continuation description, start, resume, and release operations |
| Host role | Run the callback and commit state | Own active frames, waits, and completion events |
| Migration | Validate the version and migration contracts | Match frame and checkpoint contracts, saving the resume location and managed values |
| Reclamation | Keep inputs, outputs, and code live during the call | Coordinate cancellation, late completion, frame release, and code unload |

ABI containers expose lengths, capacities, and explicit result status. Owned output, borrowed buffers, and release callbacks follow the descriptor's rules. Keep a value across calls by taking ownership or copying it as the agreement allows. Process-local pointers and heap handles cannot serve as cross-domain business payloads.

See the [C header](../../include/cel_guest_abi.h), [synchronous guest](../../examples/native-guest/), [async guest](../../examples/native-async-guest/), [backend contract](../architecture/执行器共同约束与后端契约.md), and [release design](../architecture/release-durability.md).
