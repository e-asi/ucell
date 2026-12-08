# 模块 `std_http1`

基于现有 TCP 或 TLS 连接的 HTTP/1.x 异步报文收发。

## 导出函数

### `std_http1:send_request/7`

```cer
send_request(socket: u64, method: String, target: String, host: String, headers: Json, body: Binary, timeout_ms: u64): Result<u64, String>
```

发送 HTTP/1.1 请求及正文，返回写出的字节数。timeout_ms 限制写入操作。

### `std_http1:send_response/5`

```cer
send_response(socket: u64, status: u64, headers: Json, body: Binary, timeout_ms: u64): Result<u64, String>
```

发送 HTTP/1.1 响应及正文，返回写出的字节数。timeout_ms 限制写入操作。

### `std_http1:recv_request_head/2`

```cer
recv_request_head(socket: u64, timeout_ms: u64): Result<Option<Json>, String>
```

读取并解析请求头（与 `UCELL_HTTP_MAX_HEADER_BYTES` 配置联动，默认 256 KiB；自定义上限请用 `recv_request_head_limited`）。正常 EOF 返回 Ok(None)。

### `std_http1:recv_request_head_limited/3`

```cer
recv_request_head_limited(socket: u64, max_bytes: u64, timeout_ms: u64): Result<Option<Json>, String>
```

读取并解析请求头，对收包与解析层使用同一个 `max_bytes` 上限。正常 EOF 返回 Ok(None)。

### `std_http1:recv_response_head/2`

```cer
recv_response_head(socket: u64, timeout_ms: u64): Result<Option<Json>, String>
```

读取并解析响应头（与 `UCELL_HTTP_MAX_HEADER_BYTES` 配置联动，默认 256 KiB；自定义上限请用 `recv_response_head_limited`）。正常 EOF 返回 Ok(None)。

### `std_http1:recv_response_head_limited/3`

```cer
recv_response_head_limited(socket: u64, max_bytes: u64, timeout_ms: u64): Result<Option<Json>, String>
```

读取并解析响应头，对收包与解析层使用同一个 `max_bytes` 上限。正常 EOF 返回 Ok(None)。

