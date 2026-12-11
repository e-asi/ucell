# Compiler and artifact design

## Pipeline

| Stage | Output and checks |
| --- | --- |
| Lexer and parser | UTF-8 tokens with byte ranges, a source AST, conditional compilation, macro expansion, and precedence. `MAX_AST_DEPTH` bounds both recursive syntax and left-associated expression chains. |
| Module discovery and linking | Resolve module paths, names and arities, nominal types, macro dependencies, and reachable standard library code. |
| Type, effect, and ownership checking | Resolve concrete types and the target profile, infer suspension, and check moves and borrows. Check specialized definitions as needed. |
| Typed MIR | Registers, value layouts, basic blocks, and control flow shared by execution engines. |
| Actors and continuations | Assign message and state identities. Lower suspension into typed requests, resume locations, and live values. |
| Backends | Cranelift machine code or resumable plans in the managed runtime. LLVM IR for standalone linking or optional managed native segments. |

See the [parser](../../src/celc-parser/src/lib.rs), [MIR](../../src/celc-mir/), [actor compiler](../../src/celc-actor/), and [async preparation](../../src/cel-eval/src/asynchronous.rs). Sync and async execution share source-level type, value, and evaluation rules. The final expression determines a snippet's result type. Actor plans fix handler signatures, state layout, and allowed effects. Lowering `?`, complex assignment, and suspension preserves evaluation and side effects.

## Linking, type identity, and exports

Project discovery checks duplicate paths and module names. Linking begins at an entry or library root and follows imports, qualified symbols, and macro references. The embedded standard library participates in the same linking and specialization pipeline. Exported signatures need accessible public types. Cross-module macros are dependencies because changing an expansion can change the consumer.

Multi-clause dispatch keeps source order, pattern and guard behavior, fallbacks, and the number of evaluations. Constants may lower into direct lookup or a search while preserving those rules. See the [dispatch test](../../tests/stdlib/multi_clause_test.cer).

Monomorphization resolves generic functions, nominal types, and associated types. Ownership checks cover ordinary calls, fields, captures, and suspension. Structural similarity and matching names alone do not establish nominal identity or ABI compatibility. Remote and upgrade contracts use explicit schemas.

## Caches and artifacts

| Artifact | Producer and boundary |
| --- | --- |
| `.ccm` | `cel compile` writes module identity, source, version, integrity and cache data. Current options participate in cache hits. Entry and library roots still undergo linking and validation. Older UCM files remain recognizable. |
| Check cache | `cel check DIR` records fingerprints of checked dependency graphs. `--force` rechecks. |
| `.cpl`, `.cps` | `pack` and `escriptize` carry the entry, source, and metadata. Reading checks structure and integrity before linking and compilation. Scripts can carry a shebang. |
| Standalone native | `build` and `build-project` emit LLVM IR and link the target. Platform ABI, linker, and value runtime matter. |
| Native segment cache | An explicit managed-native profile builds images and checkpoint entries keyed by generation inputs and target. |
| `.cpr` | `release` and `bundle sign` produce signed packages. The host checks target, signature, counter, and entry contract. |

See [deployment](../deployment/README.md) and the [backend contract](执行器共同约束与后端契约.md).

## Diagnostics and troubleshooting

Identify whether a report originates in parsing, linking, type/effect/ownership checks, lowering, or execution. Use `cel run FILE --check --json` for an entry or `cel check DIR --force --json` for a project. For standalone failures, use `emit-llvm` to inspect IR and `build` to verify actual linking. Set `CEL_BACKEND_OBSERVABILITY=1` to inspect `backend` and `jitFrames` in an execution report. See [CLI check](../guide/cli.md#check).
