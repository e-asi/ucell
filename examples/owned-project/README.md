# 多文件 Owned 类型开发示例

本例将 Owned struct/enum、String、Vec、嵌套 Option/Result 和固定数组/快照切片放入同一静态项目。`app.model.Document` 与 `app.shadow.Document` 保持不同的名义类型；入口使用 `app::model::Document` 等全限定类型名，函数支持点分和 `::` 两种限定写法。

由 `examples/owned-project/` 作为源码根：

```text
ucellc check-project examples/owned-project app.main
ucellc emit-project-mir examples/owned-project app.main linked.mir
ucellc emit-project-llvm examples/owned-project app.main linked.ll
ucellc build-project examples/owned-project app.main owned-project
```

顶层声明默认导出，通过显式 import 使用；旧 pub 仅兼容解析，fn 关键字可省略。短名要求唯一的导入候选，多个模块导出同名类型时使用完整路径。类型与函数分别使用确定性的链接名称，链接器重写类型、构造器、记录字面量和匹配模式，然后统一交给现有类型/所有权检查及 MIR/LLVM。

本版静态项目的模块段、函数名和用户类型名要求 ASCII 标识符，字段名继续沿用语言规则。

`app.edit.title_bytes` 使用集合 for 遍历跨模块 Owned 记录，调用端通过 clone 保留原 Vec。

本批只做必要 Cargo 编译衔接，示例尚未运行。后续泛型增量已允许普通同步函数以 Owned/名义类型实例化 T；见 `examples/generic-owned/`。也可通过 `ucell run-project examples/owned-project app.main --json` 使用新动态后端源码。Actor/async、动态库互操作、跨 CodeImage 热更新与泛型类型声明仍另行开发。
