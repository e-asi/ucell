# 模块 `cache_table`

Redis 风格高性能分片缓存表（`cache_table`）：支持毫秒 TTL 过期与 O(1) 采样近似 LRU 淘汰。

独立于 4 张核心 Erlang ETS 表；读路径仅持分片读锁并使用原子 Relaxed 更新访问时间戳，
写路径在达到条目或字节上限时自动按采样 LRU 淘汰最冷或已过期条目。

## 导出函数

### `cache_table:new/2`

```cer
new(max_entries: u64, max_bytes: u64): Result<u64, String>
```

创建按条目数和逻辑字节数限容的缓存表，达到容量时按采样 LRU 策略淘汰条目。

### `cache_table:close/1`

```cer
close(table: u64): Result<bool, String>
```

由所有者关闭表，使原句柄和已登记的名称失效。

### `cache_table:size/1`

```cer
size(table: u64): Result<u64, String>
```

返回目前登记的条目数。

### `cache_table:used_bytes/1`

```cer
used_bytes(table: u64): Result<u64, String>
```

返回表为数据负载记账的逻辑字节数。

### `cache_table:clear/1`

```cer
clear(table: u64): Result<u64, String>
```

删除表内所有条目，返回实际删除的数量，表句柄仍然有效。

### `cache_table:set_access/2`

```cer
set_access(table: u64, mode: String): Result<bool, String>
```

由所有者设置表的访问模式，可取 public、protected 或 private。

### `cache_table:register_name/2`

```cer
register_name(table: u64, name: String): Result<bool, String>
```

为表登记域内名称。名称已被占用时返回 false。

### `cache_table:lookup_name/1`

```cer
lookup_name(name: String): Result<Option<u64>, String>
```

按名称查找同一运行域内的表句柄，未登记时返回 None。

### `cache_table:self_id/0`

```cer
self_id(): Result<u64, String>
```

返回当前 Actor 的域内所有者 ID，可用于表的继承与移交。

### `cache_table:owner_id/1`

```cer
owner_id(table: u64): Result<u64, String>
```

返回当前拥有此表的 Actor ID。

### `cache_table:set_heir/2`

```cer
set_heir(table: u64, heir: u64): Result<bool, String>
```

指定所有者退出时接管表的 Actor，传入 0 可清除继承者。

### `cache_table:give_away/2`

```cer
give_away(table: u64, new_owner: u64): Result<bool, String>
```

将所有权立即移交给同一运行域内的另一活跃 Actor。

### `cache_table:put/3`

```cer
put(table: u64, key: Binary, value: Binary): Result<bool, String>
```

写入或替换不设过期时间的缓存值。

### `cache_table:put_ex/4`

```cer
put_ex(table: u64, key: Binary, value: Binary, ttl_ms: u64): Result<bool, String>
```

写入缓存并设置以毫秒计的存活时间，ttl_ms 为 0 表示不过期。

### `cache_table:get/2`

```cer
get(table: u64, key: Binary): Result<Option<Binary>, String>
```

读取尚未过期的缓存值，键缺失或已过期时返回 None。

### `cache_table:ttl/2`

```cer
ttl(table: u64, key: Binary): Result<Option<u64>, String>
```

返回剩余存活毫秒数。永不过期的条目返回 Some(0)，不存在或已过期的条目返回 None。

### `cache_table:persist/2`

```cer
persist(table: u64, key: Binary): Result<bool, String>
```

移除有效条目的过期时间，键缺失或已过期时返回 false。

### `cache_table:touch/2`

```cer
touch(table: u64, key: Binary): Result<bool, String>
```

刷新有效条目的最近访问时间以供 LRU 淘汰使用，保留原有过期期限。

### `cache_table:remove/2`

```cer
remove(table: u64, key: Binary): Result<bool, String>
```

删除指定键，返回是否实际移除了条目。

### `cache_table:evict_expired/2`

```cer
evict_expired(table: u64, budget: u64): Result<u64, String>
```

在扫描预算内主动清除至多 budget 个过期条目，返回实际清除数。

### `cache_table:stats/1`

```cer
stats(table: u64): Result<{u64, u64, u64, u64}, String>
```

返回 `{hits, misses, evictions, expirations}` 缓存统计四元组。
