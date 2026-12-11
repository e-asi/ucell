# Testing and performance validation

## Choose the layer to verify

| Layer | Entry point and evidence |
| --- | --- |
| Rust unit and integration tests | `cargo test --workspace --all-features --locked --no-fail-fast -- --test-threads=1` covers compiler, runtime, scheduling, resources, upgrades, and protocols. |
| Cel standard library | `cel test tests/stdlib --json` checks executable language cases, collections, codecs, shared resources, and OTP modules. |
| Primitive signatures and ABI | `cargo test --locked -p celc-project --test system_api_docs` compares the reference to the registered signatures and symbols. |
| Windows managed execution | `pwsh -File tests/integration/dynamic-checks-windows.ps1` exercises Shell, async execution, refs, resident actors, and output. |
| Native compilation and output | The `compiler-native` and `stdout-checks` integration scripts have Windows and Linux variants, covering IR, real linking, exit status, and output. |
| Upgrade and ABI | [Windows gate](../../tests/gate-windows.ps1) and [CI](../../.github/workflows/runtime-s0.yml) cover signed migration, guest frames, and checkpoints. |
| Network service | [TCP service](../../examples/tcp-service/README.md), [HTTP service](../../examples/http-service/README.md), and [coordinated publishing](../../examples/publish-batch/README.md) exercise connections and lifecycle. |

Windows native checks need clang and an MSVC linker. `CEL_CLANG` selects clang. Limit Cargo build jobs with `-j 2` when build memory is constrained. That is separate from the number of test threads.

## Verify documentation examples

1. Run from the directory specified by the example and match module declaration to filename.
2. Use `--check` for preparation, then run and inspect the language value, stdout, and process exit status. For a resident actor, verify that a follow-up call sees committed state.
3. Use `CEL_BACKEND_OBSERVABILITY=1` to record the backend and frame representation. Build and run the actual native artifact when testing linking.
4. Exercise real networking and signed deployment after preflight. Capture the observed result and any platform-specific line endings.
5. Record the commit, environment, tools, commands, and output needed for reproduction.

## Performance and reproduction

Choose a workload from the [benchmark index](../../tests/performance/README.md). Identify where time is measured and whether it includes preparation, queueing, encoding, network traffic, and sampling.

| Workload | Report |
| --- | --- |
| [Many senders, one mailbox](../../tests/performance/actor-hot-room.py) | Workers, send rate, completed throughput, probe count, queue window, and P50/P99. |
| [Tables and timers](../../tests/performance/run-table-timer.ps1) | Table type, cardinality, hotspots, workload mix, cancellations or expiries, and working-set delta. |
| [Web Observer](../../tests/performance/README.md#web-observer) | Sampling mode and interval, actor and table counts, and concurrent work. |
| [Historical CRUD](../../tests/performance/measure/README.md) | Revision, backend, warmup, operation mix, and raw samples. Use the matching historical CLI when a script expects `--fuel`. |

CI smoke tests catch functional and coarse performance regressions. To compare throughput and tails, control machine, backend, and concurrency and retain raw results. Record RSS, logical bytes, and `fuelUsed` as separate measurements.

## Release 1.0 acceptance

The [HTTP/JSON reference service](../../examples/http-service/README.md) covers managed and eligible native execution, requests, connection lifetime, and shutdown. Validate health checks, body and header limits, actual TCP/TLS, worker supervision, cleanup, signed live updates, and node discovery and routing. Verify that unpacked artifacts run on the target, diagnostic output is usable, and listeners are released after shutdown. The [backend contract](../architecture/执行器共同约束与后端契约.md) and [CLI reference](../guide/cli.md) set the supported scope.
