# Network services and distributed nodes

## From bytes to a service

TCP provides a byte stream. Use bounded reads or framing such as `Packet2`, `Packet4`, and `Line`. Size the frame limit for the application. Handle timeouts, clean EOF, empty frames, and truncation separately. TLS adds a connection contract to the same stream. HTTP/1 applies separate limits and deadlines for headers and body. HTTP/2, HTTP/3, and WebSocket have their own session modules.

See the examples for [TCP](../../examples/tcp-service/README.md), [HTTPS](../../examples/https-client/README.md), and the [HTTP reference service](../../examples/http-service/README.md).

```sh
cel run examples/http-service/main.cer --allow-io --service --control-handler Server::Run --control-handler Worker::Run --request-timeout-ms 2000
```

The application configuration selects the address, TLS material, and connection policy. Pass application arguments after `--` and use the health endpoint to check readiness. The control handler owns its listener and supervisor. The request deadline includes time spent in the queue after admission. Socket reads and writes can have individual deadlines. Use `--service-status-ms` for periodic service status and `--observer` for browser diagnostics. `--io-root` sets the filesystem root for managed I/O. Verify paths, listener settings, connection ownership, and operation deadlines.

## Distributed nodes

Use three terminals on the same machine for the repository's remote Ref example. Start discovery, start the exported actor, then run the client.

```sh
cel-noded --listen 127.0.0.1:45369
```

```sh
cel serve-node examples/remote-ref/service.cer --actor Counter --export counter --export-handler Add --export-handler Echo --export-handler Merge --export-handler Total --export-handler Mirror --node beta@127.0.0.1 --accept alpha@127.0.0.1 --local-dev --max-requests 3
```

```sh
cel node names 127.0.0.1:45369
cel run examples/remote-ref/client.cer --node alpha@127.0.0.1 --connect beta@127.0.0.1 --local-dev --json
```

Peers resolve an export by node and name. Export each callable handler explicitly and match the actor schema at both ends. Remote replies are received selectively using a local ref. Encodable values can cross the link. Sockets and shared-table handles stay with their local runtime. Resolve the target again after disconnect or restart and handle deadlines for old requests. For a deployed topology, configure authentication, admission, reachability, and credentials independently of application TLS. See the [node communication design](../architecture/io-distribution.md).
