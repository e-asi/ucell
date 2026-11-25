# 模块 `std_ws`

WebSocket 客户端与服务端，支持 ws、wss、子协议和控制消息。

多个 Actor 可共用监听器以接收连接，接收方拥有会话。会话收发和句柄关闭由控制 Actor 执行。

## 导出函数

### `std_ws:listen/3`

```cer
listen(address: String, certificate: String, key: String): Result<u64, String>
```

监听指定地址。

### `std_ws:listen_timeout/4`

```cer
listen_timeout(address: String, certificate: String, key: String, timeout_ms: u64): Result<u64, String>
```

监听指定地址。使用毫秒超时。

### `std_ws:local_addr/1`

```cer
local_addr(listener: u64): Result<String, String>
```

返回监听地址和实际端口。

### `std_ws:local_addr_timeout/2`

```cer
local_addr_timeout(listener: u64, timeout_ms: u64): Result<String, String>
```

返回监听地址和实际端口。使用毫秒超时。

### `std_ws:connect/3`

```cer
connect(address: String, uri: String, ca: String): Result<u64, String>
```

连接并完成 ws 或 wss 升级握手。

### `std_ws:connect_timeout/4`

```cer
connect_timeout(address: String, uri: String, ca: String, timeout_ms: u64): Result<u64, String>
```

连接并完成 ws 或 wss 升级握手。使用毫秒超时。

### `std_ws:accept/1`

```cer
accept(listener: u64): Result<u64, String>
```

接收并建立服务端会话。

### `std_ws:accept_timeout/2`

```cer
accept_timeout(listener: u64, timeout_ms: u64): Result<u64, String>
```

接收并建立服务端会话。使用毫秒超时。

### `std_ws:recv/1`

```cer
recv(session: u64): Result<Vec<Binary>, String>
```

接收一条消息，返回单字节操作码和载荷。

### `std_ws:recv_timeout/2`

```cer
recv_timeout(session: u64, timeout_ms: u64): Result<Vec<Binary>, String>
```

接收一条消息，返回单字节操作码和载荷。使用毫秒超时。

### `std_ws:send_message/3`

```cer
send_message(session: u64, opcode: u64, body: Binary): Result<bool, String>
```

发送文本、二进制、关闭、Ping 或 Pong 消息。

### `std_ws:send_message_timeout/4`

```cer
send_message_timeout(session: u64, opcode: u64, body: Binary, timeout_ms: u64): Result<bool, String>
```

发送文本、二进制、关闭、Ping 或 Pong 消息。使用毫秒超时。

### `std_ws:close/1`

```cer
close(handle: u64): Result<bool, String>
```

由控制 Actor 释放监听器或会话。

### `std_ws:close_timeout/2`

```cer
close_timeout(handle: u64, timeout_ms: u64): Result<bool, String>
```

由控制 Actor 释放监听器或会话。使用毫秒超时。

### `std_ws:connect_protocols/4`

```cer
connect_protocols(address: String, uri: String, ca: String, protocols: Vec<String>): Result<u64, String>
```

建立连接并协商列表中的一个子协议。

### `std_ws:connect_protocols_timeout/5`

```cer
connect_protocols_timeout(address: String, uri: String, ca: String, protocols: Vec<String>, timeout_ms: u64): Result<u64, String>
```

建立连接并协商列表中的一个子协议。使用毫秒超时。

### `std_ws:accept_protocols/2`

```cer
accept_protocols(listener: u64, protocols: Vec<String>): Result<u64, String>
```

按服务端优先顺序协商子协议并接受连接。

### `std_ws:accept_protocols_timeout/3`

```cer
accept_protocols_timeout(listener: u64, protocols: Vec<String>, timeout_ms: u64): Result<u64, String>
```

按服务端优先顺序协商子协议并接受连接。使用毫秒超时。

### `std_ws:handshake_info/1`

```cer
handshake_info(session: u64): Result<Vec<Binary>, String>
```

返回请求目标、选中的子协议和对端握手头字段。

### `std_ws:handshake_info_timeout/2`

```cer
handshake_info_timeout(session: u64, timeout_ms: u64): Result<Vec<Binary>, String>
```

返回请求目标、选中的子协议和对端握手头字段。使用毫秒超时。

