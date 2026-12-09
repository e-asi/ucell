# 网络服务与分布式节点

## 从字节流到服务

TCP 提供字节流。应用可用 `std_tcp:recv` 进行有界读取，或用帧 API 按 `Packet2`、`Packet4`、`Line` 等应用边界收发。长度帧上限须由调用方按业务大小设置。正常 EOF、完整空帧、超时及截断应分别处理。TLS 连接仍通过持有的 TCP/TLS 句柄读写。HTTP/1 的头部和正文有各自读限和期限。用相应会话模块处理 HTTP/2、HTTP/3 和 WebSocket。

| 工作 | 标准库与示例 |
| --- | --- |
| 监听、连接和分帧 | [TCP](../api/std_tcp.md) · [TCP 服务](../../examples/tcp-service/README.md) |
| TLS、证书和 DNS | [TLS](../api/std_tls.md) · [DNS](../api/std_dns.md) · [HTTPS 客户端](../../examples/https-client/README.md) |
| HTTP 报文及应用请求 | [HTTP 编解码](../api/std_http.md) · [HTTP/1 连接](../api/std_http1.md) · [HTTP 参考服务](../../examples/http-service/README.md) |
| HTTP/2、HTTP/3、WebSocket | [HTTP/2](../api/std_http2.md) · [HTTP/3](../api/std_http3.md) · [WebSocket](../api/std_ws.md) |
| 文件与配置 | [文件](../api/std_fs.md) · [配置](../api/std_config.md) |

```powershell
cel run examples/http-service/main.cer --allow-io --service --control-handler Server::Run --control-handler Worker::Run --request-timeout-ms 2000
```

服务从配置决定绑定地址、TLS 和连接策略，以实际健康接口确认就绪。启动参数用 `--` 传入。控制入口长期持有监听与监督结构，业务 Handler 使用有限请求期限。请求期限包含准入后的排队时间，Socket 的单次读写也可另设操作期限。将输出捕获与运行状态区分开，周期状态用 `--service-status-ms`，浏览器 Observer 用 `--observer`。排错先核对文件权限、监听地址、协议配置、控制 Handler、连接关闭与请求超时。

`--allow-io` 启用受管 I/O，`--io-root` 约束文件访问的根。配置真实部署时按[系统原语说明](../runtime-api/system-primitives.md)校验路径、连接所有者和权限。应用 TLS 与节点认证属于不同连接。

## 分布式节点

同机回环演练使用三个终端。供本机测试的导出服务为仓库中的远程 Ref 示例。先启动发现，再启动等待对端的服务，最后运行客户端。

```powershell
cel-noded --listen 127.0.0.1:45369
```

```powershell
cel serve-node examples/remote-ref/service.cer --actor Counter --export counter --export-handler Add --export-handler Echo --export-handler Merge --export-handler Total --export-handler Mirror --node beta@127.0.0.1 --accept alpha@127.0.0.1 --local-dev --max-requests 3
```

```powershell
cel node names 127.0.0.1:45369
cel run examples/remote-ref/client.cer --node alpha@127.0.0.1 --connect beta@127.0.0.1 --local-dev --json
```

远端先以名字和导出获取目标，调用双方需要匹配的 Actor、Handler 和契约。远程回复仍通过 Ref 选择性接收。导出时显式列出可调用 Handler。能编码的普通值可传输，socket、共享表等本地能力由各自节点维护。断线或代次变化后重新查询目标，旧请求按期限或失败路径结束。请求重新提交时应按业务的幂等与对账策略处理。

跨机部署每台主机运行发现进程，配置双方可达的监听和发布地址、对端发现地址以及 `--cookie-env`。根据部署需要启用发现远程查询。用 `cel node lookup IP:PORT NAME@HOST` 区分登记问题与业务握手问题。远程创建还需预装与准入签名入口。多入口或跨节点更新使用 [协调发布](../deployment/hot-update.md)。

[远程 Ref 源码与命令](../../examples/remote-ref/README.md) · [节点选项](../guide/cli.md#节点准入与签名扩展选项) · [传输与代次设计](../architecture/io-distribution.md)
