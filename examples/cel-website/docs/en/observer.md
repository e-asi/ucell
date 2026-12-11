# Module loading and Web Observer

## Where modules load from

`run` and `serve` start with the entry file's directory. `run-project` uses its project root. Shell uses `--module-root DIR`, defaulting to the working directory. A dotted module such as `domain.math` maps to `domain/math.cer`. Append paths with `CEL_CODE_PATH` or `UCELL_CODE_PATH`. Separate paths with semicolons on Windows and colons on Linux. Packaged modules take precedence in a portable package, and the built-in library uses reserved names.

Static qualified references resolve at startup or on a Shell submission. In Shell, `load("peer").`, `reload().`, and `modules().` manage the session. The compatibility switches `-pa` and `-pz` are not handled by the current parser. See [CLI runtime options](cli.md#common-runtime-options).

## Deploy compiled modules and inspect metadata

```sh
cel compile . --out-dir cbin --debug-info --deterministic
cel shell --module-root cbin
```

The compiler writes `domain.math.ccm` for `domain.math`. Within a search directory, the loader tries `domain/math.cer` before the compiled module. Deploy every dependency needed by the entry. `--deterministic` omits build source paths, and `--force` ignores cache hits.

```cer
domain::math::module_info().
domain::math::module_info('exports').
domain::math::module_info('compile').
domain::math::module_info('debug_info').
```

`module_info/0` returns atom-keyed `Term` pairs. `module_info/1` returns one field or `Term::Nil`. Query the module, exports, functions, actor types, compile version and fingerprint, or declaration locations. Debug coordinates require `--debug-info`. The compiler reserves both reflection arities. It generates reflection for older UCM files and reports `cer` as the compile input for source entries.

## Load modules into a running VM

Each VM owns a search path and active module snapshot. `code:get_path`, `add_patha`, `add_pathz`, and `del_path` manage search order. `which` reports a path, `builtin:`, or `package:` origin. `is_loaded` and `all_loaded` query loaded code. `ensure_loaded` reuses an existing module when possible. `load_file` verifies the dependency graph before publishing a replacement. Failed loads leave the old version callable.

```cer
main(): Result<Term, String> ->
    code:apply('peer', 'calc', [3]).
```

The example assumes an exported `calc/1` in `peer`. `code:apply` takes atom names and `Vec<Term>` arguments. Loaded functions can run in the current actor frame, while first-use loading can suspend. Later dynamic calls see the new snapshot. Already linked calls can retain the old image. Actor updates follow the [signed release workflow](../deployment/hot-update.md).

## Start browser Observer

Submit a call in a running `cel shell`.

```cer
observer:start().
observer:start(9090).
observer:start(0).
```

The default listener is `127.0.0.1:8080`. Port zero lets the OS choose a free port. Open the complete returned URL, including its fragment, while the VM is running. Calling again with the current port or zero returns the existing URL. An unavailable or invalid port produces `Err`. After initial binding failure, retry with another port.

Use `observer:stop().` to close the current VM's Observer, including a listener started with `--observer`. `Ok(true)` means the browser connections are closed and the port has been released. `Ok(false)` means no Observer was listening. The Shell and application actors continue running. Starting Observer again generates a fresh access credential.

```sh
cel serve service.cer --actor Counter --observer 127.0.0.1:0
cel pack . --out dist/app.cpl
cel run dist/app.cpl --observer 127.0.0.1:8080
```

Startup writes the URL to stderr. The page loads over HTTP and authenticates its WebSocket using the fragment credential. Assets are embedded in the runtime and carried in portable packages that include `std.observer_assets`.

## Metrics and pagination

| Tab | View |
| --- | --- |
| System and Load Charts | VM version, target, CPU, memory, scheduler queues, I/O, uptime, and sampled trends. |
| Memory Allocators | Live and peak memory, byte budgets, atom and reply data, and table payload. |
| Applications and Processes | Versions, module lists, supervision, actor status, mailbox, call stack, and selected state metadata. |
| Ports and Sockets | Owner, protocol, driver state, addresses, pending operations, and buffers. |
| Table Viewer | Type, owner, access, entry counts, payload bytes, and paged previews. |
| Trace Overview | Optional recent lifecycle and message events, with a 512-event shared ring and loss counters. |

The browser has one in-flight query per connection. Sampling intervals are 1, 3, 5, or 10 seconds. Trends keep up to 90 points. Hidden pages disconnect sampling. Each connection can fetch an initial four-page burst, then at most one request every 250 ms. The service supports 16 clients.

Each page contains up to 48 rows. Actor and table directories page by ID. Set and Cache page by shard, OrderedSet by partition, and ZSet by rank. Bag and DuplicateBag accept a hexadecimal key. Private tables show metadata only. Previews show up to 32 bytes of each key and value and report their original length. Live data can move between pages, and an empty page can still have a continuation. Payload size and process memory measure different quantities.
