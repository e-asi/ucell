# 模块 `std_maps`

仿 Erlang `maps` 的纯 `.cer` 映射操作模块（100% 走 Cranelift JIT）。

## 导出函数

### `std_maps:new/0`

```cer
new<K, V>(): Map<K, V>
```

创建空 Map，对应 Erlang `maps:new/0`。

### `std_maps:size/1`

```cer
size<K, V>(m: Map<K, V>): u64
```

返回 Map 键数量，对应 Erlang `maps:size/1`。

### `std_maps:is_key/2`

```cer
is_key<K, V>(key: K, m: Map<K, V>): bool
```

判断键是否存在，对应 Erlang `maps:is_key/2`。

### `std_maps:find/2`

```cer
find<K, V>(key: K, m: Map<K, V>): Option<V>
```

查找键值，不存在返回 `None`，对应 Erlang `maps:find/2`。

### `std_maps:get/3`

```cer
get<K, V>(key: K, m: Map<K, V>, default_val: V): V
```

查找键值，不存在返回 `default_val`，对应 Erlang `maps:get/3`。

### `std_maps:put/3`

```cer
put<K, V>(key: K, value: V, m: Map<K, V>): Map<K, V>
```

写入或更新键值并返回新 Map，对应 Erlang `maps:put/3`。

### `std_maps:remove/2`

```cer
remove<K, V>(key: K, m: Map<K, V>): Map<K, V>
```

删除键并返回新 Map，对应 Erlang `maps:remove/2`。

### `std_maps:take/2`

```cer
take<K, V>(key: K, m: Map<K, V>): Option<{V, Map<K, V>}>
```

取出并删除指定键，对应 Erlang `maps:take/2`。

### `std_maps:keys/1`

```cer
keys<K, V>(m: Map<K, V>): Vec<K>
```

返回所有键列表，对应 Erlang `maps:keys/1`。

### `std_maps:values/1`

```cer
values<K, V>(m: Map<K, V>): Vec<V>
```

返回所有值列表，对应 Erlang `maps:values/1`。

### `std_maps:to_list/1`

```cer
to_list<K, V>(m: Map<K, V>): Vec<{K, V}>
```

转换为 `{K, V}` 列表，对应 Erlang `maps:to_list/1`。

### `std_maps:from_list/1`

```cer
from_list<K, V>(pairs: Vec<{K, V}>): Map<K, V>
```

从 `{K, V}` 列表构造 Map，对应 Erlang `maps:from_list/1`。

### `std_maps:merge/2`

```cer
merge<K, V>(a: Map<K, V>, b: Map<K, V>): Map<K, V>
```

合并两个 Map（`b` 覆盖 `a` 的同名键），对应 Erlang `maps:merge/2`。

### `std_maps:with/2`

```cer
with<K, V>(ks: Vec<K>, m: Map<K, V>): Map<K, V>
```

仅保留 `ks` 中出现的键，对应 Erlang `maps:with/2`。

### `std_maps:without/2`

```cer
without<K, V>(ks: Vec<K>, m: Map<K, V>): Map<K, V>
```

排除 `ks` 中出现的键，对应 Erlang `maps:without/2`。

