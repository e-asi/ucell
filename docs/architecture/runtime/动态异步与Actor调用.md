# 动态异步与 Actor 调用（2026-11-12 源码批次）

后续已补普通 async callee 自动执行和 async/Actor print 捕获，见[异步调用链与输出捕获](异步调用链与输出捕获.md)。本文保留直接入口批次的接口及当时限制。

在[标准库异步文件与 TCP](../services/标准库异步文件与TCP.md)上，新增 run/eval 的 async main、async 片段及单次 Actor 调用入口。两种公共 CLI（ucell、ucellc）共享实现，不调用 clang，也不生成临时可执行文件。功能源码通过编译与静态入口检查，实际执行验收仍待集中进行。

## 使用入口

```text
ucell run examples/dynamic-async/main.cer --json
ucell eval "await std::time::sleep_ms(1); 7" --async --json
ucell eval --stdin --program --json
ucell run-project examples/dynamic-async/project app.main --json
ucell run examples/async-timer/main.cer --actor Clock --handler After --arg '"ready"' --arg 1 --json
ucell run examples/dynamic-async/io.cer --allow-io --io-root DATA_DIR --json
```

上面是调用方式，本批没有执行这些程序。参数的引号需要由所用 shell 正确传入；`--arg` 中的字符串本身须带 .cer 字面量引号。

`run`、`eval --program` 和 stdin 完整程序自动识别无参数的 `async fn main`；普通同步 main 继续使用既有闭世界执行核。`eval --async` 把语句片段包装为 async 入口，由同一 HIR Context 推导尾表达式类型，顶层 locals 仍要求显式类型。单模块无需额外配置，多模块通过现有 load_dynamic 链接后执行 async main，限定名内建函数保持原身份；native 项目入口仍保持同步限制。

`--actor NAME --handler NAME_OR_ID` 选择源码中的 Actor 和 Handler。每个参数通过重复 `--arg CONSTANT` 传入：整数、bool、String、Option/Result、名义 struct/enum、Vec 常量构造及 Map/Binary 字面量复用 value_wire 的纯常量解析与类型校验，不执行参数源码。最多 64 个参数，总参数源码不超过 64 KiB。参数数量/类型、未知 Handler 等在创建运行时前给出诊断。

每次命令创建一个新 Actor，使用纯常量默认状态，只投递一次请求，结束后关闭服务；不保留状态供下一条命令使用，不是长期 Actor 服务。支持 run 和 eval --program/stdin；多模块 Actor 链接尚未开放。Actor 名与 Handler 名/编号需要匹配源码；该进程内数据运行入口不加载签名原生包。

## 编译和执行生命周期

Async main 被转换为私有无状态 Actor Handler，复用已有分段计划、Scheduler、等待注册表、定时器及 I/O driver。编译器校验和全部参数转换完成后，才创建 VM/服务并投递；取消、运行错误和完成都结束这次 owner 生命周期。

当前自动驱动只处理内建 sleep 与标准文件/TCP await。选中 Handler 的分段计划如果包含普通已声明 async callee，会在运行前返回 `E_UNHANDLED_AWAIT`；不会执行一半程序后等待无人提供的宿主结果。具体同步 helper、递归、段内循环/集合继续复用上一批可暂停调用栈。

标准 I/O 通过 `--allow-io` 显式启用，`--io-root` 仅在启用时可用，默认为当前工作目录。没有该选项却调用文件/TCP await，会在启动 VM 前返回 `E_IO_DISABLED`。文件写入、网络发送的外部效果不随 Actor 取消或报错回滚；前一批的限额、EOF 协议和关闭行为继续适用。

## 预算与输出

异步入口默认有 30 秒执行总 deadline，涵盖计算和等待；`--timeout-ms` 可覆盖。`--fuel` 跨 await 与同步 helper 累计扣减，`--max-depth`、`--memory-bytes` 进入 Owned 帧检查，运行统计通过 Actor owner 交回。异步调用深度的实现上限为 128，逻辑帧额度上限为 64 MiB；用户参数可以收紧，增大参数不会突破实现上限。

新增帧预算包括寄存器/父帧存储、逻辑 live values、操作输入副本的保守预留、Vec 构造/扩容和调用帧增长，并在恢复时检查新段及复制。fuel 单位由执行剖面计量，不代表 CPU 指令或耗时。单个集合操作和文件 syscall 内部仍不可抢占；I/O driver 缓冲、不可变 MIR、分配器和进程 RSS 不属于此帧额度，预算不是 OS 沙箱。

新增明确的 FuelExceeded/DepthExceeded/MemoryExceeded fault，并映射到动态 JSON 的 `E_FUEL`、`E_DEPTH`、`E_MEMORY`；取消/截止继续使用 `E_CANCELLED`/`E_DEADLINE`。宿主取消 flag 在控制线程接收等待时检查，通过 Call::cancel 撤销在途调用，不依靠更改 parked 帧的原始 atomic 唤醒。

JSON 继续保持一个报告对象、十进制字符串整数、Binary hex、显式 Result/Option variant、诊断和执行统计。新增 `checkedOnly` 与 `resultType` 元数据。正常业务 `Err` 是一个返回值，CLI 退出码仍为 0；编译诊断或运行时错误退出码为 1。同步 print 捕获保持原有行为；当前 async/Actor profile 不开放 print，stdout 捕获为空且 print 调用明确拒绝。

## 只编译模式与当前检查

```text
ucell run examples/dynamic-async/main.cer --check --json
ucell eval "await std::time::sleep_ms(1); 7" --async --check --json
```

`--check` 可用于同步、async 和 Actor 入口，完成解析、类型/所有权、lowering、闭世界 MIR 验证与入口参数转换；不创建 VM、时钟或 I/O 线程，不读取业务文件，也不发送网络请求。成功报告 `checkedOnly:true`、推导/声明的 resultType，result 和 stats 为 null，避免把未执行的结果或零统计当作运行验收。I/O root 的实际可访问性和运行预算只在执行阶段检查。

本批通过 async main、async snippet、显式 Actor 参数、async 多模块 main、I/O 入口的 --check；通过工作区 Cargo 编译衔接。主入口静态检查日志 `target/dynamic-async-main-source-check.log`，工作区日志 `target/dynamic-async-entry-workspace-check.log`。没有运行程序、I/O 示例、测试、Clippy、原生或 Linux 验收，旧增量缓存锁清理权限提示仍存在。

仍待开发：自动调度普通 async callee、async print 捕获、语言内多 Actor spawn/send/call 和服务常驻、Shell 会话、监督树、持久 socket API、嵌套 await、native Owned ABI。进程内单次 CLI 入口不等于上述完整服务能力。
