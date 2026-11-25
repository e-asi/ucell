# .cer 标准库

这里存放用 `.cer` 实现的 **24 个内置标准库模块**（共 187 个导出函数）。编译器和运行时将下表中的模块随 `ucell` 可执行文件分发：单文件与多文件项目均**免 `import`**，直接通过 `std_queue:new()`、`std_math:clamp(...)`、`std_term:int(42)`、`std_gen_server:reply(...)` 等方式调用（旧写法 `import std.queue;` 保持兼容）；Shell 用 `load("std.queue")` 加载。

标准库全部采用最新 `.cer` 语法（`module std_xxx.`、`export [...].` / `export_all.`、无 `pub` / 无 `fn`），并附带完整的 `//!` / `///` 文档注释。可通过 `ucell doc stdlib/std --out docs/api` 自动重新生成 [标准库 API 文档](../docs/api/README.md)。

标准库用文件、网络、时钟、Actor 消息等[系统原语](../src/README.md)构建可复用组件。运行时负责宿主资源、I/O 和平台差异。

| 模块 | 类型 | 公共操作 |
| --- | --- | --- |
| `std_math` | 数值工具 | `abs`、`abs_f32`、`abs_f64`、`min`、`max`、`clamp`、`sign`、`is_even`、`is_odd`、`pow`、`gcd`、`lcm` |
| `std_string` | `String` 工具 | `length`、`is_empty`、`eq`、`concat`、`contains`、`starts_with`、`ends_with`、`find`、`slice`、`repeat`、`join`、`to_bytes`、`from_bytes` |
| `std_option` | `Option<T>` | `is_some`、`is_none`、`unwrap_or`、`or_else` |
| `std_result` | `Result<T, E>` | `is_ok`、`is_err`、`unwrap_or`、`ok`、`err` |
| `std_io` | 标准输出 | `write`、`println`、`write_i64`、`println_i64`、`write_u64`、`println_u64`、`write_bool`、`println_bool` |
| `std_test` | 测试断言 | `assert_true`、`assert_false`、`assert_eq_i64`、`assert_eq_u64`、`assert_eq_bool`、`assert_eq_str` |
| `std_json` | `Json` | `parse`、`stringify`、`null`/`bool`/`int`/`uint`/`str`/`array`/`object`、`get`/`at`/`as_*`/`is_null`/`size` |
| `std_config` | 配置文本 / `Json` | `parse`、`merge`、`get`、`string`、`integer`、`boolean`、`required`、`keys`、`set` |
| `std_http` | HTTP/1.x 报文 | `parse_head`、`parse_request`、`parse_response_head`、`parse_response`、`build_response`、`header`、`chunk_size`、`decode_chunked` |
| `std_hex` | `Binary` / Hex | `encode`、`decode`、`concat`、`concat_parts` |
| `std_time` | 时钟与定时 | `sleep_ms`、`monotonic_ms`（自动推导异步挂起） |
| `std_fs` | 文件 I/O | `read`、`read_text`、`write`、`write_text`（需 `--allow-io`） |
| `std_term`（`std.term`） | `Term` | 动态通用值（类 `Any` / Erlang Term）：`nil`/`bool`/`int`/`uint`/`float`/`atom`/`str`/`bin`、`empty_list`/`push`、`empty_tuple`/`tuple_push`、`empty_map`/`put`/`get`、`at`/`size`、`tag`/`as_*` |
| `std_bigint`（`std.bigint`） | `BigInt` | `from_u64`、`parse`、`format`、`compare`、`add`、`subtract`、`multiply`、`divmod`、`shift_decimal` |
| `std_decimal`（`std.decimal`） | `Decimal` | `parse`、`format`、`compare`、`add`、`subtract`、`multiply`、`divide`、`round` |
| `std_list`（`std.list`） | `List<T>` | `new`、`cons`、`uncons` |
| `std_queue`（`std.queue`） | `Queue<T>` | `new`、`size`、`push`、`pop`，先进先出 |
| `std_stack`（`std.stack`） | `Stack<T>` | `new`、`size`、`push`、`pop`，后进先出 |
| `std_set`（`std.set`） | `Set<T>` | `new`、`size`、`contains`、`insert`、`remove` |
| `std_tree`（`std.tree`） | `Tree<T>` | `new`、`node`、`split`、`size` |
| `std_gen_server`（`std.gen_server`） | `CallReply` / `CastReply` / `CallError` | `call/2`、`call/3`、`finish_call`、`default_timeout_ms`、`options`、`reply`、`noreply_call`、`stop_call`、`noreply`、`stop_cast`、`unwrap_call_result` |
| `std_supervisor`（`std.supervisor`） | `Strategy` / `Restart` / `SupFlags` / `ChildSpec` | OTP 监督树策略与子规格：`strategy_name`、`restart_name`、`flags`、`default_flags`、`window_ms`、`child_spec`、`permanent_child`、`transient_child`、`temporary_child` |
| `std_application`（`std.application`） | `StartType` / `AppStatus` / `AppSpec` | OTP 应用生命周期与环境变量：`spec`、`with_env`、`get_env`、`is_shutdown_requested`、`request_shutdown`、`wait_shutdown`、`args` |
| `std_distributed`（`std.distributed`） | `ClusterSnapshot` | 分布式节点集群观测：`self_node`、`peers`、`peer_count`、`is_connected`、`snapshot` |

## 数值

`abs`、`sign`、`is_even`、`is_odd`、`pow`、`gcd` 和 `lcm` 支持 8 至 128 位的有符号和无符号整数。`min`、`max` 和 `clamp` 也支持浮点数。浮点绝对值使用 `abs_f32` 或 `abs_f64`，两者都将负零转换为正零。

`BigInt` 文本可带 `+` 或 `-`，位数受 VM 资源限额约束。`divmod(a, b)` 返回 `Ok({quotient, remainder})`，商朝零截断，非零余数与被除数同号。`shift_decimal(value, n)` 乘以 10 的 n 次方。两种数值的 `compare` 都返回 `-1`、`0` 或 `1`。

`Decimal` 使用整数系数和 0 至 4096 位小数刻度。加减使用两个输入中较大的刻度，乘法将两者刻度相加。加、减和刻度有效的乘法都精确计算，格式化保留末尾零。`divide(a, b, scale)` 和 `round(value, scale)` 使用调用者指定的结果刻度，遇到正中间的值时舍入到末位为偶数的一侧。`2.345` 保留两位得到 `2.34`，`-2.355` 得到 `-2.36`。刻度越界和除零返回 `Err`。

## 集合

构造空集合时用注解给出元素类型，例如 `queue: std_queue::Queue<u64> = std_queue:new();`。队列与栈的 `push` 返回新状态，`pop` 返回 `{新状态, Option<T>}`。队列用两个向量，出队向量为空时批量转移并反转入队向量。Set 的键支持 `i64`、`u64`、`bool`、`String` 和 `atom`。

`List<T>` 支持 `[]`、`[1, 2, 3]` 和 `[head | tail]` 字面量。它和数组、Vec、Slice 共用 `case` 与 `=` 中的方括号模式。`[a, b | tail]` 匹配链表时，`tail` 的类型为 `List<T>`。同名绑定要求值相等，例如 `[a, a]`。`cons(head, tail)` 与 `uncons(list)` 提供返回 `Result` 的构造和读取接口。[方括号序列模式](../docs/language/语言参考.md#方括号序列模式) · [链表字面量](../docs/language/语言参考.md#链表字面量与模式)

`node(value, left, right)` 按给出的顺序保存两棵子树。`split` 读取根和两棵子树，空树返回 `Ok(None)`。

链表尾部和二叉树子树通过 `Heap<T>` 存储。构造与读取会编码或解码子值，并受执行预算和堆值大小限制。传递拥有型实参时，可以用 `clone(value)` 保留原值。

```powershell
ucell run examples/data-structures/queue_demo.cer
ucell run-project examples/data-structures main --json
ucell run-project examples/otp-demo main --json
ucell doc stdlib/std --out docs/api --json
```

队列示例按先进先出的顺序出队并输出 `42`。多模块示例返回 `Ok("-0.1500")`，OTP 示例返回 `Ok("otp_ok:mode=prod,strategy=one_for_one")`。[队列示例](../examples/data-structures/queue_demo.cer) · [数据结构示例](../examples/data-structures/main.cer) · [OTP 示例](../examples/otp-demo/src/main.cer) · [API 参考文档](../docs/api/README.md)
