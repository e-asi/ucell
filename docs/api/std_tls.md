# 模块 `std_tls`

TLS 监听及连接。返回的句柄使用 `std_tcp` 接口收发与关闭。

## 导出函数

### `std_tls:listen/3`

```cer
listen(address: String, certificate: String, key: String): Result<u64, String>
```

使用 PEM 证书链和私钥开启 TLS 监听。连接通过 `std_tcp:accept` 获取。

### `std_tls:listen_timeout/4`

```cer
listen_timeout(address: String, certificate: String, key: String, timeout_ms: u64): Result<u64, String>
```

使用 PEM 证书链和私钥开启 TLS 监听。连接通过 `std_tcp:accept` 获取。 使用毫秒超时。

### `std_tls:connect/2`

```cer
connect(address: String, server_name: String): Result<u64, String>
```

用内置公共信任根连接服务，按 server_name 验证证书。

### `std_tls:connect_timeout/3`

```cer
connect_timeout(address: String, server_name: String, timeout_ms: u64): Result<u64, String>
```

用内置公共信任根连接服务，按 server_name 验证证书。 使用毫秒超时。

### `std_tls:connect_with_ca/3`

```cer
connect_with_ca(address: String, server_name: String, ca: String): Result<u64, String>
```

用指定的 PEM CA 验证 TLS 服务。

### `std_tls:connect_with_ca_timeout/4`

```cer
connect_with_ca_timeout(address: String, server_name: String, ca: String, timeout_ms: u64): Result<u64, String>
```

用指定的 PEM CA 验证 TLS 服务。 使用毫秒超时。

