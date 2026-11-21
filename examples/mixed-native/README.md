# .cer 混合标量 / tagged 原生 LLVM（仅源码）

```sh
ucellc check examples/mixed-native/main.cer
ucellc emit-mir examples/mixed-native/main.cer
ucellc emit-llvm examples/mixed-native/main.cer mixed.ll
ucellc build examples/mixed-native/main.cer mixed
```

`twice` 的 LLVM 签名是 `i64 (i64)`；`read` 与 `main` 返回私有 tagged 聚合
`{ i8, i64 }`。这个标量函数可以在 `Ok(twice(...))` 内部、
以及在 `read()?` 的成功分支里被调用，而无需使用整数哨兵编码。
原生成功时返回进程退出码 0。

这条路径**只**接受同步函数，且返回类型必须是显式标量或浅层 `Option/Result`。
它拒绝隐式的 sum 到标量解包、从标量返回函数里使用 `?`、
不支持的泛型/Actor/async/FFI 签名，以及异构 tagged 编译单元里的 `void` 返回函数。

这些都只是已提交但**未编译/未执行**的编译器源码、测试与演示文件，
不是经过验证的二进制发布。
