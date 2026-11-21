# HTTP/1.1 协议库（std::http）

```
cargo build -p ucell -p ucellc --locked --offline
target/debug/ucell.exe run examples/http-protocol/main.cer
target/debug/ucellc.exe build examples/http-protocol/main.cer target/http-native.exe
target/http-native.exe
```

示例把一段 HTTP 请求文本编码成 `Binary`，解析出方法、路径、头部和 body（hex 还原为 `Binary`），再用 `build_response` 生成响应并校验状态行、`content-length`、`content-type` 与 body。两条命令都应退出 `0`。

接口与拒绝策略见[配置库与 HTTP 协议](../../docs/architecture/services/服务配置与HTTP协议.md)。
