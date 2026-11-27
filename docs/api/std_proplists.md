# 模块 `std_proplists`

仿 Erlang `proplists` 的属性列表（`Vec<{K, V}>`）查询与维护模块。

## 导出函数

### `std_proplists:get_value/3`

```cer
get_value<K, V>(key: K, list: Vec<{K, V}>, default_val: V): V
```

返回首个匹配键的值，不存在返回 `default_val`，对应 Erlang `proplists:get_value/3`。

### `std_proplists:lookup/2`

```cer
lookup<K, V>(key: K, list: Vec<{K, V}>): Option<{K, V}>
```

返回首个匹配键的 `{K, V}` 条目，对应 Erlang `proplists:lookup/2`。

### `std_proplists:lookup_all/2`

```cer
lookup_all<K, V>(key: K, list: Vec<{K, V}>): Vec<{K, V}>
```

返回所有匹配键的 `{K, V}` 条目，对应 Erlang `proplists:lookup_all/2`。

### `std_proplists:get_all_values/2`

```cer
get_all_values<K, V>(key: K, list: Vec<{K, V}>): Vec<V>
```

返回所有匹配键的值列表，对应 Erlang `proplists:get_all_values/2`。

### `std_proplists:get_keys/1`

```cer
get_keys<K, V>(list: Vec<{K, V}>): Vec<K>
```

返回去重后的所有键列表，对应 Erlang `proplists:get_keys/1`。

### `std_proplists:is_defined/2`

```cer
is_defined<K, V>(key: K, list: Vec<{K, V}>): bool
```

判断属性列表中是否定义了指定键，对应 Erlang `proplists:is_defined/2`。

### `std_proplists:delete/2`

```cer
delete<K, V>(key: K, list: Vec<{K, V}>): Vec<{K, V}>
```

删除属性列表中所有匹配 `key` 的条目，对应 Erlang `proplists:delete/2`。

