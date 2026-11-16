# Shell 模块源码

此目录是 `--module-root` 指向的源码根目录。`app.math` 位于 [app/math.cer](app/math.cer)，它直接导入 [app/model.cer](app/model.cer) 中的 `app.model`。[app/async_math.cer](app/async_math.cer) 增加普通异步函数、定时器和跨 await 的 `Counter` 值。库模块不需要定义 `main`。

从仓库根目录只检查 [module-session.txt](../module-session.txt)：

```powershell
Get-Content -Raw examples/shell/module-session.txt | cargo run -p ucellc -- shell --module-root examples/shell/modules --check --json
```

此命令只编译、检查并保存符号绑定，不执行 CER 业务表达式。示例先加载 `app.math`，用函数返回值推断并保留 `Counter` 类型，再显式加载 `app.model` 以在 Shell 中直接引用其类型名和枚举构造器。`:modules` 区分直接导入的模块和包括依赖在内的全部已加载模块；传递依赖不会自动成为 Shell 的直接导入。

异步模块示例位于 [async-session.txt](../async-session.txt)：

```powershell
Get-Content -Raw examples/shell/async-session.txt | cargo run -p ucellc -- shell --module-root examples/shell/modules --check --json
```

加载 `app.async_math` 后可使用 `await app.async_math.relay(count)`，或者把 `await app.async_math.delayed_counter(clone(counter))` 的返回值保留为新绑定。顶层 await 自动识别，不加 `--async`；每轮完成后才处理下一轮，模块重载不会改变正在执行的请求。异步示例在两端 CLI 各通过 21 个静态请求，没有执行 CER 或定时器。

`:reload` 从源码根目录重新读取所有已选择模块及其依赖，检查整个候选图、已有 Shell 函数定义和保存值的完整类型形状后，才替换已加载快照。`:load app.math` 再次加载已有模块时也执行这套检查。两者都不会调用模块的 `main` 或重新计算已有绑定；没有重载命令时，Shell 继续使用此前检查通过的内存快照。

可以在交互会话保持打开时修改源码，检查替换行为：

- 只修改 `twice` 的函数体，保持参数和返回类型不变；`:reload` 通过后，新提交的 `next(...)` 使用新实现。
- 把 `twice` 的返回类型改成与 Shell 中 `next` 不兼容的类型，或者删掉该函数；重载失败，原模块和 `next` 定义仍然保留。
- 改变 `Counter` 的字段类型或字段结构；若仍保存着 `counter`、`reading` 等受影响绑定，重载失败。先用 `:drop NAME` 删除所有受影响绑定，或用 `:reset` 清空会话，再加载兼容的候选上下文。

以上是预期语义和手工检查步骤，尚未作为运行验收结果。发布候选快照是原子的；多个源码文件的读取本身不是文件系统事务，编辑多个文件后再发起重载。模块命名、路径、导入环和公开类型检查沿用项目链接器的规则。每个文件最多 64 KiB、4096 token，整个图最多 64 个模块和 1 MiB 源码。该入口支持普通同步/异步函数和类型，异步效果仅开放 `std::time::sleep_ms`；Actor、后台任务及业务文件/网络 I/O 不属于本批 Shell 范围。

两端 CLI 的本会话 14 个请求已通过 `--check`；[Rust 静态示例](../../../crates/ucell-eval/examples/shell_module_check.rs)还通过改写临时源码检查拒绝后旧快照继续编译的行为。没有执行 CER。泛型模板沿用按具体调用实例检查的规则，未实例化体的类型/所有权错误可能到首次调用才报告。

普通异步函数内的 await 暂限函数根层 let、表达式或 return；嵌套表达式、循环或条件分支里的 await 会拒绝。异步 helper 的根层 let 暂需显式类型，异步泛型函数和异步函数体直接调用泛型模板也暂不支持。独立的 await 参数/绑定列表不受合成结构体 256 字节总量限制，内部最多传递 256 个值；Shell 用户绑定仍限 64 个。
