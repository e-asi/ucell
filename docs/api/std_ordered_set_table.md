# 模块 `std_ordered_set_table`

当前运行域的有序共享表（ETS `ordered_set` 语义）。

底层按字节字典序维护，支持 `first`/`last`/`next`/`prev` 导航、
闭区间范围查询 `range`、前缀扫描 `prefix`、范围删除 `remove_range`、
版本化 CAS、原子计数器，以及权限控制（`public`/`protected`/`private`）和命名表注册。

## 导出函数

### `std_ordered_set_table:new__cel_arity_0/0`

```cer
new__cel_arity_0(): Result<u64, String>
```

### `std_ordered_set_table:new__cel_arity_2/2`

```cer
new__cel_arity_2(max_entries: u64, max_bytes: u64): Result<u64, String>
```

### `std_ordered_set_table:close/1`

```cer
close(table: u64): Result<bool, String>
```

创建者关闭有序表并使别名失效。

### `std_ordered_set_table:size/1`

```cer
size(table: u64): Result<u64, String>
```

返回当前表内条目数量。

### `std_ordered_set_table:used_bytes/1`

```cer
used_bytes(table: u64): Result<u64, String>
```

返回当前表已占用的逻辑键值字节数。

### `std_ordered_set_table:clear/1`

```cer
clear(table: u64): Result<u64, String>
```

清空全表并返回删除的条目数量。

### `std_ordered_set_table:set_access/2`

```cer
set_access(table: u64, mode: String): Result<bool, String>
```

设置访问权限："public"、"protected" 或 "private"（仅创建者可修改）。

### `std_ordered_set_table:register_name/2`

```cer
register_name(table: u64, name: String): Result<bool, String>
```

为有序表注册域内唯一名称（1..=128 字节）。名称已被占用返回 false。

### `std_ordered_set_table:lookup_name/1`

```cer
lookup_name(name: String): Result<Option<u64>, String>
```

按名称查找同域已注册的有序表句柄。

### `std_ordered_set_table:get/2`

```cer
get(table: u64, key: Binary): Result<Option<Binary>, String>
```

### `std_ordered_set_table:get_versioned/2`

```cer
get_versioned(table: u64, key: Binary): Result<Option<{u64, Binary}>, String>
```

### `std_ordered_set_table:put/3`

```cer
put(table: u64, key: Binary, value: Binary): Result<bool, String>
```

### `std_ordered_set_table:put_if_absent/3`

```cer
put_if_absent(table: u64, key: Binary, value: Binary): Result<bool, String>
```

### `std_ordered_set_table:compare_exchange/4`

```cer
compare_exchange(table: u64, key: Binary, version: u64, value: Binary): Result<bool, String>
```

### `std_ordered_set_table:remove/2`

```cer
remove(table: u64, key: Binary): Result<bool, String>
```

### `std_ordered_set_table:remove_if_version/3`

```cer
remove_if_version(table: u64, key: Binary, version: u64): Result<bool, String>
```

### `std_ordered_set_table:init_counter/3`

```cer
init_counter(table: u64, key: Binary, initial: i64): Result<bool, String>
```

### `std_ordered_set_table:get_counter/2`

```cer
get_counter(table: u64, key: Binary): Result<Option<i64>, String>
```

### `std_ordered_set_table:update_counter/3`

```cer
update_counter(table: u64, key: Binary, delta: i64): Result<i64, String>
```

### `std_ordered_set_table:first/1`

```cer
first(table: u64): Result<Option<{Binary, Binary}>, String>
```

返回字典序最小的键值对。

### `std_ordered_set_table:last/1`

```cer
last(table: u64): Result<Option<{Binary, Binary}>, String>
```

返回字典序最大的键值对。

### `std_ordered_set_table:next/2`

```cer
next(table: u64, key: Binary): Result<Option<{Binary, Binary}>, String>
```

返回严格大于 `key` 的最小键值对。

### `std_ordered_set_table:prev/2`

```cer
prev(table: u64, key: Binary): Result<Option<{Binary, Binary}>, String>
```

返回严格小于 `key` 的最大键值对。

### `std_ordered_set_table:range/4`

```cer
range(table: u64, start: Binary, stop: Binary, limit: u64): Result<Vec<{Binary, Binary}>, String>
```

返回 `start <= key <= end` 闭区间内最多 `limit` 条（最多 256 条 / 512 KiB）。

### `std_ordered_set_table:prefix/3`

```cer
prefix(table: u64, prefix: Binary, limit: u64): Result<Vec<{Binary, Binary}>, String>
```

返回以 `prefix` 为前缀的最多 `limit` 条（最多 256 条 / 512 KiB）。

### `std_ordered_set_table:remove_range/3`

```cer
remove_range(table: u64, start: Binary, stop: Binary): Result<u64, String>
```

删除 `start <= key <= end` 闭区间内的全部记录，返回删除条数。

### `std_ordered_set_table:self_id/0`

```cer
self_id(): Result<u64, String>
```

返回当前 Actor 的域内所有者 ID（同时登记为可接收表移交/继承的活跃 Actor）。

### `std_ordered_set_table:owner_id/1`

```cer
owner_id(table: u64): Result<u64, String>
```

返回当前表的所有者 Actor ID。

### `std_ordered_set_table:set_heir/2`

```cer
set_heir(table: u64, heir: u64): Result<bool, String>
```

设置继承 Actor（ETS `heir`）。创建者退出时表将自动移交给该继承者；传入 0 可清除继承者。

### `std_ordered_set_table:give_away/2`

```cer
give_away(table: u64, new_owner: u64): Result<bool, String>
```

立即将表的所有权移交给同域另一活跃 Actor（ETS `give_away`）。

