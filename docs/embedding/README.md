# 宿主集成与原生扩展

Cel 有三种不同集成方向。Rust 程序可作为 Cel 的宿主，Cel 项目可调用本机 NIF，原生 Actor 则以访客 ABI 交给运行时加载。先确定谁拥有运行时、谁拥有资源、调用能否挂起。

| 集成形式 | 源码与示例 |
| --- | --- |
| Rust 执行 Cel 源码 | [`cel-eval`](../../src/cel-eval/src/lib.rs) 的 `evaluate`、`evaluate_with_runtime`、`evaluate_project_with_runtime` |
| Rust 管理 Actor 或编排底层效果 | [运行时 API 和 crate 索引](../runtime-api/README.md) · [VM 与 Actor 桥](../../examples/vm-actor-bridge/) |
| 为项目提供 Rust NIF | [Rust NIF 工程](../../examples/rust-nif/) · [加载与参数适配](../../src/cel-nested-vm/src/nif.rs) |
| 同步原生 Actor | [C 头文件](../../include/cel_guest_abi.h) · [同步 ABI](../architecture/runtime/原生ABI-v1.md) · [原生访客](../../examples/native-guest/) |
| 异步可恢复访客 | [异步 ABI](../architecture/runtime/原生异步ABI.md) · [异步访客](../../examples/native-async-guest/) |
| 原生 C 接入 | [C 互操作](../architecture/runtime/原生ABI-C互操作.md) · [当前 Rust ABI 定义](../../src/cel-abi/src/lib.rs) |

## Rust 宿主

普通源执行需要明确输入是 `Mode::Program` 还是 `Mode::Snippet`。设置 `Options` 实施深度、逻辑内存、输出、期限和取消约束。需要 I/O、Actor 组、节点和原生段时配置 `Runtime`。运行结果需要检查 `Execution` 中的业务结果、输出和运行错误，同时处理前端返回的诊断集合。宿主自身有事件循环时，用对应的等待完成和唤醒接口承接 I/O 与调度。

库内部 Rust `pub` 界面按当前源码版本记录。构建中锁定 Cel crate 对应版本，ABI 边界按下文的显式版本和布局约束检查。

## NIF

项目用 `{nifs, [{名称, "native/目录"}]}.` 声明，在宿主加载受信任的 `cdylib`。从 `.cer` 按模块名限定调用。扩展实现导出版本符号 `cel_nif_abi_version` 和函数符号 `cel_nif_<func>`，按支持的 ABI 管理出参及释放钩子。由宿主认可类型标签和布局，返回值必须符合签名。借用实参只在约定的调用期间有效。原生代码按进程权限运行并与宿主共享崩溃边界。

含 NIF 的服务使用对应平台库与 `run-project`。便携源包的发布途径见[构建制品表](../deployment/README.md)。编写或部署 NIF 时校验 ABI、目标架构、运行库以及回调是否会阻塞宿主 Worker。

## C ABI 与原生 Actor

| 项目 | 同步访客 | 异步访客 |
| --- | --- | --- |
| 导出入口 | `cel_guest_v1` | `cel_guest_async_v1` |
| 描述符 | Magic、版本、回调、尺寸及布局 | Magic、版本、续延描述与启动、恢复、释放能力 |
| 运行所有者 | 宿主安排调用和状态提交 | 宿主持有活动帧、等待来源和完成事件 |
| 状态迁移 | 按签名版本和迁移回调检查新旧契约 | 需要匹配帧／检查点契约，保存继续位置与受管理值 |
| 安全释放 | 调用期间保持输入输出和代码映像有效 | 取消、迟到完成、释放帧与卸载代码需要协调 |

ABI 容器用长度、容量和显式结果状态表达可读写范围。指针的归属与销毁由描述符对应契约决定。宿主在回调返回前保持所需缓冲有效，访客需要长期保存的数据要按约定接管或复制。原生值链接符号、临时分配与计量上下文见[Rust 运行时 API](../runtime-api/README.md#c-abi)。不要跨宿主域传进程内 Heap 句柄或原生指针作为业务载荷。

迁移、发布和并发回调要以[运行中切换设计](../architecture/release-durability.md)为准。API 调用返回成功只确认 ABI 层结果，语言业务错误仍可能位于输出值中。
