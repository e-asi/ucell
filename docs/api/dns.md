# 模块 `dns`

异步 DNS 查询。

## 导出函数

### `dns:resolve/2`

```cer
resolve(host: String, port: u64): Result<Vec<String>, String>
```

解析域名和端口，返回可以用于 `tcp:connect` 的候选地址。

### `dns:resolve_timeout/3`

```cer
resolve_timeout(host: String, port: u64, timeout_ms: u64): Result<Vec<String>, String>
```

解析域名和端口，使用毫秒超时。

