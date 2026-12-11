# 模块 `observer`

Start or stop the current VM's browser Observer.

## 导出函数

### `observer:start/1`

```cer
start(port: u64): Result<String, String>
```

在当前 VM 启动浏览器 Observer，返回带访问凭据的本地 URL。端口默认为 8080，传入 0 可让系统分配端口。

### `observer:stop/0`

```cer
stop(): Result<bool, String>
```

关闭当前 VM 的 Observer 监听和已连接的浏览器，释放端口后返回 Ok(true)。未启动时返回 Ok(false)。
