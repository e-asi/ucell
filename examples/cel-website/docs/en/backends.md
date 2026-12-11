# Execution paths and backend contracts

## Entry points and support

| Path | Entry and scope |
| --- | --- |
| Cranelift native stack | Supported synchronous entries of `run`, `eval`, `run-project`, and Shell. |
| Cranelift resumable frames | Managed async entries and actors, including `serve` and `serve-node`. Frames support yielding, waiting, and resuming. |
| LLVM checkpoint segments | A managed entry configured with `--native-segments DIR`. The host retains continuation, budget, and lifetime control. Preparation supports 64-bit Windows and Linux when the segment plan and tools qualify. |
| Standalone LLVM AOT | `cel build` and `cel build-project` link a synchronous program launched by the OS. |
| MIR, bytecode, and tiered engines | Explicit Rust `Engine` selection for comparison, testing, and measurement. |
| Whole-function LLVM JIT prototype | Explicit experimental Rust entry for scalar benchmarks. Reports can indicate unaccounted execution. |

With `--json`, set `CEL_BACKEND_OBSERVABILITY=1` to see `backend` and `jitFrames`. Cranelift reports `native-stack` or `resumable`. Managed LLVM segments report `llvm-owned-checkpoints-v2`. Execute the case to verify which path actually ran.

## Shared semantics

1. Valid programs in the same supported profile produce the same logical values and implement the same rules for overflow, division by zero, indexing, and assertions.
2. Evaluation order, short-circuiting, and observable effects agree. Faults skip remaining operations. Committed external effects follow their own commit points.
3. A managed actor commits a normal turn, including a business `Err`. Fault, resource exhaustion, or cancellation discards candidate state.
4. Managed paths check call depth, logical memory, output, deadline, and cancellation. Relevant diagnostics include `E_DEPTH`, `E_MEMORY`, `E_OUTPUT`, `E_DEADLINE`, and `E_CANCELLED`. Slice exhaustion yields resumable work. `fuelUsed` counts work.
5. Resumable paths preserve the code image, logical location, and live values. Completion must match the ticket, generation, and expected shape.
6. Managed values, heap and resource handles, and native pointers cross their boundaries through checked representations. A local handle stays with its runtime domain.

## Standalone AOT and managed native segments

Standalone AOT uses target ABI I/O and maps its entry result to the process exit status. The linker checks supported entry results and required libraries. Inline values, explicit stack objects, and codecs have separate [layout and resource limits](../language/语义契约.md#value-layout-and-resource-budgets).

Managed segments are prepared and validated before execution. Strict mode requires successful preparation. Preferred mode can select Cranelift for a preparation-time platform or toolchain failure and reports the reason. Active native segments must supply their checkpoint descriptors. The VM still owns waits, actor commits, and service shutdown.

## Statistics that can vary

`steps`, `fuelUsed`, and `peakLogicalMemoryBytes` depend on optimization, frame representation, batched accounting, and temporary values. A report with `accounted: false` cannot establish zero cost. Benchmark reports should identify the selected backend, target, and entry point. See [validation](../validation/README.md).
