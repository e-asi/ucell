# 模块 `logger`

仿 Erlang `logger` 的分级与结构化日志模块，支持按级别分流到输出设备。

## 导出函数

### `logger:level_debug/0`

```cer
level_debug(): u64
```

DEBUG 级别（10）。

### `logger:level_info/0`

```cer
level_info(): u64
```

INFO 级别（20）。

### `logger:level_notice/0`

```cer
level_notice(): u64
```

NOTICE 级别（30）。

### `logger:level_warning/0`

```cer
level_warning(): u64
```

WARNING 级别（40）。

### `logger:level_error/0`

```cer
level_error(): u64
```

ERROR 级别（50）。

### `logger:level_name/1`

```cer
level_name(level: u64): String
```

返回日志级别的可读标签。

### `logger:should_log/2`

```cer
should_log(min_level: u64, level: u64): bool
```

判断当前级别是否达到最小输出阈值。

### `logger:format/3`

```cer
format(level: u64, tag: String, msg: String): String
```

格式化单行分级日志：`[LEVEL] [tag] msg`。

### `logger:format_kv/4`

```cer
format_kv(level: u64, tag: String, msg: String, fields: Vec<{String, String}>): String
```

格式化带结构化 `key=value` 字段的日志行。

### `logger:log/4`

```cer
log(min_level: u64, level: u64, tag: String, msg: String): bool
```

若 `level >= min_level` 则输出日志并返回 `true`，否则静默返回 `false`。

### `logger:debug/3`

```cer
debug(min_level: u64, tag: String, msg: String): bool
```

DEBUG 便捷输出。

### `logger:info/3`

```cer
info(min_level: u64, tag: String, msg: String): bool
```

INFO 便捷输出。

### `logger:warning/3`

```cer
warning(min_level: u64, tag: String, msg: String): bool
```

WARNING 便捷输出。

### `logger:error/3`

```cer
error(min_level: u64, tag: String, msg: String): bool
```

ERROR 便捷输出。

### `logger:debug/2`

```cer
debug<A>(pattern: String, args: A): bool
```

以 debug 级别记录格式化消息，自动追加换行。

### `logger:info/2`

```cer
info<A>(pattern: String, args: A): bool
```

以 info 级别记录格式化消息，自动追加换行。

### `logger:notice/2`

```cer
notice<A>(pattern: String, args: A): bool
```

以 notice 级别记录格式化消息，自动追加换行。

### `logger:warning/2`

```cer
warning<A>(pattern: String, args: A): bool
```

以 warning 级别记录格式化消息，自动追加换行。

### `logger:error/2`

```cer
error<A>(pattern: String, args: A): bool
```

以 error 级别记录格式化消息，自动追加换行。

### `logger:debug/1`

```cer
debug(pattern: String): bool
```

记录不带数据参数的 DEBUG 格式串，仍解释 ~~ 和 ~n。

### `logger:info/1`

```cer
info(pattern: String): bool
```

记录不带数据参数的 INFO 格式串，仍解释 ~~ 和 ~n。

### `logger:notice/1`

```cer
notice(pattern: String): bool
```

记录不带数据参数的 NOTICE 格式串，仍解释 ~~ 和 ~n。

### `logger:warning/1`

```cer
warning(pattern: String): bool
```

记录不带数据参数的 WARNING 格式串，仍解释 ~~ 和 ~n。

### `logger:error/1`

```cer
error(pattern: String): bool
```

记录不带数据参数的 ERROR 格式串，仍解释 ~~ 和 ~n。

### `logger:set_process_metadata/1`

```cer
set_process_metadata(fields: Json): Result<bool, String>
```

替换当前 Actor 的日志元数据，字段以 JSON 对象保存，随 Actor 退出释放。

### `logger:get_process_metadata/0`

```cer
get_process_metadata(): Result<Json, String>
```

读取当前 Actor 的日志元数据，首次设置前返回空对象。

### `logger:add_handler/3`

```cer
add_handler(id: String, minimum: u64, device: io::Device): Result<bool, String>
```

注册当前运行域共享的日志输出。每个名称只能登记一次，级别达到 minimum 时投递。
默认输出始终保留；文件由调用方打开并在注销处理器后关闭。

### `logger:remove_handler/1`

```cer
remove_handler(id: String): Result<bool, String>
```

注销一个日志设备，返回是否存在该名称。

### `logger:emit/2`

```cer
emit(level: u64, line: String): Result<bool, String>
```

将同一条日志连同当前 Actor 元数据写给各个已登记的设备。
