# 模块 `maps`

仿 Erlang `maps` 的纯 `.cer` 映射操作模块（100% 走 Cranelift JIT）。

## 导出类型

### `struct Iterator<K, V>`

```cer
struct Iterator<K, V> { pending: Vec<{K, V}> }
```

迭代器持有创建时的键值快照。迭代过程中不依赖原 Map 的生命周期。

## 导出函数

### `maps:new/0`

```cer
new<K, V>(): Map<K, V>
```

创建空 Map，对应 Erlang `maps:new/0`。

### `maps:size/1`

```cer
size<K, V>(m: Map<K, V>): u64
```

返回 Map 键数量，对应 Erlang `maps:size/1`。

### `maps:is_key/2`

```cer
is_key<K, V>(key: K, m: Map<K, V>): bool
```

判断键是否存在，对应 Erlang `maps:is_key/2`。

### `maps:find/2`

```cer
find<K, V>(key: K, m: Map<K, V>): Option<V>
```

查找键值，不存在返回 `None`，对应 Erlang `maps:find/2`。

### `maps:get/3`

```cer
get<K, V>(key: K, m: Map<K, V>, default_val: V): V
```

查找键值，不存在返回 `default_val`，对应 Erlang `maps:get/3`。

### `maps:put/3`

```cer
put<K, V>(key: K, value: V, m: Map<K, V>): Map<K, V>
```

写入或更新键值并返回新 Map，对应 Erlang `maps:put/3`。

### `maps:remove/2`

```cer
remove<K, V>(key: K, m: Map<K, V>): Map<K, V>
```

删除键并返回新 Map，对应 Erlang `maps:remove/2`。

### `maps:take/2`

```cer
take<K, V>(key: K, m: Map<K, V>): Option<{V, Map<K, V>}>
```

取出并删除指定键，对应 Erlang `maps:take/2`。

### `maps:keys/1`

```cer
keys<K, V>(m: Map<K, V>): Vec<K>
```

返回所有键列表，对应 Erlang `maps:keys/1`。

### `maps:values/1`

```cer
values<K, V>(m: Map<K, V>): Vec<V>
```

返回所有值列表，对应 Erlang `maps:values/1`。

### `maps:to_list/1`

```cer
to_list<K, V>(m: Map<K, V>): Vec<{K, V}>
```

转换为 `{K, V}` 列表，对应 Erlang `maps:to_list/1`。

### `maps:from_list/1`

```cer
from_list<K, V>(pairs: Vec<{K, V}>): Map<K, V>
```

从 `{K, V}` 列表构造 Map，对应 Erlang `maps:from_list/1`。

### `maps:merge/2`

```cer
merge<K, V>(a: Map<K, V>, b: Map<K, V>): Map<K, V>
```

合并两个 Map（`b` 覆盖 `a` 的同名键），对应 Erlang `maps:merge/2`。

### `maps:with/2`

```cer
with<K, V>(ks: Vec<K>, m: Map<K, V>): Map<K, V>
```

仅保留 `ks` 中出现的键，对应 Erlang `maps:with/2`。

### `maps:without/2`

```cer
without<K, V>(ks: Vec<K>, m: Map<K, V>): Map<K, V>
```

排除 `ks` 中出现的键，对应 Erlang `maps:without/2`。

### `maps:get/2`

```cer
get<K, V>(key: K, m: Map<K, V>): Result<V, String>
```

查找必需键，缺键返回 Err。可选读取使用 find/2。

### `maps:update/3`

```cer
update<K, V>(key: K, value: V, m: Map<K, V>): Result<Map<K, V>, String>
```

只更新已有键，缺键时返回 Err。

### `maps:update_with/3`

```cer
update_with<K, V>(key: K, f: Fn<V, V>, m: Map<K, V>): Result<Map<K, V>, String>
```

对已有值应用回调，缺键时返回 Err。

### `maps:update_with/4`

```cer
update_with<K, V>(key: K, f: Fn<V, V>, initial: V, m: Map<K, V>): Map<K, V>
```

缺键时直接插入 initial，只有命中时调用 f。

### `maps:merge_with/3`

```cer
merge_with<K, V>(f: Fn<K, V, V, V>, left: Map<K, V>, right: Map<K, V>): Map<K, V>
```

合并两张表，仅在键冲突时调用 f(key, left, right)。

### `maps:map/2`

```cer
map<K, V, U>(f: Fn<K, V, U>, m: Map<K, V>): Map<K, U>
```

用 f(key, value) 转换值，保留所有键。

### `maps:filter/2`

```cer
filter<K, V>(f: Fn<K, V, bool>, m: Map<K, V>): Map<K, V>
```

保留 f(key, value) 为真的条目。

### `maps:fold/3`

```cer
fold<K, V, A>(f: Fn<K, V, A, A>, initial: A, m: Map<K, V>): A
```

逐项调用 f(key, value, acc)，调用方不应依赖键的遍历顺序。

### `maps:iterator/1`

```cer
iterator<K, V>(m: Map<K, V>): Iterator<K, V>
```

创建一个可逐项消费的快照迭代器。

### `maps:next/1`

```cer
next<K, V>(it: Iterator<K, V>): Option<{K, V, Iterator<K, V>}>
```

取下一项和后续迭代器，耗尽后返回 None。
