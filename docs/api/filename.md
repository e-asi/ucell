# 模块 `filename`

仿 Erlang `filename` 的纯 `.cer` 路径处理模块（零 I/O，100% 走 Cranelift JIT）。

## 导出函数

### `filename:is_sep/1`

```cer
is_sep(byte: u64): bool
```

检查字节是否是正斜杠或反斜杠路径分隔符。

### `filename:is_drive_root_prefix/2`

```cer
is_drive_root_prefix(bytes: Binary, n: u64): bool
```

按传入的长度 n 检查路径字节，判断开头是否为字符、冒号与路径分隔符组成的盘符根前缀。

### `filename:trim_trailing_seps/1`

```cer
trim_trailing_seps(path: String): String
```

去除路径末尾多余的分隔符，保留根路径和盘符根目录的分隔符。

### `filename:join/2`

```cer
join(a: String, b: String): String
```

拼接两段路径（若 `b` 为绝对路径则返回 `b`），对应 Erlang `filename:join/2`。

### `filename:join_list/1`

```cer
join_list(parts: Vec<String>): String
```

依次拼接路径片段列表，对应 Erlang `filename:join/1`。

### `filename:basename/1`

```cer
basename(path: String): String
```

返回路径最后一段文件名，对应 Erlang `filename:basename/1`。

### `filename:dirname/1`

```cer
dirname(path: String): String
```

返回父目录路径，对应 Erlang `filename:dirname/1`。

### `filename:extension/1`

```cer
extension(path: String): String
```

返回扩展名（含前导 `.`），无扩展名返回 `""`，对应 Erlang `filename:extension/1`。

### `filename:rootname/1`

```cer
rootname(path: String): String
```

去掉扩展名后的路径，对应 Erlang `filename:rootname/1`。

### `filename:split/1`

```cer
split(path: String): Vec<String>
```

将路径按分隔符拆分为片段列表，对应 Erlang `filename:split/1`。

### `filename:pathtype/1`

```cer
pathtype(path: String): String
```

判断路径类型：`"absolute"` 或 `"relative"`，对应 Erlang `filename:pathtype/1`。

### `filename:absname/1`

```cer
absname(path: String): Result<String, String>
```

将相对路径转换为配置 I/O 根目录下的宿主绝对路径，可用于显示。越出根目录返回 Err。
