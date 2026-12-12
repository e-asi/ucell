# 多文件混合：标量 + tagged 私有原生 ABI

```sh
celc check-project examples/mixed-project app.main
celc emit-project-llvm examples/mixed-project app.main mixed.ll
celc build-project examples/mixed-project app.main mixed
```

静态链接器产出一份原生 LLVM 镜像：被导入的标量辅助函数各自返回独立的 `i64`，
返回 `Result` 的函数则返回 `{ i8, i64 }`。这**不是**动态导入、
**不是**跨 CodeImage 热切换，也**不是**稳定的 FFI ABI。
**未执行**编译、原生测试、CI 或基准。
