# 多文件 .cer 编译与泛型单态化示例

代码使用 `module app.main;`、`import app.math;`、
公开函数与 `fn twice<T>`。

由 `examples/module-project/` 作为项目源码根：

```sh
ucellc check-project examples/module-project app.main
ucellc emit-project-llvm examples/module-project app.main output.ll
ucellc build-project examples/module-project app.main output
```

入口 `app.main.main` 链接为 `main`，其余跨模块函数使用
确定性的 LLVM-safe 名称。泛型函数按 `i64` 类型单态化。
示例最终返回 0。

当前同步静态项目还支持 struct/enum、String、Vec、数组/切片与递归 Option/Result，见 `examples/owned-project/`。用户类型采用独立名义身份，顶层声明默认导出、使用时要求显式 import；旧 pub 仅兼容解析。本例继续演示 scalar 泛型。

本目录演示同步原生项目。受管 `ucell run-project` 后续已支持 async main 与多文件 Actor，见[完整 JSON 服务](../json-service-project/README.md)；[文本/JSON 原生多文件示例](../native-codecs/README.md)也已执行。原生 Actor/async、动态库互操作与循环依赖仍不支持。
