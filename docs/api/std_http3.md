# 模块 `std_http3`

HTTP/3 客户端与服务端，基于 QUIC 和 TLS。

Actor 可共用监听器和会话发起接受连接、接受请求或客户端请求。接受请求的 Actor 负责读取、应答或关闭该请求句柄。关闭监听器和会话由各自的控制 Actor 执行。会话的请求队列满时，驱动以 H3_EXCESSIVE_LOAD 关闭该会话。

## 导出函数

### `std_http3:listen/3`

```cer
listen(address: String, certificate: String, key: String): Result<u64, String>
```

监听指定地址。

### `std_http3:listen_timeout/4`

```cer
listen_timeout(address: String, certificate: String, key: String, timeout_ms: u64): Result<u64, String>
```

监听指定地址。使用毫秒超时。

### `std_http3:local_addr/1`

```cer
local_addr(listener: u64): Result<String, String>
```

返回监听地址和实际端口。

### `std_http3:local_addr_timeout/2`

```cer
local_addr_timeout(listener: u64, timeout_ms: u64): Result<String, String>
```

返回监听地址和实际端口。使用毫秒超时。

### `std_http3:connect/3`

```cer
connect(address: String, server_name: String, ca: String): Result<u64, String>
```

建立客户端会话。

### `std_http3:connect_timeout/4`

```cer
connect_timeout(address: String, server_name: String, ca: String, timeout_ms: u64): Result<u64, String>
```

建立客户端会话。使用毫秒超时。

### `std_http3:accept/1`

```cer
accept(listener: u64): Result<u64, String>
```

接收并建立服务端会话。

### `std_http3:accept_timeout/2`

```cer
accept_timeout(listener: u64, timeout_ms: u64): Result<u64, String>
```

接收并建立服务端会话。使用毫秒超时。

### `std_http3:send_request/5`

```cer
send_request(session: u64, method: String, uri: String, headers: Vec<Binary>, body: Binary): Result<Vec<Binary>, String>
```

发送请求并读取响应，结果依次为状态码 ASCII、正文、重复的字段名与值。

### `std_http3:send_request_timeout/6`

```cer
send_request_timeout(session: u64, method: String, uri: String, headers: Vec<Binary>, body: Binary, timeout_ms: u64): Result<Vec<Binary>, String>
```

发送请求并读取响应，结果依次为状态码 ASCII、正文、重复的字段名与值。使用毫秒超时。

### `std_http3:accept_request/1`

```cer
accept_request(session: u64): Result<u64, String>
```

取得下一个请求句柄。

### `std_http3:accept_request_timeout/2`

```cer
accept_request_timeout(session: u64, timeout_ms: u64): Result<u64, String>
```

取得下一个请求句柄。使用毫秒超时。

### `std_http3:read_request/1`

```cer
read_request(request: u64): Result<Vec<Binary>, String>
```

读取请求的方法、URI、正文以及重复的字段名与值。

### `std_http3:read_request_timeout/2`

```cer
read_request_timeout(request: u64, timeout_ms: u64): Result<Vec<Binary>, String>
```

读取请求的方法、URI、正文以及重复的字段名与值。使用毫秒超时。

### `std_http3:respond/4`

```cer
respond(request: u64, status: u64, headers: Vec<Binary>, body: Binary): Result<bool, String>
```

回复请求并释放请求句柄。

### `std_http3:respond_timeout/5`

```cer
respond_timeout(request: u64, status: u64, headers: Vec<Binary>, body: Binary, timeout_ms: u64): Result<bool, String>
```

回复请求并释放请求句柄。使用毫秒超时。

### `std_http3:close/1`

```cer
close(handle: u64): Result<bool, String>
```

释放监听器、会话或请求。

### `std_http3:close_timeout/2`

```cer
close_timeout(handle: u64, timeout_ms: u64): Result<bool, String>
```

释放监听器、会话或请求。使用毫秒超时。

