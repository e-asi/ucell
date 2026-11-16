# 纯 .cer HTTP 服务

```
cargo build -p ucell -p ucellc --locked --offline
target/debug/ucell.exe run examples/http-service/main.cer --allow-io --timeout-ms 3600000
```

另开终端（`--noproxy` 用于跳过本机代理，否则 curl 会把请求发给代理端口）：

```
curl.exe --noproxy '*' -i http://127.0.0.1:4050/
curl.exe --noproxy '*' -i http://127.0.0.1:4050/health
curl.exe --noproxy '*' -o NUL -w "%{http_code}\n" http://127.0.0.1:4050/nope
curl.exe --noproxy '*' -i -X POST --data-binary "hello" http://127.0.0.1:4050/echo
curl.exe --noproxy '*' -o NUL -w "%{http_code}\n" -X POST -H "Transfer-Encoding: chunked" --data-binary "hello" http://127.0.0.1:4050/echo
```

| 请求 | 结果 |
| --- | --- |
| `GET /` | 200 `ucell http service` |
| `GET /health` | 200 `{"ok":true}` |
| `POST /echo` | 200，回显请求体（`Content-Length` 或 chunked） |
| `POST /shutdown` | 200 `shutting down`，随后服务排空并退出（退出码 0） |
| 其它路径 | 404 `not found` |
| 畸形头部 | 400 `bad request` |
| 请求体超过 64 KiB | 413，并关闭该连接 |
| 畸形 chunk 流 | 400，并关闭该连接 |

监听地址来自 `service.conf`，由 `std::config` 解析后拼成 `host:port`；两个 Worker 共享同一个监听器并发 accept，同一连接上可连续处理多个请求，带请求体的请求（含多块 chunked + trailer）读满后连接仍可复用。

accept 与读头、块读取都使用停机感知变体：`POST /shutdown` 先把自己的响应写回，再置停机标志，随后两个 Worker 中停在 accept 或读中的等待都会被中断，服务在毫秒级退出。本机实测从发出停机请求到进程退出约 68 ms（含一次请求往返）。

## TLS

把 `service.conf` 里的 `tls` 改成 `true` 即以 HTTPS 提供服务（`server.cert` / `server.key` 指向 PEM 文件）：

```
tls = true
cert = examples/http-service/tls/cert.pem
key = examples/http-service/tls/key.pem
```

```
curl.exe --noproxy '*' -k -i https://127.0.0.1:4050/
```

`tls/` 下是本地 CA（`ca.pem`）签发的测试证书（`cert.pem`，CN=localhost，SAN 含 `DNS:localhost,IP:127.0.0.1`），客户端把 `ca.pem` 当唯一信任锚即可严格校验；用 curl 时因为没导入该系统 CA，仍需 `-k`。TLS 之后所有接口、keep-alive、chunked、`/shutdown` 行为与明文完全一致，因为 `tls_listen` 返回的句柄与 `tcp_listen` 同型。

自动化验证：

```
node examples/http-service/smoke-tls.cjs target/https-service-check
```

脚本会临时把配置切成 TLS、跑握手/路由/复用/请求体/明文拒绝/名字不匹配拒绝/优雅停机，最后恢复配置。握手用 `ca.pem` 严格验证（不是 `rejectUnauthorized: false`）。后端是 rustls（ring），细节与边界见[TLS：服务端与客户端](../../docs/TLS服务端.md)，纯 .cer 客户端见 [https-client](../https-client/README.md)。

没有 HTTP/2、HTTP/3、静态文件服务；请求体上限 64 KiB，块体解码上限同为 64 KiB。

功能检查（启动真实服务、发真实请求）：

```
node examples/http-service/smoke.cjs target/http-service-check
```

脚本会占用 `127.0.0.1:4050`，运行前请确认端口空闲。
