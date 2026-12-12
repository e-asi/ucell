# 模块 `disk_log`

顺序追加的本地磁盘日志。每条记录在独立事务中提交，读取使用从零开始的记录号。

## 导出类型

### `struct Log`

```cer
struct Log { handle: u64 }
```

打开日志后返回的运行域句柄。

## 导出函数

### `disk_log:open/1`

```cer
open(path: String): Result<Log, String>
```

创建或重开 I/O 根目录中的日志，自动恢复已提交的记录。

### `disk_log:log/2`

```cer
log(logfile: Log, value: Term): Result<u64, String>
```

追加一条动态值并返回记录号。

### `disk_log:read/2`

```cer
read(logfile: Log, index: u64): Result<Option<Term>, String>
```

根据记录号读取，不存在时返回 None。

### `disk_log:read/3`

```cer
read(logfile: Log, index: u64, allowed: Vec<atom>): Result<Option<Term>, String>
```

读取含自定义 atom 的记录，白名单与 term:binary_to_term_with_atoms 相同。

### `disk_log:sync/1`

```cer
sync(logfile: Log): Result<bool, String>
```

等待提交持久化。

### `disk_log:close/1`

```cer
close(logfile: Log): Result<bool, String>
```

关闭日志并释放句柄。
