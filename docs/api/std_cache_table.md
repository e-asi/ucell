# 模块 `std_cache_table`

Redis 风格高性能分片缓存表（`cache_table`）：支持毫秒 TTL 过期与 O(1) 采样近似 LRU 淘汰。

独立于 4 张核心 Erlang ETS 表；读路径仅持分片读锁并使用原子 Relaxed 更新访问时间戳，
写路径在达到条目或字节上限时自动按采样 LRU 淘汰最冷或已过期条目。

## 导出函数

### `std_cache_table:new/2`

```cer
new(max_entries: u64, max_bytes: u64): Result<u64, String>
```

### `std_cache_table:close/1`

```cer
close(table: u64): Result<bool, String>
```

### `std_cache_table:size/1`

```cer
size(table: u64): Result<u64, String>
```

### `std_cache_table:used_bytes/1`

```cer
used_bytes(table: u64): Result<u64, String>
```

### `std_cache_table:clear/1`

```cer
clear(table: u64): Result<u64, String>
```

### `std_cache_table:set_access/2`

```cer
set_access(table: u64, mode: String): Result<bool, String>
```

### `std_cache_table:register_name/2`

```cer
register_name(table: u64, name: String): Result<bool, String>
```

### `std_cache_table:lookup_name/1`

```cer
lookup_name(name: String): Result<Option<u64>, String>
```

### `std_cache_table:self_id/0`

```cer
self_id(): Result<u64, String>
```

### `std_cache_table:owner_id/1`

```cer
owner_id(table: u64): Result<u64, String>
```

### `std_cache_table:set_heir/2`

```cer
set_heir(table: u64, heir: u64): Result<bool, String>
```

### `std_cache_table:give_away/2`

```cer
give_away(table: u64, new_owner: u64): Result<bool, String>
```

### `std_cache_table:put/3`

```cer
put(table: u64, key: Binary, value: Binary): Result<bool, String>
```

### `std_cache_table:put_ex/4`

```cer
put_ex(table: u64, key: Binary, value: Binary, ttl_ms: u64): Result<bool, String>
```

### `std_cache_table:get/2`

```cer
get(table: u64, key: Binary): Result<Option<Binary>, String>
```

### `std_cache_table:ttl/2`

```cer
ttl(table: u64, key: Binary): Result<Option<u64>, String>
```

### `std_cache_table:persist/2`

```cer
persist(table: u64, key: Binary): Result<bool, String>
```

### `std_cache_table:touch/2`

```cer
touch(table: u64, key: Binary): Result<bool, String>
```

### `std_cache_table:remove/2`

```cer
remove(table: u64, key: Binary): Result<bool, String>
```

### `std_cache_table:evict_expired/2`

```cer
evict_expired(table: u64, budget: u64): Result<u64, String>
```

### `std_cache_table:stats/1`

```cer
stats(table: u64): Result<{u64, u64, u64, u64}, String>
```

返回 `{hits, misses, evictions, expirations}` 缓存统计四元组。

