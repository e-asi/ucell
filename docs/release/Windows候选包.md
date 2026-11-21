# ucell Windows x64 候选包

解压后进入包含 `ucell.exe` 的目录。包内包含直接运行源码的 `ucell.exe`、编译器 `ucellc.exe`、节点发现进程 `ucell-noded.exe`、原生值运行库和参考 HTTP 服务。三个程序均支持 `--version`。`BUILD-INFO.json` 记录版本、构建目标、Rust 工具链及锁文件摘要，`SHA256SUMS.txt` 记录包内各文件的 SHA-256，`THIRD-PARTY-NOTICES.txt` 索引依赖及工具链许可文件。

三个程序使用 Microsoft Visual C++ 运行库。Windows 缺少 `VCRUNTIME140.dll` 或 `VCRUNTIME140_1.dll` 时，请从 Microsoft 安装 x64 Visual C++ Redistributable，版本应至少与构建工具相同。[Microsoft 下载说明](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)

```powershell
.\ucell.exe run examples/http-service/main.cer --allow-io --service --control-handler Server::Run --control-handler Worker::Run --request-timeout-ms 2000 --service-status-ms 1000
```

在另一个终端检查服务并请求停机。

```powershell
Invoke-RestMethod http://127.0.0.1:4050/health
Invoke-RestMethod -Method Post http://127.0.0.1:4050/shutdown
```

默认绑定 `127.0.0.1:4050`。端口冲突时，修改 `examples/http-service/service.conf` 中的 `server.port`。服务以 `/health` 返回成功为就绪标志。`/shutdown` 是参考服务的本地操作入口，保持示例监听地址为回环地址。

受管执行直接使用候选包。LLVM 原生运行和预编译需要构建机安装 Windows x64 clang、MSVC 链接工具及 Windows SDK。把 clang 放在 `PATH` 中，或将 `UCELL_CLANG` 指向它的绝对路径。服务命令追加 `--native-segments native-cache` 即可启用原生执行。编译器从自身目录的 `lib/ucell_value_runtime.lib` 查找原生值库，`UCELL_VALUE_RUNTIME_LIBRARY` 可覆盖该路径。

## 部署同步原生程序

单文件 `build` 可以解析随包标准库导入。项目自己的跨模块导入用 `build-project` 编译。

```powershell
.\ucell.exe build APP.cer APP.exe
.\ucell.exe build-project PROJECT_ROOT app.main APP.exe
.\APP.exe
```

构建完成后复制 `APP.exe` 和应用自己的数据文件到目标机，直接运行。目标机提供相应的 Windows x64 和 Microsoft Visual C++ 运行库。LLVM 中间文件保留在构建机，原生值库按需静态链接进 `APP.exe`。原生产物采用进程的标准输出和退出码；依赖 VM 的燃料、取消和 JSON 报告时使用 `ucell run`。`ucellc build`、`ucellc build-project` 使用同一编译路径。

`ucell.exe run --help` 查看服务和签名更新参数。`ucell-noded.exe --help` 查看节点发现参数。启用 TLS 时，在服务配置中填写部署方自己的证书和私钥路径。

升级可执行文件时，将新 ZIP 解压到独立目录，把自己的配置和签名信任设置迁入新目录，排空旧进程后再启动新版本。用 `/health` 确认可用。启动失败时可停掉新进程，再从原目录启动旧版本。二进制换版会重启进程，内存中的 HTTP 记录随进程结束清空。需要在同一进程中保留这些记录时，使用签名源码在线更新。

仓库中可用 `scripts/package-windows-candidate.ps1` 从当前源码构建带版本号的 ZIP。候选包面向本机 Windows x64 验收。原生 AOT 验收涵盖 `ucellc build`，部分实验性代码生成命令仍采用仓库开发工作流。
