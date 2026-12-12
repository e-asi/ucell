# 模块 `duplicate_bag_table`

当前运行域的分片一键多值可重复表（ETS `duplicate_bag` 语义）。

同一个键可关联多个值，且允许完全相同的 `(key, value)` 重复出现。

## 导出函数

### `duplicate_bag_table:new/0`

```cer
new(): Result<u64, String>
```

创建按需增长的表，容量由可用内存决定。

### `duplicate_bag_table:new/2`

```cer
new(max_entries: u64, max_bytes: u64): Result<u64, String>
```

创建有条目数和逻辑字节数上限的 DuplicateBag 表，可重复保存相同的键值对。

### `duplicate_bag_table:close/1`

```cer
close(table: u64): Result<bool, String>
```

由所有者关闭表，使原句柄和已登记的名称失效。

### `duplicate_bag_table:size/1`

```cer
size(table: u64): Result<u64, String>
```

返回目前登记的条目数。

### `duplicate_bag_table:used_bytes/1`

```cer
used_bytes(table: u64): Result<u64, String>
```

返回表为数据负载记账的逻辑字节数。

### `duplicate_bag_table:clear/1`

```cer
clear(table: u64): Result<u64, String>
```

删除表内所有条目，返回实际删除的数量，表句柄仍然有效。

### `duplicate_bag_table:set_access/2`

```cer
set_access(table: u64, mode: String): Result<bool, String>
```

由所有者设置表的访问模式，可取 public、protected 或 private。

### `duplicate_bag_table:register_name/2`

```cer
register_name(table: u64, name: String): Result<bool, String>
```

为表登记域内名称。名称已被占用时返回 false。

### `duplicate_bag_table:lookup_name/1`

```cer
lookup_name(name: String): Result<Option<u64>, String>
```

按名称查找同一运行域内的表句柄，未登记时返回 None。

### `duplicate_bag_table:insert/3`

```cer
insert(table: u64, key: Binary, value: Binary): Result<bool, String>
```

追加插入 `(key, value)`，允许重复值。

### `duplicate_bag_table:lookup/2`

```cer
lookup(table: u64, key: Binary): Result<Vec<Binary>, String>
```

返回 `key` 下的全部值快照（含重复值）。

### `duplicate_bag_table:contains/3`

```cer
contains(table: u64, key: Binary, value: Binary): Result<bool, String>
```

判断 `(key, value)` 是否存在。

### `duplicate_bag_table:count/2`

```cer
count(table: u64, key: Binary): Result<u64, String>
```

返回 `key` 下关联的值个数（含重复值）。

### `duplicate_bag_table:delete_key/2`

```cer
delete_key(table: u64, key: Binary): Result<u64, String>
```

删除 `key` 及全部关联值，返回删除条数。

### `duplicate_bag_table:delete_object/3`

```cer
delete_object(table: u64, key: Binary, value: Binary): Result<u64, String>
```

删除所有匹配的 `(key, value)`（与 Erlang `ets:delete_object/2` 一致），返回删除条数。

### `duplicate_bag_table:self_id/0`

```cer
self_id(): Result<u64, String>
```

返回当前 Actor 的域内所有者 ID（同时登记为可接收表移交/继承的活跃 Actor）。

### `duplicate_bag_table:owner_id/1`

```cer
owner_id(table: u64): Result<u64, String>
```

返回当前表的所有者 Actor ID。

### `duplicate_bag_table:set_heir/2`

```cer
set_heir(table: u64, heir: u64): Result<bool, String>
```

设置继承 Actor（ETS `heir`）。创建者退出时表将自动移交给该继承者；传入 0 可清除继承者。

### `duplicate_bag_table:give_away/2`

```cer
give_away(table: u64, new_owner: u64): Result<bool, String>
```

立即将表的所有权移交给同域另一活跃 Actor（ETS `give_away`）。
