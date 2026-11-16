# 静态多文件 Tagged ABI（源码实现，尚未运行）

`app.api` 公开 `read` / `forward` / `increase`，分别构造、
传递和通过 `?` 展开 `Result<i64,bool>`；`app.main`
使用 `import app.api` 调用它们。

```sh
ucellc check-project examples/tagged-project app.main
ucellc emit-project-llvm examples/tagged-project app.main linked.ll
ucellc build-project examples/tagged-project app.main tagged-app
```

`ucellc-project` 静态解析并重命名函数；
`ucellc-mir::tagged` 产生显式标签控制流；
`ucellc-llvm::tagged_llvm` 传递 LLVM
`{ i8, i64 }` 聚合参数和返回值。成功的原生进程退出码
是 0，而不是把 `Ok(42)` 当作进程退出码 42。

这是单个 LLVM 原生构建产物中的 PRIVATE ABI。
不支持把已编译的独立模块、DLL、热更新 CodeImage、
跨版本 Actor 状态或 FFI 通过这个约定互操作。

2026-11-12 源码扩展：同步静态项目已允许混合具体类型函数、scalar 泛型及更丰富的类型。含用户聚合、String、Vec 或递归 Sum 的项目由共享路由进入递归 Typed MIR/LLVM；本例的浅层 Tagged 路径仍保留。新类型示例见 `examples/owned-project/`，本批未执行运行验收。

源码及测试已经提交，未运行 Rust 编译、LLVM 校验、clang
或跨平台测试。
