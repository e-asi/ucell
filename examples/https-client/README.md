# 纯 .cer HTTPS 客户端

用标准库直接说 HTTPS，没有任何 FFI：`tls_connect_with_ca` 建连接，`tcp_write` / `tcp_read_until` / `tcp_read_exact` 收发，`std::http::parse_response_head` 解状态行与头部。

## 直接跑

先在本机起一个 TLS 服务（示例证书由本地 CA 签发）：

```powershell
# 把 examples/http-service/service.conf 里的 tls = false 改成 true
cargo build -p cel -p celc --locked --offline
target/debug/cel.exe run examples/http-service/main.cer --allow-io --timeout-ms 300000
```

另开一个终端：

```powershell
target/debug/cel.exe run examples/https-client/main.cer --allow-io
# cel http service
# {"ok":true}
# certificate mismatch rejected
```

退出码 0 表示三段断言全部成立：

| 请求 | 断言 |
| --- | --- |
| `GET /`（`server_name = localhost`） | 200，正文等于 `cel http service\n` |
| `GET /health` | 200，正文等于 `{"ok":true}\n` |
| `GET /`（`server_name = not-the-owner.test`） | **`tls_connect` 本身必须失败**，否则证明前两个请求没做校验 |

第三条是这套示例的重点：能连上不算本事，能拒绝才算。因为 `tls_connect` 要等握手完成才返回，这一条在**连接阶段**就失败，而不是等到第一次写。

## 自动检查

```powershell
node examples/https-client/smoke.cjs target/https-client-check
```

脚本会临时把服务配置切到 TLS、起服务、跑客户端、断言三行输出、再请服务优雅退出，最后恢复配置。输出一份 `summary.json`。

## 访问公网

把 CA 换成编译进来的公共根集合即可，其余代码完全一样：

```cer
connect_example(): Result<u64, String> ->
    std::net::tls_connect("104.20.23.154:443", "example.com").
```

`server_name` 用于证书校验和 SNI，所以可以"连 IP、校验域名"。本机实测这条路径对 `example.com` 返回 200（不在自动脚本里，因为依赖外网）。

接口与边界见 [TLS：服务端与客户端](../../docs/architecture/services/TLS服务端.md)。
