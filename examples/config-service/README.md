# 配置库（std::config）

在仓库根目录执行：

```
cargo build -p ucell -p ucellc --locked --offline
target/debug/ucell.exe run examples/config-service/main.cer
target/debug/ucellc.exe build examples/config-service/main.cer target/config-native.exe
target/config-native.exe
```

两条命令都应退出 `0`。示例解析一份基础配置，再合并一份只覆盖 `server.port` 的生产覆盖层，然后按类型读回：

- `server.port` 取覆盖层的 `9090`，`server.host` 保留基础层的 `0.0.0.0`
- `log.level` 来自默认段，`log.debug` 缺失时回落到 `false`
- `std::config::get` 命中整键，缺失键返回 `None`

接口与边界见[配置库与 HTTP 协议](../../docs/architecture/services/服务配置与HTTP协议.md)。
