# 原生文本/JSON 与多文件 Actor

按用户要求继续 .cer 完整服务主线，不跑性能基准和全量测试。

本批完成：

- LLVM 通过私有指针 ABI 调用原生值运行时，全部 21 个文本/JSON 纯函数可生成和执行原生代码；按需自动构建/静态链接，返回 Owned 值接现有深释放。输入输出有界，失败分配回收，MSVC CRT 对齐。
- 离线项目链接器支持受管 Actor：模块限定名、ActorRef、消息选择器、spawn/stop 等类型实参、状态/Handler/升级体重写；直接导入、名义类型隔离和歧义拒绝继续生效。补齐模块中 Json/纯函数解析及保留标准函数名检查。
- 增加原生单文件/多文件示例及五模块 JSON 服务，复用同一组 TCP 场景。

最终验证：

| 检查 | 结果 |
| --- | --- |
| cargo build -p ucellc -p ucell --locked --offline | 通过 |
| cargo test -p ucell-value-runtime native_codec_ --locked --offline | 2 项通过 |
| cargo test -p ucell-eval actor_project_ --locked --offline | 2 项通过 |
| native-codecs/smoke.cjs | 3 个原生构建/执行及受管输出核对通过；21 个接口、容器/循环、非法输入、精确数字、Result 退出路径 |
| json-service-project/smoke.cjs | 5 个 CLI 进程通过；长度/行协议、半包/粘包、非法输入恢复、精确数字、跨模块 Actor 状态、DNS 客户端 |

测试中修正了新示例的字符串转义与显式 clone、测试临时目录时钟碰撞及 Actor 初值使用保留常量的问题。构建仍出现已有增量编译锁文件删除权限警告，不影响本批命令通过。没有做内存工具验收、性能采样、全量、Linux 或跨机器验证。

当前边界：原生支持同步值函数，原生 Actor/async 的 heap/call 帧支持仍待补齐；多文件 Actor 运行于受管 VM，入口是参数为空的 main/async main，不开放项目 --actor 直入及 Shell Actor 导入；项目 Actor 身份包含模块路径。系统 DNS、socket 资源控制权和启动参数仍沿用前批限制。1.0 尚未完成。

复查：[接口与边界](../architecture/compiler/原生文本JSON与多文件Actor.md)、[原生示例](../../examples/native-codecs/README.md)、[多文件服务](../../examples/json-service-project/README.md)。最终场景日志和源码 SHA-256 存于同名验证目录。
