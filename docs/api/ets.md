# 模块 `ets`

对齐 Erlang ETS 的四类进程共享行表（`set` / `ordered_set` / `bag` / `duplicate_bag`）。

整行存储完整的 `struct` 或 `tuple` 对象（主键位于行内），支持复合元组主键、动态 `Term` 列、
编译期字段下标 `#StructType.field`、同键无写锁原子计数与标量列更新，以及分片内就地过滤下推。

## 导出函数

### `ets:new/3`

```cer
new(kind: String, schema: String, keypos: u64): Result<u64, String>
```

按类型（`set`/`ordered_set`/`bag`/`duplicate_bag`）、列模式和 0-based 主键列下标建表。

### `ets:new_set/2`

```cer
new_set(schema: String, keypos: u64): Result<u64, String>
```

创建无界 `EtsSet` 分片哈希行表。

### `ets:new_ordered_set/2`

```cer
new_ordered_set(schema: String, keypos: u64): Result<u64, String>
```

创建无界 `EtsOrderedSet` 分区有序行表。

### `ets:new_bag/2`

```cer
new_bag(schema: String, keypos: u64): Result<u64, String>
```

创建无界 `EtsBag` 同键去重行表。

### `ets:new_duplicate_bag/2`

```cer
new_duplicate_bag(schema: String, keypos: u64): Result<u64, String>
```

创建无界 `EtsDuplicateBag` 允许重复行表。

### `ets:new_tuple_key/3`

```cer
new_tuple_key(kind: String, schema: String, key_cols: Vec<u64>): Result<u64, String>
```

创建支持复合元组主键的 ETS 行表。

### `ets:close/1`

```cer
close(table: u64): Result<bool, String>
```

### `ets:len/1`

```cer
len(table: u64): Result<u64, String>
```

### `ets:used_bytes/1`

```cer
used_bytes(table: u64): Result<u64, String>
```

### `ets:clear/1`

```cer
clear(table: u64): Result<u64, String>
```

### `ets:delete_all_objects/1`

```cer
delete_all_objects(table: u64): Result<u64, String>
```

### `ets:set_access/2`

```cer
set_access(table: u64, mode: String): Result<bool, String>
```

### `ets:register_name/2`

```cer
register_name(table: u64, name: String): Result<bool, String>
```

### `ets:whereis/1`

```cer
whereis(name: String): Result<Option<u64>, String>
```

### `ets:self_id/0`

```cer
self_id(): Result<u64, String>
```

### `ets:owner_id/1`

```cer
owner_id(table: u64): Result<u64, String>
```

### `ets:set_heir/2`

```cer
set_heir(table: u64, heir: u64): Result<bool, String>
```

### `ets:give_away/2`

```cer
give_away(table: u64, new_owner: u64): Result<bool, String>
```

### `ets:safe_fixtable/2`

```cer
safe_fixtable(table: u64, fix: bool): Result<bool, String>
```

### `ets:insert/2`

```cer
insert(table: u64, object: Term): Result<bool, String>
```

### `ets:insert_new/2`

```cer
insert_new(table: u64, object: Term): Result<bool, String>
```

### `ets:insert_many/2`

```cer
insert_many(table: u64, objects: Vec<Term>): Result<u64, String>
```

### `ets:lookup/2`

```cer
lookup(table: u64, key: Term): Result<Option<Term>, String>
```

### `ets:lookup_versioned/2`

```cer
lookup_versioned(table: u64, key: Term): Result<Option<Term>, String>
```

### `ets:lookup_element/3`

```cer
lookup_element(table: u64, key: Term, col: u64): Result<Option<Term>, String>
```

### `ets:member/2`

```cer
member(table: u64, key: Term): Result<bool, String>
```

### `ets:count/2`

```cer
count(table: u64, key: Term): Result<u64, String>
```

### `ets:update_element/4`

```cer
update_element(table: u64, key: Term, col: u64, value: Term): Result<bool, String>
```

### `ets:update_counter/4`

```cer
update_counter(table: u64, key: Term, col: u64, delta: i64): Result<i64, String>
```

### `ets:update_counter_capped/6`

```cer
update_counter_capped(table: u64, key: Term, col: u64, delta: i64, threshold: i64, set_value: i64): Result<i64, String>
```

### `ets:update_counter_default/5`

```cer
update_counter_default(table: u64, key: Term, col: u64, delta: i64, default_row: Term): Result<i64, String>
```

### `ets:compare_exchange/3`

```cer
compare_exchange(table: u64, version: u64, object: Term): Result<bool, String>
```

### `ets:take/2`

```cer
take(table: u64, key: Term): Result<Option<Term>, String>
```

### `ets:delete/2`

```cer
delete(table: u64, key: Term): Result<bool, String>
```

### `ets:delete_object/2`

```cer
delete_object(table: u64, object: Term): Result<bool, String>
```

### `ets:first/1`

```cer
first(table: u64): Result<Option<Term>, String>
```

### `ets:last/1`

```cer
last(table: u64): Result<Option<Term>, String>
```

### `ets:next/2`

```cer
next(table: u64, key: Term): Result<Option<Term>, String>
```

### `ets:prev/2`

```cer
prev(table: u64, key: Term): Result<Option<Term>, String>
```

### `ets:range/4`

```cer
range(table: u64, from: Term, to: Term, limit: u64): Result<Vec<Term>, String>
```

### `ets:remove_range/3`

```cer
remove_range(table: u64, from: Term, to: Term): Result<u64, String>
```

### `ets:tab2list/1`

```cer
tab2list(table: u64): Result<Vec<Term>, String>
```

### `ets:insert_u64_4/5`

```cer
insert_u64_4(table: u64, c0: u64, c1: u64, c2: u64, c3: u64): Result<bool, String>
```

JIT 寄存器直通快速路径（`u64` 主键，零 `Term` 装箱）。

### `ets:lookup_element_u64/3`

```cer
lookup_element_u64(table: u64, key: u64, col: u64): Result<Option<u64>, String>
```

### `ets:update_counter_u64/4`

```cer
update_counter_u64(table: u64, key: u64, col: u64, delta: i64): Result<i64, String>
```

### `ets:update_element_u64/4`

```cer
update_element_u64(table: u64, key: u64, col: u64, value: u64): Result<bool, String>
```

### `ets:member_u64/2`

```cer
member_u64(table: u64, key: u64): Result<bool, String>
```

### `ets:delete_u64/2`

```cer
delete_u64(table: u64, key: u64): Result<bool, String>
```

### `ets:select_filter/3`

```cer
select_filter(table: u64, filter: String, limit: u64): Result<Vec<Term>, String>
```

下推过滤表达式在分片读锁内就地匹配。

### `ets:select_count_filter/2`

```cer
select_count_filter(table: u64, filter: String): Result<u64, String>
```

### `ets:select_delete_filter/2`

```cer
select_delete_filter(table: u64, filter: String): Result<u64, String>
```

## 类型化版本查询与分页扫描

- `lookup_versioned_row(table: u64, key: Term) -> Result<Option<VersionedRow>, String>`：返回强类型 `VersionedRow { version: u64, row: Term }`，调用方无需手动拆包即可配合 `compare_exchange(table, vr.version, next_row)` 实现无锁乐观并发更新。
- `select_page(table: u64, filter: String, limit: u64, cursor: u64) -> Result<SelectPage, String>`：返回 `SelectPage { rows: Vec<Term>, continuation: Option<u64> }`。首次传 `cursor = 0`，当 `continuation` 为 `Some(next)` 时继续传入 `next` 拉取下一页，返回 `None` 表示扫描完成。支持全部四种表（`set` / `ordered_set` / `bag` / `duplicate_bag`）。
