# 模块 `process_dict`

Actor 私有的进程字典。当前 Actor 的 Handler 可以跨回合读写同一个字典。
键和值为 Binary。可用 `table:key` 编码复合键，用 `term` 编解码动态值。
每个 Actor 独立的键值存储，受宿主内存与执行预算约束。
字典按需分配。Actor 退出时释放，新的 Actor 从空字典开始。
字典保存在 Actor 的运行时内存中。已完成的字典操作立即生效。

## 导出函数

### `process_dict:get/0`

```cer
get(): Result<Vec<{Binary, Binary}>, String>
```

返回当前字典的条目快照，顺序不定。

### `process_dict:get/1`

```cer
get(key: Binary): Result<Option<Binary>, String>
```

读取当前 Actor 的一个键。缺失时返回 None。

### `process_dict:put/2`

```cer
put(key: Binary, value: Binary): Result<Option<Binary>, String>
```

插入或替换，返回原值。配额检查失败时保留原字典。

### `process_dict:erase/0`

```cer
erase(): Result<Vec<{Binary, Binary}>, String>
```

清空当前字典并返回清空前的条目。

### `process_dict:erase/1`

```cer
erase(key: Binary): Result<Option<Binary>, String>
```

删除一个键并返回原值。缺失时返回 None。

### `process_dict:size/0`

```cer
size(): Result<u64, String>
```

返回当前字典中键的数量。
