# Cel command-line reference

Use `cel.exe` on Windows and `cel` on Linux. Examples use `cel` throughout. Quote paths and source arguments according to your shell.

## Command index

| Commands | Purpose |
| --- | --- |
| `--help`, `--version` | Usage and executable version |
| [run](#run), [eval](#eval), [run-project](#run-project) | Execute a managed entry or check it |
| [shell](#shell), [serve](#serve), [serve-node](#serve-node) | Persistent session, actor, or distributed node |
| [new](#new), [get-deps](#get-deps), [check](#check) | Initialize a project, resolve dependencies, and type-check |
| [compile](#compile), [pack and escriptize](#pack-and-escriptize) | Write compiled modules and portable artifacts |
| [build and build-project](#build-and-build-project) | Link a standalone executable |
| [emit-mir and emit-llvm](#emit-mir-and-emit-llvm) | Inspect intermediate code |
| [test](#test), [fmt](#fmt), [lsp](#lsp), [doc](#doc) | Test, format, edit, and document |
| [release and upgrade](#release-and-upgrade), [publish](#publish), [node](#node-and-cel-noded) | Prepare signed releases and manage nodes |

## Source execution and sessions

### run

```text
cel run FILE.cer [OPTIONS] [-- APP_ARGS...]
cel run FILE.cpl|FILE.cps [OPTIONS] [-- APP_ARGS...]
cel run - [OPTIONS] [-- APP_ARGS...]
cel run FILE.cer --actor NAME --handler NAME_OR_ID [--arg CONSTANT]...
```

Source normally runs `main/0`. Use `-` to read a complete UTF-8 program from stdin. Bundles use their packaged entry and modules. A single actor invocation starts with fresh state. Use `--check` to verify the selected entry. An application reads strings after `--` through `application:args()`.

### eval

`cel eval '21 * 2' --json` runs a snippet and returns its last expression. `cel eval --stdin` takes a fragment from stdin. Add `--program` for full declarations and `main/0`, optionally with actor and handler selection. Suspension is normally inferred. `--async` is a snippet compatibility option.

### run-project

`cel run-project ROOT_DIR ENTRY_MODULE [OPTIONS] [-- APP_ARGS...]` resolves module roots, dependencies, and the standard library, then executes the entry module's `main/0`. A new template runs with `cel run-project my_app main --json`. Use `--service` for an application's trusted control entry.

### shell

Start `cel shell` and submit inputs ending in a period. Definitions, bindings, macros, and local actor instances persist. Use `--module-root DIR` to select the loading root and `--json` for NDJSON with request IDs. `--check` checks submissions and retains declarations used by later checks. See the [Shell guide](Shell.md).

### serve

`cel serve FILE.cer --actor NAME` retains one instance and reads one `Handler(constants)` request per line from stdin. Replies are JSON lines. Use `:info`, `:stop`, or `:quit` to control the session. A signed candidate can be submitted with `:upgrade` when configured. `--check` can validate repeated `--request 'Handler(constants)'` entries without serving.

### serve-node

Start `cel serve-node FILE.cer --actor NAME` with a node identity, peer connection policy, authentication, export name, and one or more `--export-handler` values. It accepts network requests and prints node events and results. Use `--control-stdin` for local `:info`, `:stop`, and `:quit` commands. EOF on stdin does not stop it. See the [two-node example](../services/network.md#distributed-nodes).

### Common runtime options

| Option | Behavior |
| --- | --- |
| `--check`, `--json` | Verify an entry or request structured reports. Shell and persistent service commands use line-oriented events. |
| `--io-root DIR`, `--no-io` | Set the file I/O root, defaulting to the current directory, or disable file and network I/O. `--allow-io` is compatible with older invocations. |
| `--timeout-ms N` | Deadline in milliseconds. Ordinary async calls and Shell submissions default to 30 seconds. |
| `--memory-bytes N`, `--output-bytes N` | Logical memory and output budgets. RSS is a separate measurement. |
| `--max-depth N` | Managed call-depth limit, ordinarily 4096. |
| `--max-atoms N`, `--max-actors N`, `--mailbox-capacity N` | Atom table, actor group, and per-mailbox limits. Atom and actor defaults are 1,048,576. The default item count per mailbox is unbounded. |
| `--grace-ms N` | Shutdown grace period, default 5000 ms, from 1 to 600000 ms. |
| `--service`, `--control-handler Actor::Handler` | Set up a long-running entry and its named control handlers. |
| `--request-timeout-ms N` | Business request deadline including queueing. Defaults to 30000 ms. |
| `--service-status-ms N` | Periodic status on stderr, 100 to 60000 ms when enabled. |
| `--observer IP:PORT` | Start Web Observer. Use port zero for OS allocation. Use `observer:stop()` to close the current VM's listener. |
| `--native-segments DIR`, `--native-segments-mode strict\|preferred` | Prepare managed LLVM segments, with optional fallback during preparation. |
| `--schema-version N` | Positive `u32` contract version. Default 1. Distributed callers and servers must agree. |

`--fuel` in historical scripts no longer parses. `fuelUsed` remains an execution statistic. Use `--module-root`, `CEL_CODE_PATH`, or `UCELL_CODE_PATH` for search paths.

### Node, admission, and signed extension options

Named Shell sessions and selected full-program entries accept node options. `run-project` currently rejects them. Non-Shell nodes explicitly select `--connect PEER` or `--accept PEER` and either `--local-dev` or `--cookie-env VAR`.

| Options | Behavior |
| --- | --- |
| `--node NAME@HOST`, `--discovery IP:PORT`, `--peer-discovery IP:PORT` | Own identity and local/remote discovery. Local defaults to `127.0.0.1:45369`. |
| `--node-listen IP:PORT`, `--node-advertise IP:PORT` | Business listener, default `127.0.0.1:0`, and advertised address. |
| `--node-timeout-ms`, `--node-heartbeat-ms`, `--node-dead-ms` | Setup, heartbeat, and inactivity defaults of 30000, 5000, and 20000 ms. |
| `--node-reg-retry-ms`, `--node-reg-retry-max-ms` | Local registration retry defaults of 100 and 5000 ms. |
| `--no-node-reconnect`, `--node-reconnect-ms`, `--node-reconnect-max-ms`, `--node-reconnect-attempt-ms` | Disable reconnect or tune its initial delay, maximum delay, and attempt deadline. Defaults 100, 5000, and 500 ms. |
| `--node-credit-frames`, `--node-credit-bytes` | Receive credit defaults to 64 frames and 4 MiB. |
| `--node-batch-messages`, `--node-batch-bytes` | Write batching defaults to 8 messages and 1 MiB. |
| `--export NAME`, `--export-handler NAME`, `--max-requests N`, `--control-stdin` | Public service name, allowed handlers, stop-after count, and local control. |
| `--spawn-bundle FILE.cpr`, `--spawn-trust ID=PUBFILE`, `--spawn-allow ENTRY` | Trusted remote spawn packages, keys, and allowed entries. |
| `--spawn-min-counter N`, `--spawn-capacity N` | Minimum signed spawn counter and live root capacity. Defaults 1 and 32. |
| `--upgrade-bundle FILE.cpr`, `--upgrade-trust ID=PUBFILE`, `--upgrade-entry ENTRY`, `--upgrade-min-counter N`, `--upgrade-spawn` | Select a signed candidate, trusted keys, entry, counter floor, or installed spawn pool for supported service entries. |

## Project and compiler tools

### new

`cel new NAME [--json]` creates a project at an unused path. It derives the application name from the final path segment, replacing hyphens with underscores. The initial files are `cel.config`, `src/main.cer`, and `src/math.cer`.

### get-deps

`cel get-deps [DIR] [--update|-u] [--json]` resolves path and Git dependencies. It reuses the pinned commits unless update mode is requested. Reports include `fetched`, `updated`, `cached`, `local`, and `lockFile`.

### check

`cel check [DIR|FILE] [--force] [--json]` checks the current project, a directory, or a standalone module. Project results include `total`, `checked`, and `cached`. Force a fresh project check with `--force`. Use `cel run FILE --check --json` for detailed single-entry source diagnostics.

### compile

`cel compile [DIR] [--out-dir DIR] [--debug-info] [--deterministic] [--force] [--verbose] [--json]` writes versioned `.ccm` modules. Debug mode includes source coordinates. Deterministic mode omits source path metadata. Cache hits can still involve linking and validation.

### pack and escriptize

`cel pack [DIR] [--out FILE.cpl] [--json]` and `cel escriptize [DIR] [--out FILE.cps] [--json]` validate the entry and bundle source modules. Scripts honor `escript_name` and generate a launcher where applicable. Run either artifact with `cel run PACKAGE`. Projects that use platform NIFs run through `run-project`.

### build and build-project

```text
cel build FILE.cer [OUTPUT]
cel build [DIR] [--out OUTPUT] [--json]
cel build-project ROOT_DIR ENTRY_MODULE OUTPUT
```

The file form defaults to an adjacent `.exe` or `.out`. The directory form uses project configuration and defaults to `dist/`. Provide clang and a platform linker. Standalone AOT supports the synchronous profile. Managed entries provide actors, nodes, and service behavior.

### emit-mir and emit-llvm

`cel emit-mir FILE.cer` writes MIR to stdout. `cel emit-llvm FILE.cer [OUTPUT.ll]` emits LLVM IR, defaulting to stdout. Use `build` to perform target linking.

### test

`cel test [PATH] [--filter PATTERN] [--no-io] [--timeout-ms N] [--memory-bytes N] [--json]` runs zero-argument `test_*` and `*_test` entries, falling back to `main` when applicable. Reports include backend, elapsed time, and failures.

### fmt

`cel fmt FILE.cer|- [--check]` formats to stdout. Check mode exits 0 when identical, 1 for a difference or unreadable input, and 2 for invalid arguments. The formatter preserves comments, literals, token boundaries, and source line count.

### lsp

`cel lsp [--root DIR]` starts a stdio language server using JSON-RPC and `Content-Length` framing. It supports diagnostics, completion, definition navigation, and document symbols.

### Observer metrics endpoints

The authenticated Observer serves Prometheus text at `GET /metrics` and corresponding JSON schema version 1 at `GET /metrics.json`. Authenticate with `Authorization: Bearer <token>` or `?token=<token>`. Metrics cover mailbox backlog, scheduling, CPU, waits, I/O, actor and table sizes, and RSS.

### doc

`cel doc [DIR] [--out OUT_DIR] [--json]` generates Markdown from exported signatures and `//!` and `///` comments. In this repository, run `cel doc stdlib/std --out docs/api --json`.

## Releases and node management

### release and upgrade

```text
cel release [DIR] [--key FILE|--dev-key] [--from OLD] [--key-id ID] [--counter N] [--out FILE.cpr] [--batch BATCH.conf] [--check] [--json]
```

`upgrade` shares the implementation. The tool validates the candidate against an earlier snapshot, signs `dist/<app>-v<vsn>-r<counter>.cpr`, and optionally submits a batch. `--check` stops before signing or remote submission. It may update build caches. The report currently labels this command `upgrade`.

### Bundle sign and bundle verify

```text
cel bundle sign DIR TARGET KEY_FILE KEY_ID COUNTER OUTPUT.cpr
cel bundle verify FILE.cpr KEY_ID PUBLIC_KEY_FILE MIN_COUNTER
```

The input directory contains `cel.toml` and regular files. Signing rejects symlinks and creates a new output. Keep signing keys outside the input. Keys use 32 raw bytes or 64 ASCII hex digits. Verification reports the target, ABI, content root, and entries after checking trust and the counter.

### publish

```text
cel publish serve NODE.conf [--check] [--max-atoms N]
cel publish apply BATCH.conf [--check]
cel publish request BATCH.conf NODE EXPORT ENTRY 'Handler(constants)' --bundle FILE.cpr --schema-version N
```

`serve` starts a publish node and `apply` coordinates a batch. Check mode validates files, signatures, and plans before connecting. `request` encodes a typed call. Read NDJSON event by event. See [signed releases](../deployment/hot-update.md).

### Node and cel-noded

`cel node names DISCOVERY_IP:PORT [LIMIT]` lists registered nodes. `cel node lookup DISCOVERY_IP:PORT NAME@HOST` resolves one node. Results include identity, address, generation, and lease. The default list limit is 128 and the query deadline is five seconds.

`cel-noded [--listen IP:PORT] [--allow-remote-queries] [--check]` runs the discovery registry. It binds `127.0.0.1:45369` by default. Check mode validates without binding. Distributed actor requests use a separate connection.

## Automation output and environment variables

Managed JSON reports carry `ok`, `exitCode`, `result`, `stdout`, `diagnostics`, `checkedOnly`, `resultType`, and `stats`. Integers are decimal strings and variants are objects. A business `Err` can be a successful execution. Read `result.value` for the business outcome.

`CEL_CODE_PATH` and `UCELL_CODE_PATH` append module paths. `CEL_CLANG` selects clang. `CEL_VALUE_RUNTIME_LIBRARY` selects the value library. `CEL_NATIVE_CACHE` and `CEL_NATIVE_CACHE_MAX` control native segment caching. `CEL_BACKEND_OBSERVABILITY=1` adds backend and frame details. See the [embedding guide](../embedding/README.md).
