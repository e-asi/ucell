# Signed releases and live updates

## Choose a release path

| Scenario | Command |
| --- | --- |
| Sign a project release | `cel release DIR --key PRIVATE_KEY --key-id ID`. `upgrade` is a compatible alias. |
| Compare a candidate with a previous source tree | `cel release DIR --from OLD --check --json`. Check compilation, actor contracts, and the counter before signing. |
| Sign an already prepared directory | `cel bundle sign DIR TARGET PRIVATE_KEY ID COUNTER OUTPUT.cpr`. The directory has a `cel.toml`. |
| Verify a signed package offline | `cel bundle verify FILE.cpr ID PUBLIC_KEY MIN_COUNTER`. |
| Update a running local test instance | Start `cel serve` with `--upgrade-bundle`, `--upgrade-trust`, and `--upgrade-entry`, then enter `:upgrade`. |
| Watch a signed candidate in service mode | Use `cel run FILE --service` with the signed candidate options in the [CLI reference](../guide/cli.md#node-admission-and-signed-extension-options). |
| Coordinate multiple nodes and entries | `cel publish serve NODE.conf` and `cel publish apply BATCH.conf`. Use `publish request` to exercise a known contract. |

The standard source release target is `cel-source-v1`. The publisher holds the signing key and the runtime receives the trusted public key. A production entry plan commonly comes from `metadata/spawn-entries.txt`, listing source paths, actor types, exported handlers, instance counts, and I/O permissions. See the [entry template](../../examples/signed-hot-update/package/metadata/spawn-entries.txt).

## State compatibility and commit

1. Record the active schema, state fields, and public handlers. Check that clients and the candidate agree on their contracts.
2. In separately compiled native actor versions, keep a deleted field's position with `reserved` and append new fields. Bump the declared version and supply the applicable `code_change(OLD, old)` branch when migrating.
3. Run `release --check` against the old snapshot. Test successful and failed migration, old in-flight requests, new admissions, and candidate rejection.
4. Sign the candidate with a higher counter. The runtime verifies its signature and contract before committing at an eligible boundary.
5. Validate results from clients on both sides of the switch. Check release events, Observer, and real application calls.

Project releases store source snapshots and counters under `_build/releases/`. A project lock serializes local counter updates. To restore an earlier compatible implementation, publish it with a newer counter. Long waits, queue changes, and incompatible state formats can require a drain and restart. See [state migration](../guide/Shell.md#migrate-actor-state) and the [release design](../architecture/release-durability.md).

## Coordination configuration

Configuration files begin with `CEL-PUBLISH-NODE-1` or `CEL-PUBLISH-BATCH-1` and then contain `key=value` lines. Full-line comments begin with `#`. Paths resolve relative to the file. Repeat `trust`, `entry`, or `participant` once per item.

| Fields | Meaning |
| --- | --- |
| `node`, `cookie_env`, `bundle`, `trust` | Identity, credential environment variable, signed package, and a trusted `ID\|PUBLIC_KEY_FILE`. |
| `discovery`, `listen`, `advertise` | Discovery endpoint, listener, and reachable advertised address. |
| `setup_ms`, `minimum_counter` | Setup deadline and minimum release counter. Defaults are 30000 ms and 1. |
| `coordinator`, `coordinator_discovery` | Node-side identity and discovery endpoint of the authorized coordinator. |
| `scope`, `candidate`, `entry` | Update scope, candidate, and `ENTRY\|EXPORT\|INSTANCES`. Multiple instances use names such as `EXPORT.1`. |
| `exit_after_releases` | Stop the node after the requested number of releases. |
| `participant` | Batch member written as `NODE\|SCOPE\|DISCOVERY`. Match its configured identity and scope. |
| `drain_ms`, `request_ms`, `total_ms` | Batch limits default to 30000, 1000, and 60000 ms. The total covers both component limits. |

```sh
cel publish serve NODE.conf --check
cel publish apply BATCH.conf --check
```

Preflight uses existing files and trust material. A live run also needs working discovery, reachable endpoints, and credentials. Inspect the separate prepare, drain, and commit events when diagnosing failures. A test request supplies the intended entry, export, `--bundle`, and `--schema-version`. See the [batch project](../../examples/publish-batch/README.md).
