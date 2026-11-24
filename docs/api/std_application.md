# 模块 `std_application`

OTP 应用（`Application`）生命周期、环境配置与优雅停机模块。

## 导出类型

### `enum StartType`

```cer
enum StartType {
    Normal,
    Takeover(String),
    Failover(String)
}
```

应用启动模式（正常启动 / 接管 / 故障转移）。

### `enum AppStatus`

```cer
enum AppStatus {
    Starting,
    Running,
    Draining,
    Stopped
}
```

应用运行阶段状态。

### `struct AppSpec`

```cer
struct AppSpec { name: String, version: String, env: Map<String, String> }
```

应用元信息与运行时环境键值表。

## 导出函数

### `std_application:spec/2`

```cer
spec(name: String, version: String): AppSpec
```

构造应用描述规格。

### `std_application:with_env/3`

```cer
with_env(app: AppSpec, key: String, value: String): AppSpec
```

为应用规格设置一条环境配置项。

### `std_application:get_env/3`

```cer
get_env(app: AppSpec, key: String, fallback: String): String
```

读取应用环境配置项，缺失时返回默认值 `fallback`。

### `std_application:is_shutdown_requested/0`

```cer
is_shutdown_requested(): bool
```

查询当前服务进程是否已收到优雅停机信号。

### `std_application:request_shutdown/0`

```cer
request_shutdown(): void
```

主动触发当前服务进程的优雅停机信号。

### `std_application:wait_shutdown/0`

```cer
wait_shutdown(): void
```

异步挂起直到当前服务进程收到停机信号。

### `std_application:args/0`

```cer
args(): Vec<String>
```

读取启动命令行参数列表。

