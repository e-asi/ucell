# 模块 `std_process_dict`

Actor 私有的进程字典。当前 Actor 的 Handler 可以跨回合读写同一个字典。
键和值为 Binary。可用 `std_table:key` 编码复合键，用 `std_term` 编解码动态值。
每个 Actor 独立的键值存储，受宿主内存与执行预算约束。
字典按需分配。Actor 退出时释放，新的 Actor 从空字典开始。
字典保存在 Actor 的运行时内存中。已完成的字典操作立即生效。

## 导出函数

### `std_process_dict:get__cel_arity_0/0`

```cer
get__cel_arity_0(): Result<Vec<{Binary, Binary}>, String>
```

### `std_process_dict:get__cel_arity_1/1`

```cer
get__cel_arity_1(key: Binary): Result<Option<Binary>, String>
```

### `std_process_dict:put/2`

```cer
put(key: Binary, value: Binary): Result<Option<Binary>, String>
```

插入或替换，返回原值。配额检查失败时保留原字典。

### `std_process_dict:erase__cel_arity_0/0`

```cer
erase__cel_arity_0(): Result<Vec<{Binary, Binary}>, String>
```

### `std_process_dict:erase__cel_arity_1/1`

```cer
erase__cel_arity_1(key: Binary): Result<Option<Binary>, String>
```

### `std_process_dict:size/0`

```cer
size(): Result<u64, String>
```

返回当前字典中键的数量。

