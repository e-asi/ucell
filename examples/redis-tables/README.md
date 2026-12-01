# Redis-Style Shared Tables Example (`std_zset_table` & `std_cache_table`)

Demonstrates the two Redis-style shared tables built separately from the four lean Erlang ETS tables:

- **`std_zset_table`**: O(1) `zscore` + O(log N) `zadd`/`zincrby`/`zrem`/`zrange`/`zrevrange`/`zrange_by_score` leaderboard.
- **`std_cache_table`**: 64B cache-line-aligned sharded cache with read-lock-only `get()` LRU updates, monotonic millisecond TTL expiration (`put_ex`/`ttl`/`persist`/`evict_expired`), O(1) sampled approximate LRU eviction, and full ETS-style `set_access`/`register_name`/`set_heir`/`give_away`.

Run:

```bash
ucell run examples/redis-tables/main.cer
```
