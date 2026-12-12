# 模块 `node_message`

点对点消息。每条消息是四字节大端正文长度，随后是 Binary 或 UCT Term 正文。

## 导出函数

### `node_message:send_term/2`

```cer
send_term(socket: u64, message: term::Term): Result<u64, String>
```

发送一个 UCT Term，返回写入的正文长度。

### `node_message:recv_term/2`

```cer
recv_term(socket: u64, max_bytes: u64): Result<Option<term::Term>, String>
```

接收一个 UCT Term。连接在帧边界关闭时返回 None。

### `node_message:recv_term_with_atoms/3`

```cer
recv_term_with_atoms(socket: u64, max_bytes: u64, allowed: Vec<atom>): Result<Option<term::Term>, String>
```

使用应用提供的 atom 白名单解码 UCT。

### `node_message:send_binary/2`

```cer
send_binary(socket: u64, body: Binary): Result<u64, String>
```

发送应用已经编码好的正文。空 Binary 是一条有效消息。

### `node_message:recv_binary/2`

```cer
recv_binary(socket: u64, max_bytes: u64): Result<Option<Binary>, String>
```

接收一条原始正文。max_bytes 限定正文大小。

### `node_message:send_batch/2`

```cer
send_batch(socket: u64, messages: Vec<Binary>): Result<u64, String>
```

按顺序发送最多 128 条消息，返回正文总字节数。

### `node_message:recv_batch/3`

```cer
recv_batch(socket: u64, max_bytes: u64, max_messages: u64): Result<Option<Vec<Binary>>, String>
```

读取至首条消息完整，再返回缓冲区中已有的完整消息。
max_bytes 限定整批正文总大小，max_messages 为 1 至 128。

### `node_message:send_batch_timeout/3`

```cer
send_batch_timeout(socket: u64, messages: Vec<Binary>, timeout_ms: u64): Result<u64, String>
```

在 timeout_ms 毫秒内依次发送最多 128 条有长度前缀的消息，返回各消息正文的总字节数。

### `node_message:recv_batch_timeout/4`

```cer
recv_batch_timeout(socket: u64, max_bytes: u64, max_messages: u64, timeout_ms: u64): Result<Option<Vec<Binary>>, String>
```

在 timeout_ms 毫秒内等到首条完整消息，并取出已缓冲的完整消息。max_messages 为 1 至 128，max_bytes 限制整批正文的总字节数。
