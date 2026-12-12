# 模块 `http_client`

单次 HTTP/1.1 客户端。http 使用 TCP，https 验证公开 CA 和服务名。

## 导出函数

### `http_client:request/1`

```cer
request(url: String): Result<http1::Message, String>
```

用 GET 获取完整响应，默认正文上限 512 KiB、端到端超时 5000 毫秒。

### `http_client:request/4`

```cer
request(method: String, url: String, headers: Json, data: Binary): Result<http1::Message, String>
```

发送一个请求，返回最终响应头和原始正文。保留 3xx 状态供调用方决定是否跳转。
