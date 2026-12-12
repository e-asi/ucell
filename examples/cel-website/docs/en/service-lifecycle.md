# A .cer service with startup arguments, socket handoff and graceful shutdown

This example drains an inbound service during shutdown. A companion [supervised connection pool](../supervised-pool/README.md) covers per-operation timeouts and waiting for several replies by Ref.

Run these commands from the repository root.

```powershell
cargo build -p cel --locked --offline
target/debug/cel.exe run-project examples/service-lifecycle app --allow-io --timeout-ms 600000 --grace-ms 5000 --json -- 127.0.0.1:4051 length
```

The arguments after `--` are strings passed to the application. Supply the listen address, the protocol (`length` or `line`), and optionally the number of milliseconds before automatic shutdown. Zero means wait for an external notification. The example starts two workers by default and parses arguments once at startup. The same program accepts different arguments without source edits or a service-specific wrapper command. Use a numeric IP address and port. See the [JSON service example](../json-service/README.md) for a DNS client.

```powershell
# Use the line protocol and request shutdown after three seconds
target/debug/cel.exe run-project examples/service-lifecycle app --allow-io --timeout-ms 30000 --grace-ms 5000 --json -- 127.0.0.1:4051 line 3000
```

Requests and replies follow the original JSON accumulator protocol. The optional `delay_ms` field accepts up to 2000 milliseconds. For example, send `{"add":3,"delay_ms":1100,"echo":["你好",true]}` to observe an in-flight request during shutdown.

At startup, the server creates the listener and hands control to the acceptor. The acceptor takes a stream, transfers it to a selected worker and sends the handling message after the handoff succeeds. Resources are reclaimed when their current controller exits. A previous controller can exit without closing a transferred resource. Only the current controller can initiate a transfer, and the socket must have no pending operation or result awaiting publication.

On Windows, Ctrl+C or Ctrl+Break signals shutdown. An application can send the same notification with `std::process::request_shutdown()`. The notification wakes `wait_shutdown()` in the main function. The server stops accepting connections and closes the listener. Workers finish and write replies for complete requests they have already started. A `Done` message acts as a barrier so the queues can drain before the actors stop. Idle reads and reads waiting for the rest of a frame use `*_or_shutdown`, which closes the stream and returns `None` on shutdown. Ordinary writes can finish.

The default `--grace-ms` is 5000. Expiry produces `E_SHUTDOWN_TIMEOUT`, cancels remaining calls and cleans up resources. The overall `--timeout-ms` deadline still applies, so choose an appropriate value for a long-running service. The drain sequence runs in the .cer application. A direct `Service::shutdown` or an external forced termination closes the service immediately and can bypass that cleanup sequence. The system signal integration described by this example covers the Windows console. Linux signals and their acceptance tests were outside its scope.

Each long-lived connection occupies an actor turn in the fixed worker pool. Actor and mailbox capacity constrain the number of connections. This example covers managed execution. Database recovery, a native actor/async backend and general-purpose multiplexed selection are outside its scope.

Run the functional smoke test from the repository root.

```powershell
node examples/service-lifecycle/smoke.cjs target/service-lifecycle-check
```

The test passes real command-line arguments, including spaces, Unicode, strings that resemble options and empty strings. It checks both protocols, closing an incomplete frame, finishing a response across shutdown, releasing the port and exiting when the grace period expires. Application-triggered timed shutdown generates the notification. Console keystrokes, performance sampling and the full test suite are outside this check.
