# Standard library conventions

Module names match the case-sensitive filenames under `stdlib/std/`, without the `.cer` suffix. For example, `math:clamp(12, 0, 10)` returns `10`. Generate the signature index with `cel doc stdlib/std --out docs/api`. See the [system primitive signatures](../runtime-api/system-primitives.md) for the runtime boundary.

## Results, units, and resources

| Form | How to use it |
| --- | --- |
| `Option<T>` | Handle absence according to the specific lookup, parse, or slice contract. |
| `Result<T, String>` | Match success and failure or propagate with `?` to a compatible entry. Production retry depends on the operation's guarantees and business state. |
| `Result<Option<T>, String>` | Distinguish a value, absence, and a failed operation. A complete empty frame can be `Some`, while clean EOF can be `None`. |
| `_ms`, `_us`, and `max_bytes` | Pass the indicated units. Use a monotonic clock for durations and Unix time for exchangeable timestamps. |
| `u64` handle | Use the API for the corresponding table, socket, listener, lock, or atomic. Observe the runtime domain, owner, and close contract. |
| Suspending operation | The calling chain inherits its suspension effect. Actor initializers and standalone synchronous builds have their own effect boundaries. |

## Modules by use case

| Use case | Modules |
| --- | --- |
| Collections | `lists`, `list`, `maps`, `sets`, `ordsets`, `queue`, `stack`, `tree` |
| Outcomes | `option`, `result` |
| Text and paths | `string`, `filename`, `uri_string`, `re` |
| Binary and dynamic values | `binary`, `hex`, `base64`, `term`, and the [UCT format](../language/Term二进制格式.md) |
| Data and configuration | `json`, `config` |
| Numbers and time | `math`, `bigint`, `decimal`, `timer`, `time`, `calendar`, `rand` |
| I/O and codecs | `fs`, `zlib`, `zip`, `crypto`, and [network modules](../services/network.md) |
| OTP and diagnostics | `gen_server`, `supervisor`, `application`, `distributed`, `logger`, `debug`, `observer` |

## Shared state and resources

Use actor `state` for private business state and `process_dict` for instance-owned temporary values across turns. Use `table` for records shared in one domain and conditional updates. `ordered_set_table`, `bag_table`, `duplicate_bag_table`, `cache_table`, and `zset_table` have distinct ordering, duplicate, expiry, or ranking contracts. Use `atomic` for scalars and `mutex` or `glock` for turn-scoped mutual exclusion. Application invariants across resources may require an additional protocol.

Ordinary collections obey value semantics. Shared tables have a host-managed lifetime. Snapshotting, updates after sharing, messaging, and cleanup have their own costs and permissions. Transmit typed data between nodes and acquire new handles at the destination.

## Verify documentation and signatures

```sh
cel doc stdlib/std --out docs/api --json
cargo test --locked -p celc-project --test system_api_docs
```

The generator reads public source comments and signatures. The test compares documented system primitives with the compiler registry and checks native value ABI symbols.
