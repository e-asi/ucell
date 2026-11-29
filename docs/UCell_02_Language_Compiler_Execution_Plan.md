# UCell .cer 语言扩展、表达能力与编译器性能优化专项执行计划

> 文档版本：v1.0（2026-11-29 讨论汇总）  
> 用途：供语言设计、编译器开发、标准库开发、编程智能体和验收人员直接执行。  
> 审查基准：`e-asi/ucell`，`opt/actor-runtime-performance-20261129`，前次实际读取的 HEAD 为 `f2908bb8479b8610dd7dc70724324d2b767bc140`；实际执行前重新核对 HEAD。  
> 配套文档：《UCell VM / Actor 运行时性能优化专项执行计划》。

---

## 0. 目标与设计原则

UCell 的目标是：**Erlang 的表达能力、Actor 与热更新 + 静态类型与所有权安全 + 现代语言的简洁表达 + JIT/AOT 原生效率**。

设计重点不只是增加关键字，而是让高级表达式自动生成高效的执行路径。典型目标包括：不需要的集合不构造、不必要的中间容器不分配、能移动的数据不复制、能静态确定的调用不做动态查找、能够证明安全的检查不重复执行。

### 0.1 不可破坏的语义

- 保持以 Erlang 风格为主的模块、函数、模式匹配与推导式；不要再随意引入多套等价主语法。既有兼容写法在明确迁移前仍应可用。
- 维持静态类型、所有权、Actor 实例串行性、Ref 顺序、背压、取消、超时、资源限制、代码版本和状态迁移安全。
- 对副作用、短路、异常、算术错误、求值顺序、挂起恢复、可观察状态及资源边界进行明确建模，不能以删除必要检查或副作用来提速。
- 语法糖优先降级到现有类型化 IR；只有需要新的语义才新增核心 IR 或运行时机制。禁止为每种语法复制完整执行路径。
- 跨后端使用同一语言规范。VM、Shell、MIR、Cranelift JIT、可恢复 JIT、LLVM AOT 的实际支持范围应可查询；不能仅 parser 接受便宣称功能完成。
- 泛型、效果、借用、Actor 协议和 FFI 保持可验证的边界。不能通过隐式深拷贝、随意装箱或全局 GC 来实现表面上的便利性。
- 保持单文件编译/打包、稳定导出与热更新；新增语法不能破坏已有包和旧 CodeImage 的身份规则。
- 不重新启用已禁用的通用可变 `Shared<T>`。不可变共享、类型化资源和明确所有权是本计划建议的发展方向。

### 0.2 文档性质与兼容性说明

本计划汇总前面讨论中的现有实现、源码风险、未实现功能与设计提案。所有标记为“目标语法”的代码均未宣称可用当前编译器编译。示例优先使用现有推荐的 `name(args): T -> ... .` 风格；省略模块、类型、标准库依赖的片段是设计示例。

已有 1.0 范围冻结；建议将本计划中的重大新语法安排在明确的语言版本/edition 或实验 feature 内。没有用户批准前不改变 1.0 的兼容契约，不因计划存在便自行修改仓库。下文对前面讨论中互相冲突的语法提出了推荐取舍，仍须在实施前形成正式语法决议。优先级表示开发价值和依赖，不代表所有 P0 都要塞进同一发布版本。

## 1. 当前语言基础（不要重复开发）

依据前次读取的 [语言参考](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/language/语言参考.md)、[语法审计](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/language/语法审计.md)、[近期语法变更](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/language/语法待办.md) 及对应 parser/MIR 源码：

| 领域 | 当前已有能力或实现入口 |
|---|---|
| 基本类型 | 有符号/无符号 8~128 位整数、f32/f64、bool、atom、char、String |
| 集合 | Array、Slice、Vec、List、Map、Binary、Tuple，以及标准库 Set/Queue 等 |
| 自定义类型 | struct、enum、普通/泛型 type alias、Heap/Owned 相关能力 |
| 类型系统 | 泛型、多约束、where、trait、关联类型、supertrait、默认方法、静态派发 |
| 函数 | 尾递归及互相尾调用、有限多子句函数、Fn、fn_ref、匿名函数、显式捕获、部分应用、固有方法 impl |
| 控制流 | if、case、when、for/while、区间循环、break/continue、表达式块、提前返回 |
| 模式 | 变体、元组、结构体、Map、序列、Binary、重复绑定、解构、或模式、整值绑定 |
| 运算 | `\|>` 首参管道、`?` 错误传播、`??` 空值合并、复合赋值、位运算、严格相等 |
| 推导式 | Vec/Map/Binary 三种输出、三类生成器、多重生成器、过滤、部分异步挂起和传播支持 |
| 字符串 | 普通/原始/多行、转义、插值（仍需完善） |
| 二进制 | 字节对齐段语法、大小端、动态长度、浮点、UTF-8、部分 JIT COW 与切片 |
| 模块与宏 | export/export_all、模块调用、Erlang 风格宏、跨模块宏、条件编译 |
| Actor | 类型化 ActorRef、spawn/send/call/request/receive/select、Ref、监督、version、code_change |
| 动态值 | Term、JSON、Option、Result |
| 性能基础 | MIR/SSA、最后使用分析、部分缓冲复用与边界检查证明、常量分派、Cranelift/LLVM 原生生成 |

重要限制：以上是文档与源码支持线索，不代表所有特性在所有后端都通过验收。2026-11-21 的 111 个语法探针包含预期拒绝用例，不能把历史通过数理解为当前语言支持百分比；之后已有新增 or-pattern、范围循环等实现。`Shared<T>` 旧文档与现行禁用测试冲突，需以实际实现和最新规范为准。

## 2. 任务总表及依赖关系

| ID | 优先级 | 任务 | 主要产出 / 前置 |
|---|---|---|---|
| LC-00 | P0 | 语言规范、语法版本、统一验收 | 支持矩阵、AST/诊断基线 |
| LC-01 | P0 | 修复现有求值顺序、插值、子句和可见性问题 | 定向回归；LC-00 |
| LC-02 | P0 | 统一 typed HIR 效果分析与结果用途 | 高层优化基础；LC-00 |
| LC-03 | P0 | 推导式未使用结果消除 | 无多余 Vec/Map/Binary；LC-02 |
| LC-04 | P0 | 推导式融合、reduce、容量分析 | 消除中间容器；LC-02/03 |
| LC-05 | P0 | 完整模式匹配、多子句、按 arity 重载 | 统一模式 IR、稳定身份；LC-00/01 |
| LC-06 | P0 | maybe、is、in、条件绑定 | 更强控制流；LC-05 |
| LC-07 | P0 | 类型推导、Option 可选链、数值转换 | 稳定类型与诊断；LC-00/02 |
| LC-08 | P0 | 命名/默认参数、结构体默认/更新 | 接口兼容；LC-05/07 |
| LC-09 | P0 | 字符串格式化与 Display/Debug | 统一格式化、单缓冲；LC-01/02 |
| LC-10 | P0 | 推导式绑定/模式/Range/Zip | typed generator；LC-03/05 |
| LC-11 | P0 | 借用、Move 遍历与原地集合更新 | 所有权/最后使用；LC-02/10 |
| LC-12 | P0 | IoData、类型化资源、时间/大小单位 | 低拷贝 I/O 与安全 API；配套 RV-13 |
| LC-13 | P0 | Actor 调用简化、类型化 Ref、结构化错误 | 稳定协议/资源额度；LC-05/07，配套 RV-03 |
| LC-14 | P0 | defer/using 与资源清理 | 所有退出路径、异步清理；LC-02/12 |
| LC-15 | P0 | Actor 状态机、Protocol、显式回滚 | 状态/消息/版本语义；LC-05/13，配套 RV-01/09 |
| LC-16 | P1 | enum 具名变体、newtype、opaque、联合类型 | 丰富名义类型/布局；LC-05/07 |
| LC-17 | P1 | Builder、Iterator、Stream、yield | 惰性、低分配、背压；LC-04/10/11 |
| LC-18 | P1 | 分组与聚合、集合操作 | 单遍聚合；LC-04/17 |
| LC-19 | P1 | 闭包捕获、管道占位、partial、局部函数 | 低成本函数组合；LC-02/05/07 |
| LC-20 | P1 | 函数效果约束和高阶函数效果 | pure/nosuspend/const；LC-02/19 |
| LC-21 | P1 | select 表达式、结构化并发 | 安全并发/取消；LC-13/14/15 |
| LC-22 | P1 | Frozen 不可变共享与只读切片 | 低成本共享；LC-11，配套 RV-09/12 |
| LC-23 | P1 | Const 泛型、const fn、if const、值域类型 | 编译期特化；LC-07/20 |
| LC-24 | P1 | BitString、声明式 packet 协议 | 低拷贝编解码；LC-12/16 |
| LC-25 | P1 | derive、静态反射、卫生宏、扩展方法 | 编译期生成；LC-16/20/23 |
| LC-26 | P1 | 多维连续数组、SoaVec、SIMD | 数据布局及向量化；LC-11/23 |
| LC-27 | P1 | MIR/SSA 通用优化、逃逸与标量替换 | 多后端共用；LC-02/03/04 |
| LC-28 | P1 | 模块/包、格式化、LSP、优化诊断 | 工程工具与兼容性；LC-00/02 |
| LC-29 | P2 | 高级泛型、dyn Trait、受限运算符、PGO | 明确收益才扩展；主要前置完成 |
| LC-30 | P0 | 最终语言一致性与性能验收 | 全部已选择任务通过验证 |

按任务逐项交付。P0 先修复、建基础、消除推导式结果，再推进表达式及 Actor；重大运行时依赖未完成时，先完成规范/静态检查和测试，不能把未实现能力标记为可用。

---

# 第一阶段：现有语法收口与编译器基础优化

## 3. LC-00：规范、兼容性和执行入口统一（P0）

正式规定语法优先级、结合性、上下文关键字、模式绑定、块/函数的返回值、错误传播、借用、生命周期、效果、资源限制、稳定符号身份。将推荐语法与兼容语法分别标注。

建议以 `.cer` 文件的 Erlang 风格 `module ... .`、`export [...] .`、`f(x: T): R -> ... .` 为规范输出；`begin/end` 和现有花括号兼容语法按规则保留，不新增任意混搭。顶层 `fn` 是否保留为兼容形式在格式化器规范明确。未写返回类型目前为 void，不能直接改成推导；未指定 export 的旧默认公开行为保留兼容，新的版本可以选择默认私有。

建立 feature × backend 矩阵：parser、typecheck、MIR、普通/可恢复 JIT、VM、Shell、AOT/native-segments、Linux/Windows、热更新/远程适用性。通过实际命令更新 `docs/language/语法审计.md` 和 `docs/language/语言参考.md`，区分支持、明确拒绝、已知失败与尚未测试。

验收：每项新语法有正例、负例、边界、归一化 AST/IR、后端一致性、旧语法回归。静态检查通过不等于运行通过。新语法与 1.0 范围冲突时使用明确 feature/edition，不静默改变现行语义。

## 4. LC-01：已发现的语法实现问题（P0）

| 优先级 | 源码发现或待确认问题 | 建议修复及验证 |
|---|---|---|
| P1 | 区间 for 降级先初始化 end，再初始化 start | 统一左到右、只求值一次；带副作用端点、空区间和最大整数边界测试 |
| P1 | 字符串插值直接降级为 str_concat，HIR 要求 String 参数 | 引入类型化格式化；验证数字、bool、自定义类型；不能靠隐式危险转换 |
| P1 | 插值字符串重新解析未完整复用 lexer 的 x/u 转义 | 复用统一解码和源码 span；带插值的转义、原始/多行、嵌套表达式回归 |
| P1 | 多子句函数参数类型可被后续注解覆盖，输出只取已有/首个类型 | 强制各子句 arity、参数、返回类型一致，诊断定位具体冲突 |
| P1 | 多子句主要支持单参数简单模式，某些泛型/Actor/方法未覆盖 | 统一模式决策树，见 LC-05 |
| P1 | 文档中的默认私有与未写 export 的兼容公开行为不一致 | 明确现行规则、测试导出身份；不静默变更 ABI |
| P1 | 旧 Shared 文档与实际拒绝测试冲突 | 更新文档并迁移旧测试，保留所有权和业务断言 |
| P1 | VM/Shell/原生入口支持范围存在差异 | 对当前 SHA 复验，真实实现或明确不支持，禁止假阳性 |
| P2 | 多种声明和分隔风格 | 统一格式化器推荐输出并提供迁移诊断 |

定位：

- [parser/syntax_sugar.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-parser/src/syntax_sugar.rs)
- [parser/lib.rs:541-694](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-parser/src/lib.rs#L541-L694)
- [HIR str_concat 类型检查](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-hir/src/lib.rs#L1034-L1065)
- [parser/exports.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-parser/src/exports.rs)
- [Shared 禁用回归](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/shared_disabled_tests.rs)

上述来自静态源码，不声明已实际运行复现。补测试后逐项修复，避免顺便引入重大新功能掩盖原因。

## 5. LC-02：统一高层语义与效果分析（P0）

### 5.1 优化架构

```text
.cer source / Shell source
    -> Lexer / Parser / AST (span, syntax edition)
    -> Typed HIR (类型、作用域、模式、所有权、效果、结果用途)
    -> 高层语义优化 (推导式、融合、集合/模式、常量特化)
    -> 异步/Actor lowering + Typed MIR / SSA (保留安全点、计量、CodeImage)
    -> MIR 优化 / verifier (liveness、escape、scalar replacement、bounds)
    -> 普通执行 / Cranelift JIT / 可恢复 JIT / LLVM AOT
    -> 机器码及统一 runtime ABI
```

实际现有编译流水线不必推翻；将可复用的效果、用途和优化 pass 放在两条后端共同可见的位置。若 async lowering 已提前展开推导式，必须在展开前传递结果用途，或让展开阶段使用同一策略，不能只修同步 nested MIR。

### 5.2 结果用途（ResultDemand）

建议显式区分 `Value`（必须产生完整值）、`Discard`（不使用值）、`Condition`、`Count`、`Reduce`、`Builder`、`FirstMatch` 等高层用途。初期只实现 Value/Discard，其他用途按安全证明逐步引入。

不能简单以有无赋值作为判断：返回值、tail expression、Shell 显示及跨提交保留、Actor state、闭包捕获、FFI 等都可能观察结果。死赋值通过 CFG/SSA 数据流分析证明，包括所有分支、异常边、挂起 continuation 和 phi 节点。

### 5.3 效果摘要

建议按函数/表达式推导：读写局部、读写 Actor state、读写外部资源、I/O/消息、可能失败/Trap、可能发散、分配/资源计量、挂起、取消安全点、析构等。未知动态函数/NIF 默认保守。递归和泛型实例化采用有限不动点分析。`pure` 不自动意味着不会失败/发散；`nosuspend` 不等于可以阻塞 scheduler；效果必须单独判断。

语义优化保持求值顺序、异常优先级、返回/错误传播、短路和资源限制。明确优化后消除的实际分配是否应减少内存收费、如何保持逻辑上限与 fuel 语义；未达成规范前，不可随意删除计量。同步及异步路径共用效果摘要；跨模块公开调用和热更新边界不能假定永远是当前实现。

## 6. LC-03：推导式未使用结果消除（P0，最高优先性能项）

### 6.1 当前问题

借鉴前面讨论中的 Erlang 列表推导式优化：结果无人使用时，仅执行迭代及其副作用，不构造结果列表。

当前 [nested.rs:764-812](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/nested.rs#L764-L812) 的 comprehension 降级总是创建隐藏 accumulator：VecNew/VecPush、MapNew/MapPut 或 BinaryNew/BinaryPush。[nested.rs:2307-2310](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/nested.rs#L2307-L2310) 普通表达式语句仍按完整值编译。在该入口未见专门的 Discard 优化；需同时检查其他 pass 是否已消除部分分配，不能断言所有执行路径均无优化。

目标：

```cer
// 结果被使用，必须构造
result = [calculate(x) || x <- items],
consume(result)

// 不使用结果，不应构造输出集合
[process(x) || x <- items],
42

// 显式丢弃
_ = [process(x) || x <- items],
42

// 死赋值：仅当全 CFG 证明没有后续使用时优化
unused = [process(x) || x <- items],
42
```

这些代码保留生成器、筛选、每个 head 表达式、副作用与异常顺序。若函数尾表达式、Shell 输出或后续绑定使用集合，则不得消除。

### 6.2 实现步骤

1. 对 typed comprehension 标记 ResultDemand；引入单一生成器/筛选 CFG 构建器，按需求选择收集或丢弃 sink。同步 MIR 与 async/Actor 展开都调用同一语义策略。
2. 初期只处理明确 Discard 的 Vec 推导式；不发出结果 VecNew/VecPush，但仍对 head 类型、所有权、错误传播和效果进行检查/执行。
3. 扩展至死赋值（SSA use-def/phi/捕获检查）；保持 Shell binding、actor state、return、异常可见局部不被误删。对纯、必定终止、不会失败的表达式，后续才考虑额外 DCE。
4. Map：保持 key→value 求值、合法 key、重复 key 及值析构语义；如果为了保留可观察行为仍需记录键，不承诺完全无附加存储。
5. Binary：保持逐段求值、字节范围/段长度/编码检查；若原语义要求输出容量错误，使用必要的逻辑计数或检查。不能将 `binary_push` 的检查连同分配一起删掉。
6. Async/Actor：挂起恢复保留当前迭代位置，只执行一次已完成 head/filter；取消和 `?` 后不执行后续项；保留调度让出、fuel、deadline、内存/输出限制。
7. 输出 `--explain-opt` 诊断：源码位置、被消除操作、保留的检查、未优化原因。

### 6.3 验收

| 用例 | 断言 |
|---|---|
| 需要结果的推导式 | 类型、长度、内容、顺序完全一致 |
| 直接丢弃 / `_ =` / 死赋值 | MIR 中无相应结果容器构造；统计实际 alloc count/bytes |
| 多生成器、过滤、嵌套块 | 每个组合执行次数和顺序一致 |
| Map 重复键、非法类型、Binary 越界 | 保留原合法性与错误契约 |
| head 中有函数调用/I/O/send | 副作用完整，次数顺序相同 |
| head/filter 中 `?`、Trap、取消 | 提前结束，后续不执行 |
| 挂起/恢复 | 无重放、无丢失，正确保持输入快照或所有权 |
| Shell 和函数尾值 | 需要显示或返回时完整收集 |
| 10K/100K/1M 输入 | 同机 A/B 至少 5 次，正确性、时间、RSS、分配与 CPU |

对 Vec Discard，结果容器自身的附加空间目标为 O(1)（不包括输入、head 自身分配、异步帧、必要逻辑检查）。不承诺所有 Map/Binary 或全部表达式都达到这一空间复杂度。

## 7. LC-04：推导式融合、容量推导和累加（P0）

### 7.1 优化对象

| 目标代码 | 优化方案 | 主要限制 |
|---|---|---|
| `len([x \|\| x <- xs, cond(x)])` | 循环计数 | 仍需执行可观察 head/filter；不能忽略错误 |
| `sum([f(x) \|\| x <- xs])` | 直接 fold | 必须保留求值与溢出顺序；不随意重排浮点 |
| `max/min([f(x) \|\| x <- xs])` | 直接聚合 | 空集、NaN、比较规则一致 |
| `any/all([cond(x) \|\| x <- xs])` | 在允许时短路 | eager 推导式原本全部求值；有副作用/可能错误时不能提前停止 |
| `[f(x) \|\| x <- [g(y) \|\| y <- ys]]` | 融合为一次遍历 | 只有证明 g/f 交错不改变可观察行为 |
| `map(filter(xs, f), g)` | 融合迭代 | 只有内建/已解析且符合效果规则的目标可融合 |
| Vec 构造自固定 Range | 预计算容量 | 必须检查长度、溢出及分配限制；禁止无限预分配 |
| `len(Map comprehension)` | 统计唯一键 | 重复键不能按迭代数直接计算 |

高层 pass 应先匹配可信标准库符号/内建身份，再检查效果、所有权与短路；不能仅凭函数名称猜测功能。对于可证明安全的容量估计，按输入长度/过滤条件/生成器组合求上界并 cap；有过滤时可使用保守容量或增长策略，不能为了节省扩容重复执行有副作用的 filter。

### 7.2 累加推导式（目标语法）

```cer
total = reduce 0 as acc
    || player <- players, player.online
    -> acc + player.gold
end

{count, total} = reduce {0, 0} as {n, sum}
    || player <- players, player.online
    -> {n + 1, sum + player.gold}
end
```

定义初始值只求值一次、迭代顺序、累加器局部作用域、空集返回初始值、`?` 及挂起语义。通过 phi 和标量替换将小型 tuple accumulator 放到寄存器；不必逐轮真正创建元组。若同一个 reduce 引入多个 accumulator，可直接降级为多个 SSA 标量。

验收：与显式 `for` 循环结果相同；错误位置及效果顺序相同；无结果集合/逐轮临时元组（可标量化类型）。与 LC-17 的 Iterator/Builder 共用 sink 设计，不要制造三个不同循环框架。

---

# 第二阶段：表达式、类型推导及便捷语法

## 8. LC-05：完整模式匹配、多子句函数与 arity 重载（P0）

### 8.1 目标语法

```cer
factorial(0: u64): u64 -> 1;
factorial(n: u64): u64 when n > 0 -> n * factorial(n - 1).

damage('physical', atk: i64, def: i64): i64 -> max(1, atk - def);
damage('magic', atk: i64, def: i64): i64 -> max(1, atk - def / 2);
damage('real', atk: i64, _: i64): i64 -> atk;
damage(_, _, _): i64 -> 0.

sum([]: List<i64>): i64 -> 0;
sum([head | tail]: List<i64>): i64 -> head + sum(tail).

rank(score: u32): atom ->
    case score of
        0..=59 -> 'bronze';
        60..=79 -> 'silver';
        80..=99 -> 'gold';
        100 -> 'diamond';
        _ -> 'unknown'
    end.
```

统一函数头、case、receive、解构、生成器和 Actor Handler 的模式 AST（支持情况按 feature 逐步开放）。支持多参数、struct/tuple/enum/Map/List/Binary/范围模式、guard、or-pattern、at-pattern；明确重复绑定、已有局部与新绑定的关系。固定匹配已有值可引入 `^name`，不能偷偷改写现行 `=` 规则。函数守卫是否允许效果/挂起应明确；初期建议保守限制新增函数头守卫，保留已支持 case 的现行行为。

### 8.2 编译与性能

建立共享 Pattern Decision IR：按类型、Tag、长度、常量、字段、范围选择决策树。连续整数可用 jump table，稀疏整数使用二分/静态哈希表，枚举用 tag dispatch，Binary 共享长度检查和安全偏移。保留 first-match 优先和 guard 顺序；不可重新排列具有可观察效果的守卫。实现穷尽性检查、不可达/重叠分支警告和有意义的错误位置。复杂 Owned 模式匹配不能在失败分支提前消费原值。

### 8.3 `name/arity` 重载

```cer
export [connect/1, connect/2, connect/3].
connect(host: String): Result<Socket, NetError> -> connect(host, 8080, 5s).
connect(host: String, port: u16): Result<Socket, NetError> -> connect(host, port, 5s).
connect(host: String, port: u16, timeout: Duration): Result<Socket, NetError> -> ... .
```

现行顶层名称不允许重复。新增重载应以模块+name+arity 为逻辑身份，统一 parser、符号表、import/export、泛型单态化、符号 mangling、调试、Fn 引用与热更新。`fn_ref(connect/2)` 明确 arity；只按参数数量重载，暂不引入任意参数类型重载。已有导出身份必须迁移兼容。Actor 同名不同 arity 是否允许需另订协议规则，不能直接造成 Handler ID 重分配；多子句应共享同一 Handler 协议身份。

验收：多参数/泛型/递归/Actor、所有后端、跨模块、函数值、歧义/类型冲突、非法 guard、所有权与性能分派；旧包调用同一导出签名仍正确。

## 9. LC-06：maybe、is、in 与条件控制流（P0）

### 9.1 maybe 与条件模式赋值

```cer
result = maybe
    Some(player) ?= find_player(id),
    Ok(bag) ?= load_bag(player.id),
    Ok(item) ?= find_item(bag, item_id),
    Ok(item)
else
    None -> Err('player_not_found');
    Err(reason) -> Err(reason)
end
```

`=` 匹配失败触发原有错误；`?` 向当前函数传播；`?=` 只跳到当前 maybe 的失败分支；`??` 是默认值。对不同失败类型进行静态统一（可显式构造 failure enum），禁止隐式动态 Any 装箱。右侧仅求值一次，失败后不执行后续语句，else 不可访问未成功绑定的变量。`?` 是否跳出 maybe 仍遵守当前函数传播契约。直接降级为 CFG，不使用异常对象。

### 9.2 is 与条件绑定

```cer
if result is Ok(value) andalso value > 100 -> process(value) end
if packet is <<0xCAFE:16, _/binary>> -> handle(packet) end
```

建议采用统一 `expr is Pattern`，而不是再发明一套把赋值 `=` 当布尔判断的主语法。成功绑定只在可证明为真路径有效；`orelse`、否定、嵌套条件不得泄漏不确定绑定。保留前面提案中的失败提前退出意图，可用 maybe、专用 `guard Pattern = expr else ... end` 或明确新语法实现，不让旧 `=` 静默改变。

### 9.3 in 成员判断

```cer
if status in ['online', 'ready', 'playing'] -> process() end
if level in 10..=20 -> unlock_skill() end
```

Range 直接边界比较；小型常量集合静态比较，大型静态集合可采用位图/查找表；Map 规定为 key membership；Set 查找；Vec/List 顺序匹配。右侧若含有副作用的普通集合表达式，需维持完整求值；只有常量和符合效果规则的表达式可省略集合构造。不要与 `for ... in ...` 冲突。

补充：支持链式关系 `0 <= x < 100`（中项一次求值、短路）、`??=`、模式断言、`Never`、带结果的 `break value` 和带标签的 `break outer/continue outer`。后三类需要明确循环结果类型/控制流和现有保留字，作为后续小批实现，不必阻塞主功能。

## 10. LC-07：类型推导、可选链和安全转换（P0）

### 10.1 类型推导

保留省略返回类型表示 void 的现行契约。推荐显式推导标记：

```cer
double(n: i64): _ -> n * 2.
users: Vec<User> = []
scores: Map<u64, _> = #{}
items: Vec<_> = []
```

扩展上下文及约束求解：空集合、整数和浮点宽度、泛型返回、闭包参数、嵌套构造、enum/Option/Result、部分类型占位及局部/私有函数返回值。需要全 CFG/递归 SCC 的推导时采用有界约束求解，出现歧义或递归无类型约束时提示补注解。公开函数、Actor/协议、FFI 和热更新边界仍要求明确稳定签名。禁止默认引入任意隐式数值转换。

### 10.2 可选链

```cer
city = user?.address?.city ?? "unknown"
```

- `value?`：向当前函数传播 Err/None。
- 真正 optional chain：None 不提前返回，只产生 None；后续字段/方法及实参仅在 Some 分支求值。
- `??`：短路默认值。

旧审计显示 `?.` 曾按 `?` 传播再读字段解释。直接复用字符会产生兼容性变化，建议先明确 `value?.field` 新版语义、旧版诊断/迁移（旧意图可明确写 `(value?).field`），或先用 `option:map` 表达，不能让现有代码静默变义。

### 10.3 安全数值转换

目标：`value as? u32` 返回 Option 或明确 Result，规范选择一种；另提供 checked_cast、saturating、wrapping 的显式接口。普通 `as` 的已有规则先审查，不允许静默截断、溢出或把负数隐式转无符号。增加整数宽度、NaN/Inf、浮点到整数、编译期常量、单位转换测试。已证明值域安全时允许消除运行时转换检查。

## 11. LC-08：命名/默认参数、结构体默认值与更新（P0）

```cer
start_server(host: String = "0.0.0.0", port: u16 = 8080,
             backlog: u32 = 1024, timeout: Duration = 5s)
    : Result<Server, Error> -> ... .

server = start_server(port: 9000)?

struct User {
    id: u64,
    name: String,
    level: u32 = 1,
    gold: i64 = 0,
    online: bool = false
}
user = User { id: 1001, name: "Player" }
new_user = User { level: user.level + 1, ..user }
```

命名参数、默认参数、arity 重载要一起规范：先确定显式实参按书写顺序只求值一次，再按声明位置传参；缺省值的求值位置与依赖顺序必须明确。初期建议默认值限编译期常量，减少跨版本行为变化；之后才考虑依赖先前参数的运行时默认值。重复/未知参数、命名与位置混用规则、重载选择与歧义应有诊断。

结构体默认字段编译期验证；更新语法的 base 只求值一次，明确显式字段和 base 的顺序；按 Move/Clone/借用决定复用。旧字段、版本迁移及 wire schema 不应因默认值自动重编号。`..base` 不等于隐式深拷贝；已消费对象不可继续使用。默认参数不生成多个不稳定 Handler ID；调用端嵌入的默认值在热更新后是否变更要有 ABI 规范。

## 12. LC-09：字符串格式化与低分配 Builder（P0）

```cer
message = "玩家 ${name} 当前等级 ${level}"
price = "价格：${amount:.2f}"
address = "${host}:${port}"
hex = "0x${number:08X}"
```

引入 `Display`、`Debug`、`Format` trait（或者等价统一格式化协议），支持基础类型、自定义类型、宽度、对齐、精度、进制、转义。格式说明由专门子语法解析；普通插值使用 Display，不做隐式动态字符串转换。保证每个插值只求值一次、按顺序执行；纯格式常量可预编译。输出预算、UTF-8 和内存上限要保留。

编译器先估计或按已知长度 reserve，使用一个 `StringBuilder`/字节缓冲区逐段写入，避免 str_concat 链导致 O(N²) 拷贝。未知格式长度允许受限增长，不为了算长度重复执行 Display 副作用。连续字符串/Binary/集合 `++`（若新增）同样适用 Builder 优化，明确优先级、消费规则与输出类型；不鼓励头部反复拼接。

验收：数字、bool、字符串、多字节 UTF-8、转义、嵌套插值、格式错误、极限长度、挂起与副作用、后端一致性、分配/拷贝次数。

## 13. LC-10：增强推导式生成器（P0）

### 13.1 局部绑定与模式生成器

```cer
result = [ {player.id, power}
           || player <- players,
              power = calculate_power(player), power > 1000 ]
values = [value || Some(value) <- options]
values_strict = [value || Some(value) <:- options]
names = [name || Player {name, online: true, ..} <- players]
```

推荐 `<-` 匹配失败跳过，`<:-` 严格失败触发错误；将生成器绑定、布尔过滤和局部绑定区别为 typed qualifier。局部绑定不允许意外改写外层变量，生成器 RHS 每次进入时只求值一次。使用模式决策 IR，成功后才消费 Owned 值；失败不破坏其余迭代。扩展至 Map/Binary 生成器时保留现有分隔符与类型规则。

### 13.2 Range、Zip、展开与遍历

```cer
range = 1..=1000000
squares = [x * x || x <- range]
odd = [x || x <- 1..100 by 2]
reverse = [x || x <- 100..=1 by -1]
pairs = [a + b || a <- list1 && b <- list2]
```

Range 是小型惰性值：start/end/step/是否闭区间，无需生成实际数组；明确零步长拒绝、方向、空区间、最大值溢出和长度计算。`&&` 在现有 UCell 不是布尔运算（布尔用 andalso/orelse），可作为推导式内的 Zip 候选；若 lexer/语法冲突，优先提供 `zip(...)`/`zip_exact(...)` 显式函数。截断最短或严格等长应明确区分，不把 Zip 称为线程并行。普通逗号生成器保留笛卡尔积语义。

追加 `[head, ...items]`、`#{...defaults, "port" => 8080}`、解构 for、带步长切片、Vec::repeat、反向索引等候选；必须定义展开时所有权/覆盖顺序、负索引边界与溢出、集合容量。`[1..=1000]` 是否表示收集 Range 易产生单元素/展开歧义，建议使用 `[x || x <- 1..=1000]` 或显式 `collect(range)`，不要静默将 Range 放入列表的语义改成展开。

## 14. LC-11：借用遍历、Move 遍历与原地更新（P0）

当前 [nested.rs:2038-2090](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/nested.rs#L2038-L2090) 在特定条件下借用 Copy 元素 Vec，否则 clone 快照；[async-mir/control.rs:408-439](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-async-mir/src/control.rs#L408-L439) 有显式快照 clone。已有 [vector_liveness.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/vector_liveness.rs) 的最后使用分析/缓冲复用，不应重复实现。

目标语法：

```cer
for p in &players { read(p) }
for p in &mut players { p.gold += 100 }
for p in move players { consume(p) }

names = [clone(p.name) || p <- &players]
names = [p.name || p <- move players]
```

保留普通 `for x in items` 的快照/值语义兼容；`&` 为共享只读，`&mut` 独占可变，`move` 消费集合并转移元素。新增借用检查应覆盖别名、逃逸、部分移动、嵌套字段、循环 break、返回、析构与挂起。不可将局部借用跨 Actor/不安全 await/热更新边界持有；可证明安全的异步借用必须单独设计，不作为初期默认。

集合提供 `map_inplace`、`retain`、`sort_by`、`extend`、可变迭代器，所有权独占且语义允许时原地更新或复用旧缓冲。失败时明确是否部分修改（Actor 私有状态的候选提交不改变），禁止把多 Actor/外部资源操作假装原子。通用最后使用分析应在 Vec/String/Map/Binary/Owned 值上逐步验证，不引入无条件 COW/clone。

验收：大集合只读/消费/原地更新、异常中止、部分移动、借用逃逸负例、挂起边界、双别名、COW 共享与独占、alloc bytes/op、RSS。测试不仅检查结果，还检查优化 IR 与移动/复制次数。

## 15. LC-12：IoData、类型化资源和单位（P0）

### 15.1 IoData 分段数据

```cer
response: IoData = [header, "\r\n", body, "\r\n"]
tcp:send(socket, response)
```

引入受限分段类型（Binary/只读 slice/UTF-8 文本/单字节/嵌套 IoData 的合法组合），不能把任意异构集合当作 IoData。设定总长度、段数、深度与资源额度；扁平化为 iovec 描述符，不默认拼接整个数据。Linux writev/sendmsg、Windows WSASend、多次部分写游标、TLS 按需有界合并，由运行时专项 RV-13 实现。异步期间持有底层缓冲区/CodeImage pin，关闭或取消只释放一次。提供 `to_binary` 显式合并、`byte_size` 等函数；UTF-8 String 转字节规则明确。

### 15.2 类型化资源与错误

将原始数字句柄包装为静态名义能力：`Socket`、`TcpListener`、`File`、`TimerRef`、`Mutex`、`Atomic<T>`、`Table<K,V>`。底层仍可使用稳定整数身份/代次，不必给每次调用新增对象；但运行时继续检查 owner/domain、关闭状态、类型和认证。对 `Table<K,V>` 生成编解码，不让用户手动 Binary 转换。不可跨域发送本地能力；生命周期仍受 owner 与运行时控制。

```cer
table: Table<u64, Player> = table:new()?
table.put(1001, player)?
player = table.get(1001)?
```

### 15.3 单位字面量

```cer
timeout: Duration = 5s
interval = 100ms
expire = 24h
max_packet: DataSize = 64KiB
max_memory = 512MiB
```

编译期检查单位、整数范围、乘法溢出；区分 Duration、Timestamp、单调/墙上时间，以及十进制 KB 与二进制 KiB。现有毫秒整数 API 保持兼容，逐步提供强类型入口或编译期明确转换，避免秒/毫秒误用。单位后缀与当前 lexer 数字后缀规则需正式定义。

---

# 第三阶段：Actor 与复杂业务表达能力

## 16. LC-13：Actor 调用语法、类型化 Ref 与结构化错误（P0）

### 16.1 Actor 调用简化

现有 `send(player, Player::AddGold(100))`、`call(player, Player::GetGold())`、`request(...)` 保留。目标：

```cer
player = spawn(Player)
send player.AddGold(100)
gold = call player.GetGold()
ref = request player.GetGold()
```

编译器由 `ActorRef<Player>` 推导目标类型、Handler 签名、参数及稳定消息 ID；语法糖直接降级到既有 send/call/request IR 或 JIT 专用入口，不能默认使用动态字符串查找。保持 `send` 单向、`call` 等待、`request` 返回 Ref，禁止把普通 `player.GetGold()` 默认为隐式远程 RPC。确保接收者、参数只求值一次，错误和背压契约不变。

### 16.2 类型化 Ref

现有通用 Ref 具有不透明身份；局部直接来源可以推导回复选择器，但跨函数/聚合后可能需显式指定。建议 `Ref<T>` 与协议身份结合：

```cer
ref: Ref<User> = request player.GetInfo()
get_user(ref: Ref<User>): Result<User, RpcError> ->
    receive ref of
        user -> Ok(user)
    after 3s -> Err(RpcError::Timeout)
    end.
```

内部可以是 `Ref<ReplyType, ProtocolId>` 或等价类型系统记录。仅相同返回类型不足以证明两个 Handler 的回复可互换，远程/热更新需稳定 protocol identity 与 schema/version 校验。不能仅为了简化语法删除现有 receive selector、Ref ID、quota 和认证。保留通用 `make_ref/post` 用法与显式选择器；分阶段实现 typed Ref 与原 API 互操作。

超时只是等待结束，现行语义可能保留迟到回复；取消请求、删除回复和退出清理分别定义。与 RV-03 统一 reply slot/字节配额，不让简洁语法造成未收回复泄漏。

### 16.3 结构化错误与转换

已有 `std_gen_server` 的 `CallError`（见 [API](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/api/std_gen_server.md)），应扩展并复用，不重复开发一套冲突错误类型。

```cer
enum GameError { PlayerNotFound(u64), InsufficientGold, Timeout, SystemError(String) }
```

逐步提供 IoError、NetError、RpcError、DecodeError 等类型；区分业务 Err、运行时 Fault、Actor 退出、网络中断、超时、取消与 quota。`?` 允许经明确 `From<OtherError>` 或 `map_err` 转换，默认不做不安全跨族隐式转换。错误可保留稳定 code 与受限上下文，字符串渲染延迟到显示/日志，避免成功热路径分配。旧 `Result<T,String>` API 保持兼容层。

## 17. LC-14：defer / using 与作用域资源管理（P0）

```cer
read_config(path: String): Result<Config, IoError> ->
    file = fs:open(path)?,
    defer fs:close(file),
    data = fs:read_all(file)?,
    decode_config(data).

using socket = tcp:connect(host, port)? begin
    tcp:send(socket, data)?,
    tcp:recv(socket)?
end
```

规定 defer 注册时间、捕获/借用/移动、LIFO、正常/提前返回/`?`/break/continue/Trap/取消/超时的清理语义；资源所有权转移后不能重复 close。作用域退出时只执行一次。若清理本身失败，明确原错误优先和附加错误策略。

可证明同步无挂起的资源释放直接降级为 cleanup block，避免为每个 defer 分配闭包；未知/挂起清理使用有界清理状态机与专门预算，不能指望 fuel 已耗尽的业务函数继续运行。VM 关闭、线程/系统故障仍按 runtime RAII 能保证的边界说明，不承诺任意崩溃后执行用户代码。FFI、socket、mutex、Ref 等清理与 CodeImage pin 配对。与结构化并发统一退出清理。

验收：嵌套 defer 顺序、取消/异常/`?`、资源转移、清理失败、挂起完成、版本切换、资源计数回到初始值；不改变现有业务 Err 状态提交规则。

## 18. LC-15：Actor 状态机、协议接口、显式回滚（P0）

### 18.1 原生状态机

```cer
actor Connection {
    mode { Connecting, Authenticating, Online, Closed }
    initial Connecting.
    state { socket: Socket, player_id: u64 = 0 }

    on Connected() in Connecting -> transition Authenticating.
    on Login(id: u64) in Authenticating ->
        state.player_id = id,
        transition Online.
    on Packet(data: Binary) in Online -> process_packet(data).
    on Disconnect() in _ -> transition Closed.
}
```

用静态 mode enum + 分派表/模式匹配实现，不新增完整框架对象。规范 mode identity、入口/退出回调、允许的转换、非法状态消息是 reject/ignore/defer（不能默默丢消息）、排队顺序、超时事件、状态变更提交点。现有普通 Actor 不受影响。热更新时 mode 也属于状态 schema，必须能迁移或拒绝；避免状态序号因声明顺序改变而错用。静态穷尽/不可达检查结合 LC-05。对简单静态状态分派可用跳转表，但保留必要检查。

### 18.2 Actor Protocol

```cer
protocol Storage<K, V> {
    Get(key: K): Option<V>.
    Put(key: K, value: V): Result<bool, Error>.
    Remove(key: K): bool.
}
actor MemoryStorage implements Storage<u64, Player> { ... }
actor RemoteStorage implements Storage<u64, Player> { ... }

load_player(storage: ActorRef<Storage<u64, Player>>, id: u64): Option<Player> ->
    call storage.Get(id).
```

允许同一协议有多实现，调用方依赖消息契约而非具体类型。定义 protocol→handler 映射和稳定 identity，静态校验完整实现、参数/回复、泛型、effect、版本兼容；不能靠方法名匹配。按协议收窄 ActorRef 能力（如 PlayerReader 不暴露写操作）。静态收窄只限制类型层调用，运行时跨节点仍需认证、授权、域与 schema 检查。尽可能将已知具体目标静态分派；真正运行时多态才使用有界路由表。

### 18.3 显式回滚与局部事务

现有 `Err/None` 按正常业务返回提交候选状态（[错误传播规范](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/language/错误传播与复杂挂起表达式.md)）。不能静默改变。

```cer
Buy(item: Item): Result<bool, GameError> ->
    if state.gold < item.price -> rollback Err(GameError::InsufficientGold) end,
    state.gold -= item.price,
    if bag_full() -> rollback Err(GameError::BagFull) end,
    state.items.put(item.id, item),
    Ok(true).
```

建议首先提供明确 `rollback result` 终止当前 Handler、丢弃候选状态、返回业务值。进一步的 `transaction state begin ... end` 应定义 savepoint、嵌套、返回类型、Err/`?`/cancel 和 commit 边界，作为第二步。只能回滚本 Actor 私有候选状态，不可声称数据库、网络、日志、已发送消息及其他 Actor 的状态一起回滚。允许外部副作用时必须明确不可回滚边界；初期可静态限制事务内某些 effect。原生状态布局配合 RV-09 保持 dirty log/候选缓冲的回滚能力。

验收：正常 Err 与显式 rollback 对照、成功提交、嵌套事务（若支持）、异常/取消、外部效果边界、消息队列顺序、模式状态迁移及热更新。测试应避免仅从返回值判断状态是否回滚。

---

# 第四阶段：高级数据、抽象和低成本执行

## 19. LC-16：具名枚举、newtype、opaque、封闭联合类型（P1）

```cer
enum Message {
    Login { account: String, token: Binary },
    Move { player_id: u64, x: i32, y: i32 },
    Attack { source: u64, target: u64, damage: i64 },
    Disconnect
}

newtype PlayerId = u64.
newtype CityId = u64.
opaque Player = PlayerData.
type Identifier = u64 | String.
```

具名枚举变体：复用 struct/variant 模式，支持字段简写和 `..`，编译为稳定 tag+payload（尽量内联可布局的小载荷），保持现有单载荷枚举兼容；若需要 tuple 多载荷也用相同规则。序列化 tag/字段 ID 与内存布局分离。

newtype 为不同名义类型，即使底层都是 u64 也不可混用；可无运行时包装，构造/解包显式。opaque 为模块抽象边界，外部只见公开接口；隐藏字段、构造、编码能力分别定义，不能将静态不透明性宣传为安全沙箱。已有 type alias 仍是普通类型等价关系。

联合类型初期限定封闭、静态可判定、无歧义的类型集合，降级为 tag union；定义别名展开、重复分支、匹配和子类型规则，不引入隐式任意 Any/多重分派。避免将所有普通值装箱。

轻量具名 tuple `{x: 10, y: 20}` 可评估是否与 struct 重叠；初期优先完善具名枚举与 newtype，避免多套记录表示。`Never` 在类型合并、尾返回、穷尽性及优化中应有明确语义。

## 20. LC-17：Builder、Iterator、Stream/yield（P1）

### 20.1 Builder 语法（复杂构造）

```cer
items = collect Vec<Item> begin
    for player in players {
        if player.online -> emit create_item(player) end
        if player.vip -> emit create_bonus(player) end
    }
end

packet = collect Binary begin
    emit <<opcode:16/big>>
    for item in items { emit encode_item(item) }
end

index = collect Map<u64, Player> begin
    for player in players { emit player.id => player }
end
```

Builder 支持复杂控制流、每次迭代 0~N 输出。`emit` 局限于最近 Builder，规定嵌套、异常、`?`、挂起及 partial result 是否可见（默认失败不返回未完成容器）。按所有权独占、容量预测、最后使用及 sink 融合复用同一缓冲。Map 重复键与 Binary 检查规则和普通推导式一致。Discard 场景复用 LC-03，不产生额外输出对象。

### 20.2 Iterator 与惰性处理

```cer
total = users |> iter()
              |> filter(fn (u) -> u.online end)
              |> map(fn (u) -> u.gold end)
              |> sum()
```

定义 Iterator<T>/next、借用与 Move 迭代、collect/fold/take/zip/enumerate。同步泛型迭代器优先静态单态化与内联，尽量将 `map/filter/take/reduce` 降级为一次遍历。惰性链和当前 eager Vec 的执行顺序/副作用不同，必须显式使用 iterator 或证明等价，不能静默将所有 eager API 变成 lazy。

### 20.3 Stream / 生成器

```cer
stream numbers(start: u64, finish: u64): Stream<u64> ->
    for i in start..=finish { yield i }
end.

numbers(1, 1000000000) |> filter(fn (x) -> x % 2 == 0 end)
                       |> take(100) |> collect()
```

Stream 的 yield 是可恢复状态，不重复执行已完成逻辑；同步生成器先实现，异步 Stream 后扩展 TCP/文件/事件/数据库游标等（数据库驱动属于生态后续，不引入 SQL 到核心运行时）。明确 producer 生命周期、一次性/可重用、背压、取消、异常、资源释放与版本 pin。消费者停止后上游必须停止或明确 detach；禁止无限预取。

验收：惰性只消费所需条数、无限流 take 有界、错误/取消关闭、借用与异步安全、无中间 Vec、静态分派和性能对照。`yield`/`emit` 语义区分：yield 暂停并向消费者交付，emit 立即写 Builder。

## 21. LC-18：分组与聚合表达式（P1）

```cer
result = aggregate
    || troop <- troops
    group by troop.alliance_id
    select { count(), sum(troop.power), max(troop.level) }
end
```

另一候选 `group value by key as name` 输出分组集合。两种用途要区分：需要原始组时构造分组；只需统计时直接每 key 更新累加器，避免先 Vec 分组再多次遍历。初期优先通过 `group_by`/`aggregate_by` 库函数或 Builder+reduce 实现，再决定是否增加完整查询 DSL，降低语言语法负担。

定义分组键求值一次、相同 key、插入顺序/结果顺序、空集、累加类型/溢出、NaN、错误及资源额度。受控哈希表聚合，与现有 Map 顺序一致。禁止在有副作用或非结合操作时随意并行/重排。

适合 SLG 联盟兵力、排名、游戏属性、在线人数、日志统计。验收：重复键、空集、分组顺序、聚合正确性、多 accumulator 标量化、RSS/CPU/分配 A/B。

## 22. LC-19：函数组合、捕获及局部辅助函数（P1）

```cer
rate = 2
items |> map(fn [rate](x) -> x * rate end)

data |> decode() |> validate(schema, _) |> save(database, _)

double = partial multiply(_, 2)
```

捕获列表可省类型，Copy 值可考虑自动按值捕获；拥有型值必须明确 Move/Borrow/Clone，禁止隐式深拷贝或跨 Actor 捕获本地资源。明确捕获顺序及 `Fn` 生命周期。已有 `fn_ref` 和前导参数绑定应扩展，不重复实现闭包体系。

管道占位 `_` 指明前一步结果放置位置，整段只求值一次；无占位保持当前首参规则。初期只允许一个占位，多个位置涉及 Copy/Clone 的规则后续设计，避免重复移动 Owned 值。`partial` 表示构造函数值而不是立即调用；直接已知目标且闭包不逃逸时，进行 lambda lifting、devirtualization 与内联。

局部命名函数/where 辅助定义（目标）：

```cer
calculate_power(player: Player): i64 ->
    attack_power(player) + defense_power(player)
where
    attack_power(p: Player): i64 -> p.attack * 2.
    defense_power(p: Player): i64 -> p.defense * 3.
end.
```

`where` 已用于泛型约束；局部 where 必须在语法位置明确无歧义，或改用 `local ... end` 块。局部函数不独立导出，不暴露新热更新入口；局部递归和捕获通过静态 lifting，只有真正逃逸时分配闭包。单表达式匿名函数是否允许省略 `end`，建议先保留，只有分隔符明确且不产生歧义时再引入兼容语法。

## 23. LC-20：函数效果系统（P1）

UCell 已推导挂起属性；扩展为声明约束与可推导效果：

```cer
pure calculate_damage(a: i64, b: i64): i64 -> max(1, a - b).
nosuspend normalize(data: Binary): Binary -> ... .
```

`pure` 无外部副作用，不代表不会错误或分配；`nosuspend` 不允许语言级挂起，不代表任意阻塞操作安全；`const` 可在受控编译期执行；`async`（已有兼容概念）按当前推导规则处理。高阶函数的 `Fn<...>` 携带效果可通过 trait/约束表达（如 `Fn<T,R,Pure>` 候选，但应与当前 Fn 最后一项为返回类型的契约兼容，优先独立 effects 参数/约束），防止不安全的函数值进入纯/不挂起上下文。

效果摘要用于推导式融合、DCE、JIT eager RPC、内联、常量计算、状态迁移纯度、async continuation 及版本兼容。跨热更新函数的效果不应被新版偷偷扩大；运行时 FFI 默认保守，不能靠注解逃过验证。

验收：纯函数调用有副作用函数的负例、泛型和递归效果传播、动态未知 Fn、NIF、`?`、分配/Trap、挂起和调度点。证明不足时保留保守执行。

## 24. LC-21：多路等待与结构化并发（P1）

```cer
user_ref = request user.GetInfo()
bag_ref = request bag.GetItems()
select
    receive user_ref as info -> process_user(info);
    receive bag_ref as items -> process_items(items);
    after 3s -> handle_timeout()
end

{user, bag, mail} = parallel {
    call user_actor.GetInfo(),
    call bag_actor.GetItems(),
    call mail_actor.GetUnread()
}
```

现有 select(left(),right())、select(refs,timeout) 和 receive 保留。新增 select 分支统一 Ref、Timer、I/O、monitor 等等待源的选择、类型、超时和公平性。按源类型明确到达先后、同时就绪、选择之后未选分支的行为；默认不偷偷取消已有独立 Ref。由 select 自己创建的任务可按作用域规则取消。必须处理取消和完成同时发生、无重复执行、未消费结果和 quota 归还。

`parallel` 第一阶段只支持可安全拆分的独立 Actor/RPC 请求，在请求准入后统一等待；不要将任意本地表达式或同一 Actor state 并行执行。多个子任务可能已执行外部效果，失败取消不是事务回滚。定义 all-success/fail-fast/collect-errors、超时、最大并发、结果顺序、异常优先级、父取消传播、子任务清理与等待。后续一般 task group 需配合效果与所有权系统。

验收：多个不同 Actor 并发、同一 Actor 仍串行、部分请求失败、父/子取消、timeout、late reply、顺序及配额，热更新与等待 pin 安全。优化前后行为一致、真实提高 I/O 并发而非重复调用。

## 25. LC-22：Frozen 不可变共享与零拷贝数据（P1）

```cer
config: Frozen<GameConfig> = freeze(load_config())
// 玩家 Actor 持有同一份不可变地图/配置版本
payload = packet[16..]
```

`Frozen<T>` 允许跨同域 Actor 安全共享不可变值，禁止内部持有可变本地能力、借用或可绕过不可变性的 FFI；通过递归类型/trait 验证。采用引用计数/不可变 arena/COW 等有界方案，不能重启通用可变 Shared GC。跨节点需序列化逻辑值或经过明确缓存协议，不能传递进程内指针。版本发布原子切换引用，仍运行的旧任务继续持旧配置，引用消失后回收。针对过多旧版本/小切片保留超大 backing buffer 提供配额或压缩策略。

推广已有 Binary COW/切片思路到适合的 String、Vec、只读 `Slice<T>`；明确 `Slice` 是借用还是拥有 backing 引用，不让不同语义混淆。只读视图的 UTF-8、边界、所有权及生命周期继续检查；异步 I/O 需独立稳定 pin。性能不以任意 Arc 克隆宣称完全零拷贝，实测大 payload 复制和引用成本。

## 26. LC-23：编译期计算、Const 泛型、值域类型（P1）

```cer
struct Matrix<T, const ROW: u32, const COL: u32> {
    values: [T; ROW * COL]
}
const factorial(n: u64): u64 -> ... .
const VALUE = factorial(10).

encode<T>(value: T): Binary ->
    if const T is Integer -> encode_integer(value);
             T is String -> encode_string(value);
             _ -> encode_struct(value)
    end.

type Percentage = u8 where value <= 100.
type Level = u32 where value in 1..=100.
```

Const 泛型支持整型常量参数及经过验证的表达式；统一类型/常量参数实例化和稳定 mangling。数组长度使用 checked arithmetic，重新评估历史固定数组 32 项等限制，以编译资源/布局/内存限额替代随意放开。编译期函数仅允许受控效果，限制执行 fuel、内存、递归、实例化、IR/code size，避免编译时拒绝服务。`if const` 只保留选中的实例化分支；非选分支的语法仍合法，类型检查规则要规范。

值域/约束类型初期只支持可判定的范围/等式约束；先提供经过验证的 checked constructor，再逐步使用数据流事实进行范围分析和边界消除。构造、赋值、解码、FFI、热更新迁移必须重新验证不变量；无法证明时插入检查，不能由用户声明代替真实证明。`newtype` 与 refinement 类型的关系明确（推荐名义约束类型，不暗中改变普通 alias）。

补充局部 `const`、`const_assert`、类型/值特化、预计算常量映射表；泛型代码膨胀要设定预算并可回退。编译期常量进入 ABI 或默认参数时记录 schema/构建版本。

## 27. LC-24：BitString 与声明式 packet 编解码（P1）

```cer
<<version:4, flags:4, opcode:12, reserved:4,
  length:16, payload:length/binary>> = packet

packet LoginRequest {
    opcode: u16 = 1001,
    account_length: u16,
    account: Binary[account_length],
    token_length: u16,
    token: Binary[token_length]
}
```

已有字节对齐 Binary 段和部分 COW，优先补全已有能力，再引入真正非字节对齐 `BitString`；明确 Binary 与 BitString 的类型关系、末尾 padding、bit length、大小端、截断与错误、位偏移。编译器对固定布局生成原生移位/掩码/非对齐安全加载；动态段检查长度、算术溢出和协议上限。非法 UTF-8/长度/位数不得越界访问。

`packet` 可由 derive/macro 生成编码器、解码器及 schema 元数据，不一定需要新关键字；先提供声明式 schema 和编译器生成逻辑。示例端序未指定，正式规范需明确默认 big 或要求注解。字段长度来源、常量字段校验、尾部数据、可选/版本字段、递归/最大长度、错误偏移、零拷贝切片与异步 pin 统一规定。编译器根据布局生成快速路径，通用路径保持正确性。

验收：跨平台字节完全一致、非对齐段、极端/恶意长度、半包、可变长度、版本与 roundtrip、fuzz、分配与解码吞吐。

## 28. LC-25：derive、静态反射、卫生宏、扩展方法（P1）

```cer
#[derive(Debug, Eq, Clone, Hash, Encode, Decode)]
struct Player { id: u64, name: String, level: u32, gold: i64 }

extension Vec<i64> {
    positive(self): Vec<i64> -> [x || x <- self, x > 0].
}
```

自动派生常用 trait，生成字段/枚举 metadata、比较/hash、Clone、Binary/Term/JSON 编解码；只对满足字段约束的类型派生。所有权与失败语义显式，序列化字段和变体稳定 ID 不以布局偏移或普通源码顺序永久标识。跨版本兼容、缺失/新增字段、默认值和旧 schema 保持。

静态反射只暴露编译期受限类型信息，支持协议生成、派生、const 函数，避免生产环境默认携带全部反射数据。卫生宏使用词法 identity/作用域，避免展开临时名冲突；保留现有 Erlang 风格宏兼容，限制展开递归和大小，提供源位置诊断。条件编译支持平台、架构、feature，保留可重复构建。

扩展方法按明确 import/模块作用域解析，原有类型固有方法优先，多个同名扩展冲突应诊断或要求限定；不引入运行时猴子补丁。只在有充分用例时支持泛型扩展约束。

属性系统建议 `#[test]`、`#[inline]`、`#[deprecated]` 等；作为编译器/库约定，不允许 inline 绕过热更新和效果安全。属性拼写与 `#{...}` Map、现有 Actor attribute 一并审查，不随意引入冲突。

## 29. LC-26：连续内存、多维数组、SoA、SIMD（P1）

```cer
grid: Array<u8, 1000, 1000>
grid[x, y] = 1

// 推荐首先提供专用容器，而非改变普通 struct ABI
units: SoaVec<Troop>

a: Simd<f32, 8>
b: Simd<f32, 8>
c = a * b + a
```

固定多维数组采用连续布局（行优先/列优先规范明确），维度/stride/索引 checked；切片视图定义连续性和生命周期。`SoaVec<T>` 适用于大量游戏单位按字段批量操作，先实现专用容器，之后再考虑 `#[layout(soa)]`，不能给普通结构体默默换 ABI。兼顾小规模 AoS 更高效的可能性，测 cache miss、带宽与实际负载。

SIMD 提供跨平台显式向量类型与算术/比较/掩码/加载，生成 Cranelift/LLVM 支持的指令，按 CPU feature 选择安全版本、标量回退。自动向量化须证明无依赖、别名、越界、溢出或不允许的浮点重排；fuel/取消安全点按规定保留，不能以 SIMD 为由丢弃计量。热更新/打包记录目标 CPU 和布局契约。

应用：SLG 战场网格、六边形寻路、碰撞检测、属性计算、网络编解码。验收：不同尺寸、非对齐、尾部元素、极值/NaN、标量一致性、平台回退与真实性能。

---

# 第五阶段：通用编译器优化、工具链与最终验收

## 30. LC-27：MIR/SSA 通用优化体系（P1）

与 LC-02 的高层语义优化配合，在 verified Typed MIR 上做可证明等价的 pass。部分能力已有局部实现，应先测现有覆盖率，扩大适用范围而不是重复造优化器。

| 优化 | 优先级（优化器内） | 实施重点 |
|---|---|---|
| Dead Result / Dead Code | P0 | 区分结果无用与计算无效果；保留 Trap、fuel/资源语义和析构 |
| Comprehension / Loop Fusion | P0 | 共享 sink、减少中间容器、保持求值/错误顺序 |
| Last-use / Ownership Transfer | P0 | SSA liveness/phi/跨 await/捕获，最后使用移动而非克隆 |
| Escape Analysis | P0 | 不逃逸临时对象转局部存储；跨异步/FFI/Actor 保守处理 |
| Scalar Replacement (SROA) | P0 | 小 struct/tuple/enum 可布局字段拆成 SSA 标量，必要时重构 |
| Bounds Check Elimination | P0 | 支配关系、相同数组/长度、范围证明；写操作/别名后重证 |
| Capacity Inference | P0 | 推导式、Range、Builder、字符串、IoData 的容量上界 |
| 原地更新 / Buffer Reuse | P0 | 独占或最后使用、正确 drop、保留异常边界 |
| Devirtualization | P1 | 可信 Fn/trait/Actor 目标静态直接调用，保留版本身份 |
| 常量折叠/传播 | P1 | checked arithmetic、短路、常量类型与编译限制 |
| 公共子表达式消除 | P1 | 不跨越效果/失败/读写状态边界 |
| 循环不变量外提 | P1 | 只有可证明不变且不改变异常/求值次数 |
| Function Specialization | P1 | 类型/常量/布局特化，代码大小预算 |
| Auto Vectorization | P1 | 安全的数值/内存语义，平台回退 |
| PGO | P2 | 基于受控真实 profile，不采用特殊基准硬编码 |

### 优化 pass 的验证

1. 每个 pass 独立开关（测试/诊断用途），记录优化前后 IR 及验证结果；生产默认配置基于真实 A/B。
2. 高层优化不能仅依赖 LLVM 偶然消除分配；验证 typed MIR 不包含不必要的 `VecNew` 等操作，同时实测机器码执行分配。
3. 每个 pass 后进行必要 IR verifier 校验，包括 CFG、支配、类型、所有权、fuel/计量、挂起、安全点和 ABI；debug 可做解释器差分执行。
4. 私有 helper 可在兼容条件下内联；已导出热更新函数、跨 CodeImage、NIF、远程/Actor 入口须遵守版本隔离，不把旧目标硬编码后继续长期执行。
5. 不为了减少 fuel/内存测试失败而关闭必要检查。明确计量是逻辑工作量还是实际执行资源，若要改变语言契约，单独版本化审查。

## 31. LC-28：模块、工程工具及优化诊断（P1）

模块：完善 alias/选择性 import/re-export、明确默认私有与显式 export、包内可见性、跨模块宏和协议/类型可见性。保留旧扁平模块名/调用形式兼容，正式决定层次命名空间与文件映射。包管理支持依赖版本、锁文件、可重复构建、离线依赖与单文件 `.ucp`/现有产物集成；热更新需要版本/schema 对照，不引入不受限运行时依赖装载。

开发工具：统一 formatter 的主语法、语义诊断、LSP（跳转、补全、重构、悬停、导入、编译错误、Actor 协议/消息查询）、API docs、测试属性、lint（未使用的返回值、意外拷贝、未消费 Ref、隐式分配、挂起借用）。优先复用编译器的 AST/HIR 与符号身份，不单独写出不一致的解析器。

优化诊断建议先检查现有 CLI 能力，再增加缺失的命令，例如（目标 CLI，不保证当前可运行）：

```powershell
ucellc build game.cer --explain-opt
ucellc build game.cer --emit=mir
ucellc build game.cer --emit=llvm-ir
ucellc build game.cer --emit=asm
```

也可以按项目主 `ucell` CLI 的命令规范提供等价参数。建议输出源码位置、pass、结果用途、成功/拒绝原因、消除的分配/复制/检查；默认不输出业务敏感内容。

```text
[OPT] player.cer:42 unused comprehension output eliminated (VecNew/VecPush)
[OPT] player.cer:56 two pure collection loops fused
[SKIP] player.cer:71 fusion changes observable effect order
[OPT] combat.cer:87 bounds check proven by dominating range guard
[OPT] map.cer:103 uniquely owned vector buffer reused at last use
[OPT] actor.cer:126 small candidate state record scalarized
```

## 32. LC-29：后续候选能力（P2，不阻塞核心交付）

- 受限 `dyn Trait`：只用于确实需要运行时多态的场景，定义对象安全、vtable、所有权、热更新与跨节点限制；默认静态派发。
- GAT、可变参数泛型与更高级的约束：先证明真实标准库/业务需求和编译复杂度可控，不为了追齐 Rust/C++ 引入复杂类型系统。
- 用户定义受限运算符/幂运算 `**`：必须有确定优先级、结合性及类型规则；先用函数/trait 足够时不必扩展语法。
- lazy 表达式：明确只求值一次还是每次重算、失败缓存、所有权和取消；与 Stream/Iterator 的惰性互补，不重复实现。
- 高级跨模块优化、协议编译期生成、PGO：待稳定 ABI、效果、优化器与真实性能体系后推进。

不建议默认引入多重继承、任意动态类型、任意隐式转换、任意运行时反射、无边界宏/元编程；不把语法数量当语言成熟度指标。

## 33. 关键语法决议表（实施前必须确认）

| 争议 / 备选 | 本文推荐 |
|---|---|
| 省略返回类型 vs 自动推导 | 维持现行 void；用 `: _` 显式推导 |
| `let` vs 现行 `=` | 保留 `=` 新建/更新；可选 `let` 专用于不可变绑定，禁止暗改原赋值语义 |
| 可选链 `?.` 与 `?` 后字段 | edition/迁移处理；`(v?).field` 明确传播；无法保证兼容时先库函数 |
| 条件匹配多套语法 | `expr is Pattern`、maybe `?=` 主线；guard 作为明确提前退出补充 |
| 多子句与默认参数重载 | 模块+name+arity；子句共享签名；默认值在编译期补齐，不隐式新增 Handler identity |
| 普通 Actor 方法调用 | 必须显式 send/call/request；不让普通点号调用默认挂起 |
| `<-` 与 `<:-` | 普通失败跳过、严格失败报错；扩展前核对 lexer/既有语法 |
| Zip | `&&` 仅推导式候选；也可先 `zip/zip_exact` 库 API，绝非线程并行 |
| reduce / collect / yield | reduce 累加、collect/emit 构造、yield 惰性交付，三者复用 typed iterator/CFG |
| Range 放进列表 | 显式推导或 collect，避免将 `[range]` 歧义解释为展开 |
| `where` 局部函数 | 与泛型 where 严格分离；有歧义改用 local block |
| `Err` 与 rollback | Err 保留正常提交；rollback 显式丢弃私有候选状态 |
| 共享数据 | Frozen 只读共享；不恢复通用可变 Shared GC |
| `in` 对 Map | 检查 key；常量优化需保持求值顺序 |
| `Fn<T,R,Pure>` | 以独立效果约束优先，不破坏现有 Fn 最后参数为返回类型 |
| 单文件/热更新 | 稳定导出、协议/字段 identity 与 layout 分离，旧版本 pin 保留 |

以上为建议设计取舍，不代表用户已逐条批准。实现前将最终决定写入语言 RFC/规范，并为任何破坏兼容的变更提供明确版本与迁移策略。

## 34. LC-30：验收计划（P0）

### 34.1 功能正确性

每项语法至少包含：

- Parser 正例、错误位置、歧义/优先级、兼容语法和边界负例。
- Typecheck/所有权/效果正负例；跨模块与泛型实例化；明确不可用后端。
- 同源 MIR、VM、Shell、Cranelift、可恢复 JIT、LLVM AOT 差分（对当前支持范围），Windows/Linux 运行。注意原生 main 的退出码不是完整语言返回值，比较 stdout、类型化结果、状态与错误。
- 异步语法在 Actor/普通函数、挂起恢复、`?`、取消、deadline、资源配额、错误顺序的回归。
- Actor 新语法与已有 send/request/receive/select、监督、版本/迁移和远程消息互操作。保持真实工作量和现行安全约束。
- 模糊测试 parser/模式/packet/格式化/IR verifier，编译期复杂度限额；必要时生成随机小程序比较优化开关前后。

### 34.2 性能验收矩阵

| 场景 | 可验证指标 |
|---|---|
| 无用推导式 | MIR/IR 无结果容器构造，实际 alloc count/bytes、RSS、CPU，保留 head 执行次数 |
| 推导式融合 | 中间集合数量、迭代次数、结果与错误顺序、实测时间 |
| reduce/Builder | 小累加器/字段寄存器化、扩容次数、分配、输出一致 |
| Iterator/Stream | 实际消费数、背压/取消、内存有界、无中间 Vec |
| 借用/Move/原地 | 实际 clone/拷贝字节、原缓冲复用、所有权负例 |
| 字符串/IoData | 分配和拼接字节、scatter/gather 提交、部分写正确性 |
| 模式/多子句 | 决策树、jump table/哈希路径、不同规模分派耗时 |
| 泛型/闭包 | 静态直接调用、装箱/分配次数、编译时间、code size |
| 原生布局/SoA/SIMD | 连续布局、CPU feature 回退、带宽、cache miss、语义一致 |
| Actor 语法糖 | 同语义旧 API A/B，不能新增不必要 runtime 对象；Ref/取消/配额一致 |
| 约束类型/边界检查 | 证明日志、负例仍拒绝、非法数据仍检查 |
| 全局编译器 | 编译时间、JIT 首次编译、机器码大小、峰值编译内存、运行性能 |

用 10K/100K/1M 等规模（按实际负载），同机、独立构建目录、同编译 profile/worker、交替 A/B、至少 5 次独立进程；记录原始值、中位数、波动。对优化器增加的编译时间/代码大小与运行收益一并判断。共享 CI 只作正确性 smoke。不能用预测星级、理论复杂度或 MIR 变化替代真实数据。

### 34.3 建议的实施里程碑

| 批次 | 实施任务 | 必须交付 |
|---|---|---|
| L00 | LC-00/01 | 最新支持矩阵、已发现语法缺陷修复、规范与兼容决议 |
| L01 | LC-02/03 | 效果/用途基础，Vec Discard 优化及跨后端回归 |
| L02 | LC-03/04 | Map/Binary Discard、死赋值、融合、reduce 和容量推导 |
| L03 | LC-05/06 | 统一模式 IR、多参数/子句/arity、maybe/is/in |
| L04 | LC-07/08/09 | 类型推导、可选链、默认参数/结构体、格式化 |
| L05 | LC-10/11 | 生成器、Range、Zip、借用/Move、原地更新 |
| L06 | LC-12/13 | IoData/单位/资源类型、Actor 调用/Ref/错误 |
| L07 | LC-14/15 | defer/using、状态机、Protocol、显式回滚 |
| L08 | LC-16/17/18 | 高级数据类型、Builder、Iterator/Stream、聚合 |
| L09 | LC-19/20/21 | 函数组合、效果、select、结构化并发 |
| L10 | LC-22/23/24 | Frozen、编译期计算、BitString/packet |
| L11 | LC-25/26 | derive/宏、布局/SoA/SIMD |
| L12 | LC-27/28 | 通用优化、优化报告和工程工具（基础部分提前建设） |
| L13 | LC-30 | 全仓一致性与性能最终验收、稳定语言规范 |
| 后续 | LC-29 | 根据实际需求与收益选择，不阻塞验收 |

实施时允许把相关测试/工具提前到最需要的批次，不能等所有功能堆完才首次验证核心语义。每个批次形成可回退的小提交；如当前工具链不可用，标记已修改待验收并停止依赖未验证假设的危险改动。

## 35. 源码入口与记录模板

| 方向 | 前次读取的源码或文档入口 |
|---|---|
| 词法/AST | `src/ucellc-lexer/src/lib.rs`、`src/ucellc-parser/src/lib.rs` |
| 语法糖/闭包/导出 | `src/ucellc-parser/src/syntax_sugar.rs`、`anonymous.rs`、`exports.rs` |
| 模式与 Binary | `src/ucellc-parser/src/list_patterns.rs`、`list_patterns/bytes.rs`、`seg_spec.rs` |
| 推导式 | `src/ucellc-parser/src/comprehension.rs`、`src/ucellc-mir/src/nested.rs` |
| 类型与集合 | `src/ucellc-hir/src/lib.rs`、`aggregates.rs` |
| 泛型/trait/所有权 | `src/ucellc-mir/src/monomorphize.rs`、`nominal*.rs`、`traits.rs`、`owned_boundary.rs` |
| MIR 优化 | `src/ucellc-mir/src/vector_liveness.rs`、`vector_liveness/private_vec.rs`、`const_table.rs` |
| Async lowering | `src/ucellc-async-mir/src/control.rs`、`control_propagation.rs`、`owned*.rs` |
| Actor 协议/Ref | `src/ucellc-actor/src/local_actor.rs`、`local_receive_calls.rs`、`nested_contract.rs`、`select.rs` |
| LLVM / Cranelift | `src/ucellc-llvm/src/*`、`src/ucell-nested-vm/src/cranelift_jit*`、`resumable_jit*` |
| 项目、Shell、CLI | `src/ucellc-project/src/*`、`src/ucell-eval/src/*` |
| 现有测试/示例 | `tests/integration/syntax-audit-probes.json`、`syntax-audit-windows.cjs`、`tests/stdlib/syntax_expr_block_test.cer`、`examples/comprehensions/main.cer` |
| 现有规范 | `docs/language/语言参考.md`、`语法审计.md`、`挂起推导式与函数值.md`、`错误传播与复杂挂起表达式.md`、`Ref与选择性接收.md` |

路径以当前实际仓库为准，未运行的命令不声明已验证。重点参考 [挂起推导式规范](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/language/挂起推导式与函数值.md) 中左到右求值、输入快照、恢复与 `?` 规则，避免优化时破坏已有设计。

```text
任务 ID / 优先级：
基线完整 SHA / 语言 edition：
当前能力与缺口：
语法决议（正式 / 实验 / 兼容）：
语义、所有权、错误、效果与热更新契约：
AST/HIR/MIR 降级及优化实现：
涉及的后端 / 修改文件：
正例、负例、差分与 IR 回归：
实际编译、测试与性能命令和结果：
优化前后 IR / 原始 A/B 数据（未测则注明）：
不支持的后端 / 剩余风险：
新提交完整 SHA：
验收状态及后续任务：
```

## 36. 最终交付清单

- [ ] 一份统一、版本化的 `.cer` 语言规范与语法迁移说明。
- [ ] 当前能力/后端支持矩阵及已知拒绝项，修复文档过时问题。
- [ ] 现有语法缺陷修复与完整回归。
- [ ] 推导式结果消除、融合、容量分析及 IR/分配验收。
- [ ] 完整模式、多子句、arity、maybe/is/in 等表达式扩展。
- [ ] 现代类型推导、错误、结构体、格式化及便捷函数调用。
- [ ] Actor 协议、状态机、类型化 Ref、显式状态回滚、结构化并发和资源安全。
- [ ] 借用/Move、IoData、Frozen、Iterator、Builder、Stream、编译期计算与协议布局。
- [ ] MIR/SSA 通用优化、编译器优化诊断与可重复基准。
- [ ] 标准库与示例、格式化/LSP、跨平台/多执行引擎验收。
- [ ] 每项已完成任务的实际测试结果、性能原始数据、最终 SHA 和未验证事项。

---

**核心原则：高级表达式不应必然产生高级表达式的运行成本。** 本文尤其建议先实现未使用推导式结果消除与安全集合融合，再将统一的效果、所有权和结果用途分析扩展至全语言。语法增强必须同时具有清晰的用户语义、编译方案、兼容规则及可验证的实际收益。本文未修改或提交仓库源码，也未宣称新增语法已通过编译或性能测试。
