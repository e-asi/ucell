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

当前仅支持本地静态 DAG 依赖的同步标量函数；
跨模块 Actor/结构体/动态库与循环依赖尚未实现，必须报错，
**不能**忽略。源码和测试用例尚未编译/执行。
