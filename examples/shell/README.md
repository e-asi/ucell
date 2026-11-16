# Shell 与会话绑定（开发源码）

`ucell shell` 与 `ucellc shell` 提供同一个交互入口，支持同步表达式、普通 `async fn` 与顶层 `await`。会话保存实际的类型化值，每轮只执行新提交的源码；此前的初始化、打印和函数调用不会因下一轮求值而重放。普通 `eval` 仍是独立求值，Actor 常驻请求使用 `serve`。

本目录是功能开发示例。`session.txt` 已通过 `shell --check --json` 静态检查，尚未执行业务表达式或完成运行验收。下面的数值说明是预期语义，不是实测输出。

```text
ucell shell
ucellc shell --json
ucellc shell --check --json
```

交互时一行是一份提交。例如依次输入：

```cer
let count:i64=2;
count += 3;
count
let values:Vec<i64>=vec_new();
vec_push(values,count);
values
fn twice(value:i64)->i64 { return value*2; }
twice(count)
```

`count` 的预期结果为 `5`，`values` 为包含 `5` 的 Vec，最后一式为 `10`。根层 `let`、已有绑定的赋值和集合修改在成功后保留；块内或循环内声明的局部变量不会成为会话绑定。源码的尾表达式作为该轮结果，Parser 当前不区分尾表达式是否带分号。

函数与类型声明须单独提交，不能与本轮语句混在同一份输入里。多行源码用 `:begin` 和 `:end` 包围：

```text
:begin
fn increment(value:i64)->i64 {
    return value+1;
}
:end
increment(count)
```

函数采用显式参数，不捕获 Shell 变量。`fn`、`async fn`、`struct` 和 `enum` 定义经过检查后发布，同名定义替换也先检查整个候选上下文。若类型替换会改变已保存绑定的形状，先用 `:drop NAME` 删除受影响绑定，或用 `:reset` 清空会话。

| 命令 | 含义 |
|---|---|
| `:help` | 查看控制命令 |
| `:bindings` | 查看绑定名称及类型，不展开值 |
| `:definitions` | 查看保存的函数与类型名称 |
| `:load MODULE` | 加载含同步/异步函数及类型的模块，检查候选上下文后发布 |
| `:reload` | 重读并检查所有已选择模块及依赖，通过后替换快照 |
| `:modules` | 查看直接导入和全部已加载模块 |
| `:drop NAME` | 删除一个绑定，之后可用 `let` 重新声明 |
| `:reset` | 清空绑定、定义和模块快照 |
| `:begin` / `:end` | 开始积累多行源码 / 提交积累内容 |
| `:abort` | 丢弃尚未提交的多行源码 |
| `:quit` | 退出会话 |

已有绑定使用赋值更新，重复 `let` 声明同名绑定仍然报错。片段内不能使用 `return`；需要提前返回的逻辑应放在带返回类型的函数定义中。Owned 值在本轮结束时必须仍可用于保存，因此传给会消费参数的 helper 时使用显式 `clone`：

```cer
fn identity(value:String)->String { return value; }
let label:String="ucell";
identity(clone(label))
label
```

每轮使用私有值快照。解析、类型、所有权或运行失败不会发布本轮的候选绑定。例如 `count += 1; assert(false);` 运行失败后，下一轮 `count` 仍读到此前成功提交的值。失败前的捕获输出仍属于该轮报告；它不是可撤回的外部显示。`--check` 只检查源码和 MIR，并保存后续检查所需的符号绑定，不执行 `assert` 或其他业务表达式，也不证明运行时不会失败。

顶层 `await` 自动选择异步执行，不需要 `--async`。普通异步函数和 `std::time::sleep_ms` 可以直接使用，异步返回值也能成为下一轮的绑定：

```cer
async fn delayed(value:i64)->i64 { await std::time::sleep_ms(1); return value+1; }
let next=await delayed(count);
next
await std::time::sleep_ms(1);
count
```

Shell 每轮串行处理，当前请求完成后才接收下一轮执行或模块重载。等待计入本轮超时；取消、超时或运行失败时清理本轮等待并丢弃候选绑定，已保存值保留。完整执行成功后，跨 `await` 的赋值与新绑定一起提交，不重放已完成的片段。`--check` 不等待定时器、不调用异步函数，只检查分段及其参数、返回类型和绑定。

`await` 可初始化 `let`、作为独立表达式或函数 `return` 的值，也可处于 if/else、while、集合 for 和嵌套块内部。支持 break/continue 和 helper 提前返回；Shell 提交本身仍禁止 `return`。表达式/参数中的 await、await 条件、match 内跨段控制及异步泛型尚未开放。各层局部使用 HIR 推导，示例见 [async-inference.txt](async-inference.txt)、[async-control.txt](async-control.txt) 和[模块控制流会话](async-control-module.txt)。详细边界见[异步控制流](../../docs/异步控制流.md)。

`--json` 使用逐行 JSON 输出，业务 `print` 捕获在请求报告内。普通模式便于人工交互。可以将 [session.txt](session.txt) 作为 stdin 输入；Windows PowerShell 的只检查示例：

```powershell
Get-Content -Raw examples/shell/session.txt | cargo run -p ucellc -- shell --check --json
```

已使用 `ucellc shell --check --json` 检查上述会话，全部提交通过，日志为 `target/repl-example-source-check.log`；没有执行 CER 业务表达式。去掉 `--check` 会实际执行会话内容，此模式尚未运行。`--check` 模式中若任意提交失败，最终进程退出码为 1；默认执行模式在正常 EOF 或 `:quit` 关闭时退出 0。

模块加载示例见 [module-session.txt](module-session.txt) 和 [modules/README.md](modules/README.md)。`--module-root DIR` 指定源码根目录，默认是当前目录；`:load app.math` 按 `DIR/app/math.cer` 读取源码及其依赖。载入的库可以包含同步或异步函数，不需要 `main`，加载本身不会执行业务代码。加载和重载均先检查整个候选上下文，包括已有 Shell 定义和保存绑定的类型；失败时保留原模块、定义和绑定。源码 `import` 不直接写入 Shell 片段，使用 `:load MODULE` 增加直接导入。

```powershell
Get-Content -Raw examples/shell/module-session.txt | cargo run -p ucellc -- shell --module-root examples/shell/modules --check --json
```

新增异步静态会话：[async-session.txt](async-session.txt) 覆盖普通异步调用、定时器、模块返回值及重载；[async-large-bindings.txt](async-large-bindings.txt) 保留 64 个绑定再 await 并返回额外结果；[async-large-values.txt](async-large-values.txt) 将完整数组、Slice、String、Map、Vec 保留到 await 之后。只检查命令为：

```powershell
Get-Content -Raw examples/shell/async-session.txt | cargo run -p ucellc -- shell --module-root examples/shell/modules --check --json
Get-Content -Raw examples/shell/async-large-bindings.txt | cargo run -p ucellc -- shell --check --json
Get-Content -Raw examples/shell/async-large-values.txt | cargo run -p ucellc -- shell --check --json
```

三份异步示例分别通过 21、70、19 个请求的静态检查，基础会话在 ucell 和 ucellc 两端均通过；尚未执行 CER 或完成实际定时器、取消、值保留的运行验收。静态嵌入驱动 [shell_async_check.rs](../../crates/ucell-eval/examples/shell_async_check.rs)还检查异步定义和模块替换：`cargo run -p ucell-eval --example shell_async_check --locked` 全程使用 check_only，不启动 CER VM 或等待定时器。

每轮可配置 `--fuel`、`--timeout-ms`、`--memory-bytes`、`--output-bytes` 和 `--max-depth`，默认执行期限为 30 秒，从本轮执行开始计算，等待用户输入不占用下一轮的期限。保存值也计入逻辑内存预算；这不是进程 RSS 或 OS 沙箱。

当前限制：

- 至多 64 个绑定、128 个定义。本轮结果独立于绑定列表，不占绑定名额；绑定总量已解除 256 字节聚合布局限制。用户类型自身的规则、Owned 堆内存与执行预算仍生效。
- await 边界使用独立的类型化值列表传递参数与绑定，不把它们装入一个用户结构体，因此没有合计 256 字节/64 字段的聚合限制。内部传递值最多 256 个，用户绑定上限仍为 64；类型自身的数组容量和布局规则保持不变。
- 单次源码最多 64 KiB、4096 token、64 层嵌套和单语句 256 token；保存的活动定义及当前提交也受累计源码额度限制。
- 接入同步/异步普通函数、类型、模块、定时器和既有集合能力。模块图最多 64 个文件，每文件 64 KiB，累计源码最多 1 MiB；各文件也应用 token 和嵌套限制。Shell 不创建跨轮 Actor 或后台任务，业务文件和网络 I/O 尚未开放；这些能力继续使用已有 `run` / `run-project` / `serve` 入口。
- 会话不保存到磁盘，退出即释放值。终端行编辑、自动补全和历史持久化未接入。

Rust 嵌入示例位于 [shell_session.rs](../../crates/ucell-eval/examples/shell_session.rs)，只编译命令为 `cargo check -p ucell-eval --example shell_session --locked`。

[shell_module_check.rs](../../crates/ucell-eval/examples/shell_module_check.rs)展示 `module_root`、加载与重载 API，并用符号绑定检查源码替换。`cargo run -p ucell-eval --example shell_module_check --locked` 只运行静态编译驱动：全部会话使用 `check_only:true`，不启动 CER VM；会创建并保留一个独有临时源码目录，路径在首行输出。该静态检查已通过，不代表运行值回滚已经验收。

扩展静态会话：[large-bindings.txt](large-bindings.txt) 保存 64 个 i64 后显示结果；[large-values.txt](large-values.txt) 覆盖完整数组/切片、快照、循环、helper 和混合 Owned 值。两份会话分别 68 / 42 个请求通过 `--check`，没有执行 CER。底层采用独立绑定返回表，详情见 [Shell 交互会话](../../docs/Shell交互会话.md)。
