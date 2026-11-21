# 用于直接编译续延的类型化异步 MIR

`ucellc-async-mir` pass 位于解析器受限的 `ContinuationPlan` 与未来的直接 LLVM 异步后端之间。

    cargo run -p ucellc -- emit-async-mir examples/continuations/native-source.cer

该类型化 IR 由以下部分组成：

- 稳定的数值帧槽位，带类型与引入状态；
- 类型化标量常量、拷贝、一元与二元表达式；
- 显式槽位赋值与终止返回动作；
- 类型化 await 参数、确定性 await 序号、结果槽位、下一个恢复状态与完成边；
- 跨 await 状态的编译期确定初始化检查。

该 pass 会拒绝：await 之外的任意函数调用、状态借用、尚未由 CFG 表达的嵌套控制流、无符号负字面量、非法数值运算符与类型不匹配。它绝不会尝试静默降级不受支持的程序。

引导阶段的 AOT 打包原生生成器现在会在发射既有兼容剖面之前校验该 MIR。下一步是从该 MIR 生成原生直接状态机，而不在生成的访客库中嵌入解析器或源码解释器。

仅为源码；未执行任何中间 cargo 命令。
