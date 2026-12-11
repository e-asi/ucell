# 模块 `zset_table`

Redis 风格有序集合共享表（`zset_table`）。

独立于 4 张核心 Erlang ETS 表，专用于排行榜、优先级队列和分数区间查询。
支持 O(1) 分数查询、O(log N) 增删改与分数区间扫描，以及访问控制、命名注册、heir 继承与 give_away 移交。

## 导出函数

### `zset_table:new/2`

```cer
new(max_entries: u64, max_bytes: u64): Result<u64, String>
```

创建成员数和逻辑字节数均有上限的有序评分表。

### `zset_table:close/1`

```cer
close(table: u64): Result<bool, String>
```

由所有者关闭表，使原句柄和已登记的名称失效。

### `zset_table:size/1`

```cer
size(table: u64): Result<u64, String>
```

返回目前登记的条目数。

### `zset_table:zcard/1`

```cer
zcard(table: u64): Result<u64, String>
```

返回当前表中不同成员的数量，与 size/1 相同。

### `zset_table:used_bytes/1`

```cer
used_bytes(table: u64): Result<u64, String>
```

返回表为数据负载记账的逻辑字节数。

### `zset_table:clear/1`

```cer
clear(table: u64): Result<u64, String>
```

删除表内所有条目，返回实际删除的数量，表句柄仍然有效。

### `zset_table:set_access/2`

```cer
set_access(table: u64, mode: String): Result<bool, String>
```

由所有者设置表的访问模式，可取 public、protected 或 private。

### `zset_table:register_name/2`

```cer
register_name(table: u64, name: String): Result<bool, String>
```

为表登记域内名称。名称已被占用时返回 false。

### `zset_table:lookup_name/1`

```cer
lookup_name(name: String): Result<Option<u64>, String>
```

按名称查找同一运行域内的表句柄，未登记时返回 None。

### `zset_table:self_id/0`

```cer
self_id(): Result<u64, String>
```

返回当前 Actor 的域内所有者 ID，可用于表的继承与移交。

### `zset_table:owner_id/1`

```cer
owner_id(table: u64): Result<u64, String>
```

返回当前拥有此表的 Actor ID。

### `zset_table:set_heir/2`

```cer
set_heir(table: u64, heir: u64): Result<bool, String>
```

指定所有者退出时接管表的 Actor，传入 0 可清除继承者。

### `zset_table:give_away/2`

```cer
give_away(table: u64, new_owner: u64): Result<bool, String>
```

将所有权立即移交给同一运行域内的另一活跃 Actor。

### `zset_table:zadd/3`

```cer
zadd(table: u64, member: Binary, score: f64): Result<bool, String>
```

设置成员的分数。新成员返回 true，更新已有成员返回 false。

### `zset_table:zincrby/3`

```cer
zincrby(table: u64, member: Binary, delta: f64): Result<f64, String>
```

将成员的分数增加 delta 并返回新分数，缺少的成员从零开始。

### `zset_table:zscore/2`

```cer
zscore(table: u64, member: Binary): Result<Option<f64>, String>
```

读取成员的分数，成员不存在时返回 None。

### `zset_table:zrem/2`

```cer
zrem(table: u64, member: Binary): Result<bool, String>
```

删除指定成员并返回是否实际删除。

### `zset_table:zrank/2`

```cer
zrank(table: u64, member: Binary): Result<Option<u64>, String>
```

返回成员按分数升序排列的零基排名，不存在时返回 None。

### `zset_table:zrevrank/2`

```cer
zrevrank(table: u64, member: Binary): Result<Option<u64>, String>
```

返回成员按分数降序排列的零基排名，不存在时返回 None。

### `zset_table:zrange/3`

```cer
zrange(table: u64, start: u64, stop: u64): Result<Vec<{Binary, f64}>, String>
```

按升序返回零基排名闭区间 [start, stop] 内的成员及其分数。

### `zset_table:zrevrange/3`

```cer
zrevrange(table: u64, start: u64, stop: u64): Result<Vec<{Binary, f64}>, String>
```

按降序返回零基排名闭区间 [start, stop] 内的成员及其分数。

### `zset_table:zrange_by_score/4`

```cer
zrange_by_score(table: u64, min_score: f64, max_score: f64, limit: u64): Result<Vec<{Binary, f64}>, String>
```

按分数升序返回闭区间 [min_score, max_score] 内的成员及分数，最多 limit 项。
