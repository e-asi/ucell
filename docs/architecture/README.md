# 架构与实现

普通源码由 `ucell` 或 Shell 交给 `ucell-eval`。编译器完成词法、语法和类型检查并生成 Typed MIR，VM 执行 MIR。原生构建另外经过 LLVM 生成平台产物。系统层负责 Actor 生命周期、异步调度、文件、传输和节点发现。

| 主题 | 建议从这里读 |
| --- | --- |
| 编译器 | [类型化异步 MIR](compiler/类型化异步MIR.md) · [所有权流分析](compiler/所有权流分析-P0.md) · [LLVM 构建目标](compiler/原生LLVM构建目标.md) |
| VM、Actor 与异步 | [运行时原型决策](架构决策-0001-运行时原型.md) · [监视与监督](runtime/Actor生命周期监视与监督.md) · [原生 ABI](runtime/原生ABI-v1.md) |
| 系统 I/O 与服务 | [异步文件与 TCP](services/标准库异步文件与TCP.md) · [.cer 的 TCP 服务](services/持久TCP与cer服务.md) · [连接与停机](services/启动参数连接控制权与优雅停机.md) |
| 网络与节点 | [节点发现](network/分布式节点与发现.md) · [节点间 TCP](network/节点跨机TCP与地址发现.md) · [底层通信协议](../基础设施实现/网络通信/Actor通信-总览.md) |
| 打包与热更新 | [常驻服务签名源码发布](release/签名热发布与远程目录切换.md) · [预编译 Actor ARB](release/原生ARB打包.md) · [ARB 包格式](release/ARB包格式-暂行.md) · [热升级安全点](release/热升级安全点.md) |

按实现查找 Rust package 见[系统源码索引](../../src/README.md)。各主题目录保留详细设计与当时的实现边界。
