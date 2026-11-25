# 模块 `std_dns`

异步 DNS 查询。

## 导出函数

### `std_dns:resolve/2`

```cer
resolve(host: String, port: u64): Result<Vec<String>, String>
```

解析域名和端口，返回可以用于 `std_tcp:connect` 的候选地址。

### `std_dns:resolve_timeout/3`

```cer
resolve_timeout(host: String, port: u64, timeout_ms: u64): Result<Vec<String>, String>
```

解析域名和端口，使用毫秒超时。

