# 模块 `std_zset_table`

Redis 风格有序集合共享表（`zset_table`）。

独立于 4 张核心 Erlang ETS 表，专用于排行榜、优先级队列和分数区间查询。
支持 O(1) 分数查询、O(log N) 增删改与分数区间扫描，以及访问控制、命名注册、heir 继承与 give_away 移交。

## 导出函数

### `std_zset_table:new/2`

```cer
new(max_entries: u64, max_bytes: u64): Result<u64, String>
```

### `std_zset_table:close/1`

```cer
close(table: u64): Result<bool, String>
```

### `std_zset_table:size/1`

```cer
size(table: u64): Result<u64, String>
```

### `std_zset_table:zcard/1`

```cer
zcard(table: u64): Result<u64, String>
```

### `std_zset_table:used_bytes/1`

```cer
used_bytes(table: u64): Result<u64, String>
```

### `std_zset_table:clear/1`

```cer
clear(table: u64): Result<u64, String>
```

### `std_zset_table:set_access/2`

```cer
set_access(table: u64, mode: String): Result<bool, String>
```

### `std_zset_table:register_name/2`

```cer
register_name(table: u64, name: String): Result<bool, String>
```

### `std_zset_table:lookup_name/1`

```cer
lookup_name(name: String): Result<Option<u64>, String>
```

### `std_zset_table:self_id/0`

```cer
self_id(): Result<u64, String>
```

### `std_zset_table:owner_id/1`

```cer
owner_id(table: u64): Result<u64, String>
```

### `std_zset_table:set_heir/2`

```cer
set_heir(table: u64, heir: u64): Result<bool, String>
```

### `std_zset_table:give_away/2`

```cer
give_away(table: u64, new_owner: u64): Result<bool, String>
```

### `std_zset_table:zadd/3`

```cer
zadd(table: u64, member: Binary, score: f64): Result<bool, String>
```

### `std_zset_table:zincrby/3`

```cer
zincrby(table: u64, member: Binary, delta: f64): Result<f64, String>
```

### `std_zset_table:zscore/2`

```cer
zscore(table: u64, member: Binary): Result<Option<f64>, String>
```

### `std_zset_table:zrem/2`

```cer
zrem(table: u64, member: Binary): Result<bool, String>
```

### `std_zset_table:zrank/2`

```cer
zrank(table: u64, member: Binary): Result<Option<u64>, String>
```

### `std_zset_table:zrevrank/2`

```cer
zrevrank(table: u64, member: Binary): Result<Option<u64>, String>
```

### `std_zset_table:zrange/3`

```cer
zrange(table: u64, start: u64, stop: u64): Result<Vec<{Binary, f64}>, String>
```

### `std_zset_table:zrevrange/3`

```cer
zrevrange(table: u64, start: u64, stop: u64): Result<Vec<{Binary, f64}>, String>
```

### `std_zset_table:zrange_by_score/4`

```cer
zrange_by_score(table: u64, min_score: f64, max_score: f64, limit: u64): Result<Vec<{Binary, f64}>, String>
```

