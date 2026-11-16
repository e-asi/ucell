# Owned 泛型函数源码示例

`main.cer` 展示同一泛型函数用在 String、Vec、Map、Binary、已声明 struct/enum 和嵌套 Option/Result 上，以及泛型 helper 嵌套调用、推导式和具体容器操作。`app/main.cer` 展示同一能力与多文件名义类型链接共存。

未写约束的 `T` 可以绑定布局有效的具体类型。`T:Scalar` 仍只接收 i64/u64/bool，`T:Integer` 只接收 i64/u64，`T:Bool` 只接收 bool。String、string 和 Text 使用同一 String 类型；不同用户声明仍保持各自名义身份。

函数在调用点单态化，完整类型树会替换函数签名和局部类型；每个具体函数继续接受普通类型与所有权检查。传递 Owned 实参会移动该实参，泛型调用不会替调用者隐式 clone。示例在需要保留来源时显式使用 `clone`；`copy_items` 也显式克隆每个元素。

仅在返回类型出现的参数可以从上下文推断，例如 `let values:Vec<String>=empty();`。缺少上下文的 `empty()` 仍不能猜出元素类型。数组、Map、推导式输出和 Some/None/Ok/Err 的上下文会向内传递，已有 i64 变量不会被当作 u64 隐式转换。

```text
ucellc check examples/generic-owned/main.cer
ucellc check-project examples/generic-owned app.main
ucellc emit-project-mir examples/generic-owned app.main
```

本批只提供源码，尚未运行这些命令。当前仍不提供泛型 struct/enum 声明、trait/方法派发、函数值/闭包、Actor/async 泛型或跨 CodeImage 泛型 ABI。容器键、Copy 元素、布局与容量限制沿用具体类型的现有规则；单态化仍有 256 个实例、类型嵌套深度 16 和有界类型描述符限制，无法无限扩张实例。
