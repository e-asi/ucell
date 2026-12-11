# 模块 `ets`

对齐 Erlang ETS 的四类进程共享行表（`set` / `ordered_set` / `bag` / `duplicate_bag`）。

整行存储完整的 `struct` 或 `tuple` 对象（主键位于行内），支持复合元组主键、动态 `Term` 列、
编译期字段下标 `#StructType.field`、同键无写锁原子计数与标量列更新，以及分片内就地过滤下推。

## 导出类型

### `struct VersionedRow`

```cer
struct VersionedRow { version: u64, row: Term }
```

`lookup_versioned_row/2` 的类型化返回行：显式拆出单调版本号与整行 `Term`。

### `struct SelectPage`

```cer
struct SelectPage { rows: Vec<Term>, continuation: Option<u64> }
```

`select_page/4` 的分页返回结果：`continuation` 为 `None` 表示已扫描完表。

### `struct Info`

```cer
struct Info { size: u64, used_bytes: u64, owner: u64 }
```

行数、负载字节和表主。三个读数分别读取，并发写入时可能来自不同瞬间。

### `struct Continuation`

```cer
struct Continuation { table: u64, filter: String, limit: u64, position: u64 }
```

公开的 ets:select 调用与 select_rows 同义，select 在 Cel 表达式中也用于异步等待。
当前查询的过滤条件、每页上限和下一页位置。游标属于原表。

### `struct Page`

```cer
struct Page { rows: Vec<Term>, next: Option<Continuation> }
```

匹配行和可选后续查询。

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

### `ets:lookup_versioned_row/2`

```cer
lookup_versioned_row(table: u64, key: Term): Result<Option<VersionedRow>, String>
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

### `ets:select_page/4`

```cer
select_page(table: u64, filter: String, limit: u64, cursor: u64): Result<SelectPage, String>
```

### `ets:select_count_filter/2`

```cer
select_count_filter(table: u64, filter: String): Result<u64, String>
```

### `ets:select_delete_filter/2`

```cer
select_delete_filter(table: u64, filter: String): Result<u64, String>
```

### `ets:foldl/3`

```cer
foldl<A>(f: Fn<Term, A, A>, initial: A, table: u64): Result<A, String>
```

从 tab2list 返回的首行到末行累加。表关闭或无权读取时返回 Err。

### `ets:foldr/3`

```cer
foldr<A>(f: Fn<Term, A, A>, initial: A, table: u64): Result<A, String>
```

反向遍历 tab2list 返回的行，空表返回 initial。

### `ets:info/1`

```cer
info(table: u64): Result<Info, String>
```

获取表的基本信息，遵循现有表访问权限。

### `ets:info/2`

```cer
info(table: u64, item: atom): Result<u64, String>
```

单独读取 size、used_bytes 或 owner，未知项目返回 Err。字节数使用 Cel 的统计单位。

### `ets:select_rows/2`

```cer
select_rows(table: u64, filter: String): Result<Vec<Term>, String>
```

按 Cel 行过滤表达式返回所有匹配行。* 匹配任意行，列条件使用已有 select_filter 语法。

### `ets:select_rows/3`

```cer
select_rows(table: u64, filter: String, limit: u64): Result<Page, String>
```

读取第一页。limit 为零返回 Err。

### `ets:select_rows/1`

```cer
select_rows(cursor: Continuation): Result<Page, String>
```

继续读取同一查询。扫描期间的并发更新采用底层 select_page 的可见性。

### `ets:match_object/2`

```cer
match_object(table: u64, pattern: Term): Result<Vec<Term>, String>
```

在动态元组、列表与 Map 中递归匹配。'_' 匹配任意值，'$0'、'$1' 等变量的重复出现要求值相同。
Map 模式只要求列出的键存在。返回完整行。

### `ets:matches_object/2`

```cer
matches_object(pattern: Term, value: Term): Result<bool, String>
```

判断一个动态值是否满足 match_object 的模式。

### `ets:is_match_variable/1`

```cer
is_match_variable(name: atom): bool
```

OTP 的变量名是 $ 加规范十进制数字。$0 是变量，$01 是普通 atom。

### `ets:bind_object/3`

```cer
bind_object(pattern: Term, value: Term, bindings: Map<atom, Binary>): Result<Option<Map<atom, Binary>>, String>
```

### `ets:bind_sequence/3`

```cer
bind_sequence(items: Vec<Heap<Term>>, value: Term, bindings: Map<atom, Binary>): Result<Option<Map<atom, Binary>>, String>
```

按字段顺序传递同一组变量绑定，遇到不匹配立即停止。
