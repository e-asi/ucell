# Shell 交互会话（2026-11-12 源码批次）

> 历史记录。本文保留当时的语法和实现状态；当前用法见[现行参考](../guide/Shell.md)。

`ucell shell` 和 `ucellc shell` 接入 Typed MIR 执行器及异步分段执行。会话保存类型化值、同步/异步函数及 struct/enum 定义，普通 `eval` 仍独立求值。入门、完整命令和示例见 [examples/shell](../../examples/shell/README.md)。本批只有编译与 `--check` 静态检查，未执行 CER 程序或完成运行验收。

## 提交与绑定

完整的一行源码会直接提交。函数体、括号或 `case … of … end` 未闭合时自动续行。单独一行 `begin` 开始多行提交，配对的 `end` 提交缓冲，`abort()` 丢弃缓冲。EOF 遇到未完成的输入时报告错误。

会话操作写成 `bindings()`、`definitions()`、`drop("name")`、`reset()`、`help()` 和 `quit()`。重置同时删除值、定义与模块快照。下文使用的冒号命令是旧脚本兼容入口，模块操作对应 `load("app.math")`、`reload()` 和 `modules()`。

根层 `let` 的类型由现有 HIR 推导；已有值作为入口参数传入，每轮只编译和执行本轮语句。赋值、字段修改和集合修改在成功后保留。每轮完成时通过独立的类型化绑定列表和尾式结果提交，不再把全部绑定装入一个源语言结构体，不重放此前的初始化或 print。内部块、循环和 match 的局部不逃逸。

解析、编译或运行失败不提交本轮候选绑定，已有定义及值保留。失败前的 print 仍留在本轮报告。运行时的业务 `Result::Err` 是正常返回；`Fault`/预算耗尽才拒绝提交。Shell 异步执行支持普通函数与定时器，外部 I/O 和 Actor 仍使用 run/run-project/serve。

已有绑定不能用重复 `let` 遮蔽；使用赋值更新，或先 `:drop` 再声明。持久 Owned 绑定在提交末尾必须仍存活，传给消费参数的 helper、移动到新变量时需要显式 `clone`。直接显示变量会克隆用于报告的值，不消费其会话绑定。片段禁止显式 return，包括嵌套 return；函数定义中的 return 保留普通语言语义。

## 定义与类型替换

函数、struct、enum 须与语句分开提交。候选定义覆盖同名定义后，先检查整个闭世界、类型、所有权、效果与 MIR，再发布；失败不改变原定义。同步及普通 async 函数显式传参，不捕获会话变量。泛型沿用现有具体调用单态化规则。

替换类型前重新解析每个已有绑定的完整 ValueShape；布局、成员、变体或名义类型发生变化则拒绝。先删除受影响绑定或 reset 后才能改变类型。已保存值不会因函数重新定义而重新求值。

## 模块加载与检查后替换

`shell --module-root DIR` 指定本地源码根目录，默认为当前目录。`:load app.math` 从 `DIR/app/math.cer` 加载对应模块及其依赖；文件须声明 `module app.math;`，库模块不要求 main。`:modules` 分别列出显式导入和全部依赖。Shell 可使用直接导入模块的公开短名或 `app::math::name` 限定名；传递依赖不会自动成为直接导入，本地定义优先于导入短名。模块 struct/enum 的展示名保留源码模块路径。

`:load` 新模块、再次 load 已有模块，以及 `:reload` 都重新读取全部显式导入根的依赖图。候选源码先完成路径、循环依赖和名称解析检查，再与现有 Shell 定义一起完成类型、所有权、效果和 MIR 校验；所有保存绑定的完整类型也必须兼容。全部成功才一次替换模块快照。任一步失败保留原导入、函数、类型和绑定；后续提交继续使用旧快照，不读取失败的新文件。没有已加载模块时 `:reload` 报错。

函数同签名的实现可以替换。新签名若破坏现有 Shell helper，或 struct/enum 变更影响保存绑定（包括容器里的嵌套类型），则拒绝替换。先修改依赖它的 helper，或删除受影响绑定后再重载。加载仅编译，不调用模块 main、其他函数或初始化代码；已保存值不会重算。

泛型遵循现有编译器的按实例检查规则：模板的名称引用会重新解析，具体调用实例经过完整检查；尚未实例化的模板体不会提前完成类型、效果和所有权检查，因此相关错误可能到首次具体调用才报告。

首次成功加载后固定规范化源码根目录；reset 后重新采用配置目录。仅显式加载/重载读文件，普通提交使用内存快照。候选发布是原子的，但多文件读取不是文件系统事务，修改多个文件时应先完成所有写入再 reload。模块支持同步/普通 async 函数与 struct/enum；Actor、包下载、自动文件监听和独立二进制模块替换不在本批范围。示例见 [模块会话](../../examples/shell/module-session.txt)与[模块说明](../../examples/shell/modules/README.md)。

## 异步调用与等待

顶层 `await` 自动识别，无需 `--async`。可以提交 `async fn`，随后用 `let answer=await helper(1);` 保存结果，或者直接输入 `await helper(1)` 显示结果。`await std::time::sleep_ms(1);` 等待指定毫秒数；`--check` 仅编译这些调用，不实际等待。已有绑定作为输入快照进入本轮，最终成功后才发布全部新绑定；挂起期间不提前修改已保存值。

每轮串行完成后才接收下一份提交或模块命令，重载不会改变正在执行的函数。异步函数调用使用显式调用栈，fuel、输出、深度与逻辑内存额度在所有分段和同步 helper 之间累计，不在 await 后重置。总截止时间包含定时等待；嵌入 API 的 `Config.options.cancel` 可取消当前请求，定时器按至多 10 毫秒一段检查取消/截止。取消、超时及运行错误丢弃本轮候选值，保留已有绑定和本轮已捕获输出。该串行驱动不留下后台任务；CLI 尚无独立的交互取消命令。

await 支持 let、独立表达式和函数 return，也可出现在 if/else、while、集合 for 与嵌套块内；Shell 片段仍禁止显式 return，helper 可提前返回。循环支持 break/continue，集合按一次求值的快照迭代。算式/参数中的嵌套 await、await 条件和 match 内跨段控制暂不支持。Shell、helper 及模块的内层 let 均按词法作用域推导，显式注解继续校验；缺少上下文的构造仍须注解。异步泛型函数、异步体直接调用泛型模板暂未接入；同步泛型调用保持现有规则。外部文件/TCP、Actor 和后台并发任务不在此驱动范围。新语义、额度和检查见[异步控制流](../language/异步控制流.md)。

编译器将每个 await 边界的参数和后续仍需使用的局部值放入独立类型列表，最终返回的业务结果与保存绑定继续分开。内部列表最多 256 个值，用户保存绑定仍最多 64 个；64 个绑定加定时器参数不会触发 256 字节结构体限制。每个值仍受自身类型和运行预算约束。未使用的具体同步/异步函数也参与模块和定义检查，防止重载漏过其错误。

示例：[异步会话](../../examples/shell/async-session.txt)、[64 个绑定跨 await](../../examples/shell/async-large-bindings.txt)、[大数组/切片与 Owned 值](../../examples/shell/async-large-values.txt)。[静态嵌入示例](../../src/ucell-eval/examples/shell_async_check.rs)检查异步定义和磁盘模块替换，仅保存符号绑定，不执行 CER 或定时器。

## 协议与只检查模式

普通终端用 `1>`、`2>` 显示提交序号，命名节点用 `(name@host)1>`。多行输入用 `...`，整段提交时递增。提示写入 stderr。管道输入直接处理提交。`--json` 使用 `cer-shell-v1` NDJSON，输出 ready、请求报告、上下文控制结果和 closed。请求 ID 独立于终端提示符递增。源码、加载、重载和节点查询占用 ID，空行与查看绑定等事件型操作不占 ID。模块加载报告标记 `checkedOnly:true`。`modules()` 事件的 `imports` 为显式根，`allmodules` 为包含依赖的排序列表。业务输出进入报告 stdout。

```json
{"requestId":"1","ok":true,"exitCode":0,"result":null,"stdout":"","diagnostics":[],"checkedOnly":true,"resultType":"unit","stats":null}
```

上例是静态检查报告格式。结果整数、二进制和诊断沿用 run/eval 的编码，单个 JSON 对象最多 8 MiB。绑定元数据只显示名字和类型，不展开值。报告写入或序列化失败不撤销已提交的计算；客户端不能因此假设重放安全。

`shell --check` 仍读取多轮输入，完成 HIR、所有权、效果、MIR 校验后，仅保存后续编译所需的类型绑定和定义，不创建 VM、不执行业务表达式，也不检查实际运行结果。某次静态提交失败后继续检查后续行，但最终进程退出 1。正常执行模式的单次业务错误由请求报告表示，会话正常 EOF/quit 退出 0；致命输入/输出、未结束的块退出 1。

## 预算与当前边界

- 每次执行重新获得 fuel、输出和深度预算；`--timeout-ms` 默认 30,000，从本轮执行开始计时，等待 stdin 不占下一轮预算。编译时间不在 VM deadline 内。
- 已保存值与执行中的寄存器/值快照共同计入逻辑内存预算。VM 直接借用保存值作为输入，在内部按预算复制，不在预算外先深复制参数。Vec 逻辑容量也计量；定义 AST、编译临时数据、分配器及 RSS 不是这个额度的硬限制。
- 至多 64 个绑定、128 个定义；本轮结果与绑定列表独立，不占绑定名额。绑定总量不再受 256 字节聚合布局限制，64 个 i64 绑定后仍能显示结果，完整 256 字节数组和切片也可保存并显示。第 65 个绑定返回 `E_SHELL_LIMIT`；删除绑定后可继续声明。每个用户类型仍遵循语言本身的布局/深度/容量规则，逻辑内存及执行预算也继续生效。
- 单次和活动定义加本轮输入最多 64 KiB、4096 token，嵌套最多 64 层、单语句最多 256 token。当前每个定义保留其提交源码，批量声明的源码会按每个活动定义保守重复计量。多行缓冲和每行都有限，超限终止输入，不无限排空。
- 模块图最多 64 个文件、源文件总计 1 MiB；每个文件独立遵循 64 KiB、4096 token、嵌套/语句限制，读取在解析前有界。模块名为至多 160 字节、16 段的 ASCII 点分标识符，拒绝路径、循环依赖、文件符号链接与越出源码根的规范路径。源码中的 `__ucell_` 标识符保留给编译器。
- 会话仅保存在进程内，退出释放；不新增崩溃恢复、OS 沙箱、后台执行或行编辑/补全。

嵌入 API 为 `ucell_eval::shell::Session::new(Config)`、`submit(&mut self, source)`、`bindings`、`definitions`、`drop_binding` 和 `reset`，模块接口为 `load_module`、`reload_modules`、`module_imports`、`modules`。Config 的 `module_root` 选择源码目录；拒绝绝对 deadline，使用 request_timeout；check_only 会话保留符号类型而非运行值。`bindings` 返回规范类型身份，面向用户展示时用 `display_shape` 投影模块名。见 [Rust 示例](../../src/ucell-eval/examples/shell_session.rs)和[模块静态检查示例](../../src/ucell-eval/examples/shell_module_check.rs)。

## 独立绑定提交实现

`ucellc_mir::nested::session::Plan` 为普通 MIR 增加单独的返回点表，记录入口每个成功返回时的绑定寄存器和类型。普通 Function/Exit、用户函数返回类型及 Actor/native ABI 保持原样。编译器先完成类型、效果和所有权检查；提交前对每个保存绑定生成受检读取，因此消费 Owned 绑定仍需要显式 clone。

计划验证器检查入口隔离、闭世界函数、每个成功返回与表的精确对应、绑定数量/类型及 SSA 支配关系。helper 和入口自身都不能调用保留入口，缺少、重复、越界或错误返回点被拒绝。寄存器别名允许，但各个提交值必须拥有独立快照。

`ucell_nested_vm::eval::SessionProgram` 在构造时再次验证计划，返回 `SessionOutcome { outcome, bindings }`。根返回先把绑定和业务结果全部纳入 fuel/内存预留，再复制、检查类型和取消；任何步骤失败都丢弃全部候选绑定，保留输出及统计。普通 Program 不读取这个表。前端在发布前再次检查取消、截止和保存值额度，整个候选集合一次提交。

新增静态示例：[64 个绑定](../../examples/shell/large-bindings.txt)的 68 个请求、[大数组/切片与 Owned 值](../../examples/shell/large-values.txt)的 42 个请求全部通过 `--check`，日志为 `target/repl-large-bindings-source-check.log` 与 `target/repl-large-values-source-check.log`。第 65 个绑定、重复绑定和 Owned move 的拒绝路径也完成静态检查。MIR 验证器和执行器回归用例只编译，未执行；实际预算、取消、别名快照及失败回滚仍待集中运行验收。

静态检查日志：`target/repl-source-check.log`（变量/集合/函数/结构体及重置）、`target/repl-guards-check.log`（替换失败、重复绑定、类型变更、return、Owned move 和多行取消）。拒绝路径日志包含预期失败；通过它们不证明实际运行、内存边界或失败回滚已经验收。

模块静态检查：两端 CLI 的 [module-session.txt](../../examples/shell/module-session.txt) 共 14 个请求均通过，日志为 `target/shell-module-source-check.log` 和 `target/shell-module-ucell-source-check.log`。静态嵌入示例还实际改写临时源码，验证函数签名、struct/enum 和嵌套 Vec 类型变更、导入歧义的拒绝，以及拒绝后旧快照仍能编译；日志为 `target/shell-module-replacement-source-check.log`。全程 `check_only:true`，没有执行 CER 或验证运行值回滚。

异步会话两端各 21 个请求、64 绑定跨 await 会话 70 个请求、大值会话 19 个请求静态通过。`shell_async_check` 还检查异步签名/sync 属性和存量类型的替换拒绝，以及失败后旧快照继续编译；日志为 `target/shell-async-*-source-check.log`。上述检查没有执行 CER、睡眠或取消/超时流程，运行行为仍待集中验收。
