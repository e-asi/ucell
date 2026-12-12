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
| System | VM version and target, CPU and scheduler threads, process memory, uptime, ready queues, I/O, actors, atoms, tables, and resource limits. |
| Load Charts | Sampled process CPU, ready queues, resident memory, I/O rates and wait counts, plus CPU, parked state and local queues for the visible scheduler threads. |
| Memory Allocators | Live and peak memory, byte budgets, atom and reply data, and table payload. |
| Applications | Application versions and entry points, linked and dynamically loaded modules, supervisors and child actors, restart policies and counters. |
| Processes | Actor types, status, queues, call fuel, peak call memory and code versions. Open an actor to inspect its handler, deadline, stack, state field names and mailbox preview. |
| Ports | Protocol-driver handles, owners and parent handles, I/O driver limits and request counts, and the current Observer connection. |
| Sockets | TCP/TLS listeners and connections, descriptors, address families, endpoints, pending reads and writes, handshakes and buffers. |
| Table Viewer | Type, owner, access, entry counts, payload bytes, and paged previews. |
| Trace Overview | Optional recent lifecycle and message events, with a 512-event shared ring and loss counters. |
| Crash Dump | Capture a live snapshot of actors, tables and memory, or load a local `.dump` to inspect a crash location and backtrace. Download the report currently on screen to keep a copy. |
| Shell | Evaluate pure Cel expressions, functions and closures. Each submission can use bindings created earlier on the same browser connection. |

The web Shell has its own evaluation session. Call functions defined in that session or supported pure functions from `lists`, `maps`, `math`, and `string`. Each submission accepts up to 2048 bytes of source.

In Shell, enter the following lines one at a time. Submit each line with `Ctrl+Enter` (`⌘+Enter` on macOS) or the Run button. The second line captures the current value of `base`. The third calls the closure and returns `42`. Use the reset button to clear your session bindings. Reconnecting also starts a fresh session.

```cel
base = 2.
adjust = fn[base: i64](n: i64): i64 -> n + base end.
adjust(40).
```

In Processes, open an actor's details and select the call stack. The innermost frame appears first. When a handler suspends, the waiting-operation column shows the function it is waiting for. Once the actor finishes its message and becomes idle, its live stack is empty.

In Processes, press `/` to focus the search field. Enter an actor ID, registered name or type, and choose a status if needed. Click the message queue column to bring the largest backlogs to the top. The reset button clears the filters, restores ascending ID order, returns to the first page and focuses the search field. On sampling tabs, press `R` to refresh or Space to pause and resume when the cursor is outside an input field.

The browser has one in-flight query per connection. Sampling intervals are 1, 3, 5, or 10 seconds. Trends keep up to 90 points. Hidden pages disconnect sampling. Each connection can fetch an initial four-page burst, then at most one request every 250 ms. The service supports 16 clients.

Each page contains up to 48 rows. Actor and table directories page by ID by default. Set and Cache page by shard, OrderedSet by partition, and ZSet by rank. In Bag and DuplicateBag, enter the full key to see matching objects. Enter a text key directly as UTF-8, or select Hex and use two hexadecimal digits for each byte of a binary key. Both modes accept keys up to 768 bytes. Private tables show metadata only. Previews show up to 32 bytes of each key and value and report their original length. Live data can move between pages, and an empty page can still have a continuation. Payload size and process memory measure different quantities.
