# A supervised .cer connection pool with multiplexed waits

Run this functional test against a real TCP peer.

```powershell
cargo build -p cel --locked --offline
node examples/supervised-pool/smoke.cjs target/supervised-pool-check
```

The script starts an echo peer that uses a four-byte frame length, then runs the .cer client with `cel run-project`. The test exercises protocol behavior. Throughput measurements, latency percentiles and the full test suite are outside its scope.

| File | Responsibility |
| --- | --- |
| net/connection.cer | One actor per connection. Opens the connection, validates leases, reads and writes frames with deadlines, and disconnects after an error. |
| net/pool.cer | Opens connections on demand up to the pool limit, issues and accepts returned leases, reaps idle connections, supervises workers and drains the pool. |
| app.cer | Issues two requests, selects the first reply, replaces a failed worker, reconnects after a timeout and shuts down the pool. |

The pool accepts a capacity from 1 to 16. `Init` sets the endpoint, connection timeout and idle TTL. `Checkout` opens a connection as needed or waits for the supervised connection to become ready. The returned lease identifies the pool and slot and holds a monotonically increasing token and a worker reference. When all slots are taken, the pool immediately returns `Err`. It does not keep a pool actor turn waiting for a lease to return. Ref mailboxes, actor and I/O limits, and the overall request budget still bound concurrency.

Submit work with `try_request(lease.worker,Connection::Exchange(lease.token,packet,timeout))`. The write and read each have their own timeout. Together they can exceed a single timeout interval. A connection failure or timeout invalidates the stream. The next `Grant` reconnects using the configured endpoint. The application decides whether to retry the business operation. Return a lease with `Pool::Checkin`. The release message is queued after earlier work, and the old token then expires. The pool rejects foreign leases, duplicate returns and stale tokens. Clients must return leases themselves. Losing a lease does not trigger automatic reclamation.

`ReapIdle` uses the service's monotonic clock to identify idle, unleased connections. It removes their supervision and closes their resources. A subsequent checkout can recreate them. The caller triggers housekeeping explicitly. `Drain` stops issuing leases and disables supervised restarts while allowing outstanding leases to finish and return. `Close` returns `Err` while leases are outstanding and removes all child specifications once the pool has drained. If the service exceeds its shutdown grace period, the existing forced cleanup still applies.

The test takes the fast reply first and later receives the other result. It verifies pool exhaustion, stale-lease rejection, reclamation of two idle connections, replacement of a crashed actor, rejection of the old actor address, reconnection after a timeout and suppression of permanent-child restarts during draining. The peer accepts and closes five connections. Each application message (`slow`, `fast`, `late` and `fresh`) arrives once.

The example provides reusable .cer modules for the managed runtime. Business routing, a general select expression over arbitrary awaits, automatic expiry of lost leases, production connection health checks, a native actor/async backend and cross-machine validation are outside this example.
