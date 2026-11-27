# 模块 `std_logger`

仿 Erlang `logger` 的分级与结构化日志模块（纯 `.cer`，100% 走 Cranelift JIT）。

## 导出函数

### `std_logger:level_debug/0`

```cer
level_debug(): u64
```

DEBUG 级别（10）。

### `std_logger:level_info/0`

```cer
level_info(): u64
```

INFO 级别（20）。

### `std_logger:level_notice/0`

```cer
level_notice(): u64
```

NOTICE 级别（30）。

### `std_logger:level_warning/0`

```cer
level_warning(): u64
```

WARNING 级别（40）。

### `std_logger:level_error/0`

```cer
level_error(): u64
```

ERROR 级别（50）。

### `std_logger:level_name/1`

```cer
level_name(level: u64): String
```

返回日志级别的可读标签。

### `std_logger:should_log/2`

```cer
should_log(min_level: u64, level: u64): bool
```

判断当前级别是否达到最小输出阈值。

### `std_logger:format/3`

```cer
format(level: u64, tag: String, msg: String): String
```

格式化单行分级日志：`[LEVEL] [tag] msg`。

### `std_logger:format_kv/4`

```cer
format_kv(level: u64, tag: String, msg: String, fields: Vec<{String, String}>): String
```

格式化带结构化 `key=value` 字段的日志行。

### `std_logger:log/4`

```cer
log(min_level: u64, level: u64, tag: String, msg: String): bool
```

若 `level >= min_level` 则输出日志并返回 `true`，否则静默返回 `false`。

### `std_logger:debug/3`

```cer
debug(min_level: u64, tag: String, msg: String): bool
```

DEBUG 便捷输出。

### `std_logger:info/3`

```cer
info(min_level: u64, tag: String, msg: String): bool
```

INFO 便捷输出。

### `std_logger:warning/3`

```cer
warning(min_level: u64, tag: String, msg: String): bool
```

WARNING 便捷输出。

### `std_logger:error/3`

```cer
error(min_level: u64, tag: String, msg: String): bool
```

ERROR 便捷输出。

