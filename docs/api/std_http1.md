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

读取并解析请求头。读取只消耗头部，正文留在连接中。正常 EOF 返回 Ok(None)。

### `std_http1:recv_response_head/2`

```cer
recv_response_head(socket: u64, timeout_ms: u64): Result<Option<Json>, String>
```

读取并解析响应头。读取只消耗头部，正文留在连接中。正常 EOF 返回 Ok(None)。

