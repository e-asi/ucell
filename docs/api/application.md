# 模块 `application`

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

### `struct Definition`

```cer
struct Definition { app: AppSpec, dependencies: Vec<String>, launch: Fn<Result<bool, String>>, shutdown: Fn<Result<bool, String>> }
```

依赖使用应用名。launch 和 shutdown 在应用控制器内串行执行，成功时返回 Ok(true)。
回调负责启动或停止该应用的监督树。回调中调用同一个控制器会造成自等待。

## Actor

### `actor Controller`（version 1）

运行域共享的应用控制器。启动前先检查整张依赖图，失败时逆序停止本次已启动的应用。

- `Load(definition: Definition): Result<bool, String>`
- `Ensure(name: String): Result<Vec<String>, String>`
- `List(): Vec<{String, String}>`
- `Halt(name: String): Result<bool, String>`

## 导出函数

### `application:spec/2`

```cer
spec(name: String, version: String): AppSpec
```

构造应用描述规格。

### `application:with_env/3`

```cer
with_env(app: AppSpec, key: String, value: String): AppSpec
```

为应用规格设置一条环境配置项。

### `application:get_env/3`

```cer
get_env(app: AppSpec, key: String, fallback: String): String
```

读取应用环境配置项，缺失时返回默认值 `fallback`。

### `application:is_shutdown_requested/0`

```cer
is_shutdown_requested(): bool
```

查询当前服务进程是否已收到优雅停机信号。

### `application:request_shutdown/0`

```cer
request_shutdown(): void
```

主动触发当前服务进程的优雅停机信号。

### `application:wait_shutdown/0`

```cer
wait_shutdown(): void
```

异步挂起直到当前服务进程收到停机信号。

### `application:args/0`

```cer
args(): Vec<String>
```

读取启动命令行参数列表。

### `application:load/1`

```cer
load(definition: Definition): Result<bool, String>
```

登记应用、版本、依赖和启动/停止回调。已登记同名应用时返回错误。

### `application:ensure_all_started/1`

```cer
ensure_all_started(name: String): Result<Vec<String>, String>
```

按依赖顺序启动指定应用。返回此次实际启动的应用名，已全部运行时结果为空。

### `application:which_applications/0`

```cer
which_applications(): Result<Vec<{String, String}>, String>
```

当前运行域内所有已启动的应用及其版本。

### `application:stop_application/1`

```cer
stop_application(name: String): Result<bool, String>
```

停止一个应用。有其他运行中的应用依赖它时返回 Err。
