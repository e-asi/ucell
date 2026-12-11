# 模块 `supervisor`

OTP 声明式监督树（`Supervisor`）策略与子进程规格模块。

## 导出类型

### `enum Strategy`

```cer
enum Strategy {
    OneForOne,
    OneForAll,
    RestForOne
}
```

监督树重启策略（对应 Erlang OTP 三大标准策略）。

### `enum Restart`

```cer
enum Restart {
    Permanent,
    Transient,
    Temporary
}
```

子进程重启模式。

### `struct SupFlags`

```cer
struct SupFlags { strategy: Strategy, max_restarts: u64, max_seconds: u64 }
```

监督器全局配置：重启策略与熔断窗口（`max_seconds` 秒内最多重启 `max_restarts` 次）。

### `struct ChildSpec`

```cer
struct ChildSpec { id: String, restart: Restart, max_restarts: u64, window_ms: u64 }
```

子进程声明规格（`ChildSpec`）。

## 导出函数

### `supervisor:strategy_name/1`

```cer
strategy_name(strategy: Strategy): String
```

将 `Strategy` 枚举转换为运行时 `supervision(...)` 所需的策略名字符串。

### `supervisor:restart_name/1`

```cer
restart_name(restart: Restart): String
```

将 `Restart` 枚举转换为运行时 `supervise(...)` 所需的重启策略字符串。

### `supervisor:flags/3`

```cer
flags(strategy: Strategy, max_restarts: u64, max_seconds: u64): SupFlags
```

构造监督器配置。

### `supervisor:default_flags/0`

```cer
default_flags(): SupFlags
```

返回 OTP 默认监督器配置（`OneForOne`，5 秒内最多重启 3 次）。

### `supervisor:window_ms/1`

```cer
window_ms(sup: SupFlags): u64
```

将监督器熔断窗口转换为毫秒数。

### `supervisor:child_spec/2`

```cer
child_spec(id: String, restart: Restart): ChildSpec
```

构造自定义子进程规格（默认 5 秒窗口内最多重启 3 次）。

### `supervisor:permanent_child/1`

```cer
permanent_child(id: String): ChildSpec
```

构造常驻子进程规格（任何退出均重启）。

### `supervisor:transient_child/1`

```cer
transient_child(id: String): ChildSpec
```

构造异常重启子进程规格（仅异常崩溃时重启，正常退出不重启）。

### `supervisor:temporary_child/1`

```cer
temporary_child(id: String): ChildSpec
```

构造临时子进程规格（退出后不重启）。

### `supervisor:which_children/1`

```cer
which_children(parent: u64): Result<Vec<{u64, u64, String}>, String>
```

返回子项 ID、当前 Actor ID 和阶段。重启等待期间当前 Actor ID 为零。

### `supervisor:count_children/1`

```cer
count_children(parent: u64): Result<{u64, u64}, String>
```

返回同一时刻已登记的子项总数和处于 ready 阶段的数量。
