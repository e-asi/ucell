# ucell 实现状态 — 核心语言优先

开发分支：`feature/runtime-s0`。技术主设计：仓库根目录 v2.2 开发计划。最新开发优先级：[`CORE-ROADMAP.md`](CORE-ROADMAP.md)。

> 此文件仅记录已经提交的**源码原型**及待做事项。未经编译、测试、ABI/跨平台和故障验收，不代表功能已完成或可用于生产。

## 当前方向决策（2026-11-02）

- **已删除 PostgreSQL/SQL 专用的两个 crate 和 14 个文件**：`ucell-postgres-authority`、`ucell-provider-sql`、相关测试、表结构和专用文档。
- 工作区不应引入 PostgreSQL 驱动。默认 Actor、异步调度、编译器和热更新**不能依赖数据库**。
- 早期实验性持久化 inbox/owner-fence 是与编程语言核心分离的可选模块，当前暂停扩展；不再以远端日志链头或 SQL 租约为语言执行前提。
- 允许未来在标准库中加入数据库驱动，但不应反向控制 Actor 调度、代码热更新或内存管理。

## 源码已有的核心原型（不代表验收通过）

| 领域 | 源码原型 | 仍未完成 |
|---|---|---|
| 词法/解析 | Unicode .cer、函数与 Actor AST、基本类型引用、if/while/match、await | 泛型声明和实例化、结果/错误传播、模块导入、更多模式与诊断 |
| 类型和 HIR | 基础标量类型检查、调用与 Actor ID 语义校验、match 穷尽性、早期所有权/effect 扫描 | 完整 typed MIR、全生命周期借用、安全泛型、错误类型 |
| MIR/LLVM | i64/u64/bool 标量 CFG、有限原生函数与 Actor/async guest 实验 | 统一原生 LLVM 生成、异常路径、跨模块链接和 ABI 验收 |
| Runtime | M:N work stealing、单 Actor 顺序消费、bounded mailbox、监视与监督树 | 预占调度、消息搬运成本、异步 I/O 调度和实际规模化性能 |
| 热更新 | 版本 CodeImage 强引用、Actor 影子状态迁移、签名 ARB、原生加载实验 | 完整单文件产物、原子切换/回滚、旧版本生命周期和 Windows/Linux 验收 |
| 标准库 | 有限底层网络/时间/消息原型 | 统一 std API、集合、文件、SSL/TLS、FFI 和跨平台生态 |

## 本次已经提交的语言核心改动

- `ucell-mailbox`：移除 BTreeMap 全局排序路径，改成按序号双向链索引、按标签 FIFO 索引；**预期 O(1)** 的发送/取指定标签/取全局最早消息（哈希表均摊）。同时增加 try_recv_any/try_recv_tag 和受限单锁批量出队，保留无消息/关闭区分；有序性、容量与关闭回归测试源码已补。
- `ucellc-hir`：非 unit 函数必须在所有可达分支返回；if/else、布尔或 wildcard 穷尽性 match 等组合逻辑支持静态覆盖分析，while 不错误假定一定执行。
- `ucellc-lexer`：新增 0b/0B、0o/0O、0x/0X 和十进制格式严格数字扫描，验证下划线位置、进制合法字符、i64 溢出并提供错误 span；源码测试含合法及非法值。

## 后续优先任务

1. P0：泛型、Result/Option/?、多文件 module/import、typed MIR/LLVM、完整错误诊断及借用检查。
2. P1：Actor 选择性接收、消息零/低拷贝、调度器公平与 async I/O。
3. P2：单文件原生包、版本 ABI、状态迁移、热加载及旧 image 回收。
4. P3：系统性吞吐、尾延迟、内存、网络与热更新时间基准。
5. P4：网络/文件/集合/标准库、FFI/NIF、可选数据库驱动。

严格保持用户指定：在持续源码实现阶段不在中途运行编译、测试或 CI；完成里程碑后必须集中开展完整验收。

历史提交和旧文档中的 SQL 研发记录不再作为后续开发优先级依据。


## P0 Compiler update — native scalar generics and offline module imports (source-only)

This continuation made two linked compiler milestones:

- **Native scalar generic specialization:** `ucellc-parser` now retains up to 8 generic type parameters on top-level functions. `ucellc-mir::monomorphize` infers concrete `i64/u64/bool` argument types, substitutes signatures and local annotations, deduplicates up to 256 instantiated functions, rewrites recursive/nested generic call sites and feeds ordinary concrete functions to the existing typed MIR and LLVM AOT path. All unused generic signatures are structurally validated. The CLI runs specialization before HIR/effects/ownership; unspecialized HIR/standalone MIR rejects. Parser/pass/LLVM source tests cover separate boolean/integer symbols, nested calls, collisions and inference errors. It is NOT general trait/aggregate/async generic support and has NOT been compiled or run.
- **Offline multi-file module linker:** parser now carries ordered `import` declarations. New `ucellc-project` resolves `module a.b` from `ROOT/a/b.cer`, checks exact names, canonical root-bound files, max 64 modules, file and import size bounds, DAG cycles, explicit public visibility and ambiguous/private/undeclared functions. It emits globally unique native function names and rewrites module-qualified/unqualified static calls before HIR/MIR/LLVM; generic templates remain available for later scalar specialization. CLI adds `check-project`, `emit-project-llvm`, `build-project`; standalone calls with unresolved imports fail closed. Scalar project + cross-file generic examples and positive/negative source tests added. Actor cross-module linking, incremental compilation, aggregate APIs and stable hot-upgrade module ABI remain OPEN.

No PostgreSQL dependency reintroduced; no compile, test, CI, native execution or benchmark was run. See `docs/cer-language-spec-v0.1.md`, `docs/CORE-ROADMAP.md`, `examples/generic-scalar` and `examples/module-project`.


## Additional P0 compiler work: contextual inference and void calls

- Scalar generic monomorphizer now applies expected result types from
  declared locals/returns and concrete callee arguments; it infers
  positive integer literals as `u64` only with a real `u64` context,
  processes all concrete generic arguments before postponable
  integer literals and propagates inferred types to nested generic
  calls. Rejected negative/nonliteral conversions are not silently
  allowed. Generic references from async/Actor handlers fail closed,
  including references in while-loop conditions.
- Scalar MIR and native LLVM add proper statement-level
  `Instruction::CallUnit` and `call void`; no return register,
  correct scalar argument ABI and no use of void result as a value.
  `ucellc-project` tests also cover native void calls across modules.
- Cross-module symbols now encode module path segments with their
  lengths to eliminate dotted/underscore ambiguities in the
  provisional LLVM symbol ABI. All native identities are still
  experimental, not released.
- No build, test, CI, runtime or benchmark executed. No SQL changes.


## P0 incremental: intrinsic generic constraints (source only)

- Parser now retains `type_bounds` paired with `type_params`.
  Monomorphization enforces `Scalar`, `Integer`, or `Bool`
  on every actual scalar specialization, and rejects unknown
  bounds even on unused generic templates. Native Actor lowering
  carries empty type-bound metadata for generated non-generic
  functions. LLVM source tests include positive integer
  instantiation and rejection of bool for `Integer`.
- User-defined trait resolution, generic aggregate ABI, exception
  propagation and full `Result/Option` HIR/MIR/LLVM remain open.
  Nothing was compiled or executed.


## P0 tagged sum types and propagation (source-only, incomplete native backend)

- Parser: postfix `?` is represented as a high-precedence
  `Expr::Unary{operator:"try"}`, preserving nested call and
  arithmetic precedence.
- HIR: parameterized `Ty::Option` and `Ty::Result`, built-in
  generic arity validation, contextual `Some/None/Ok/Err` typed
  construction, reserved constructor names, error-type equality
  for `Result ?`, `Option ?` family matching and explicit
  diagnostics in non-sum return functions. Nested/grouped values
  preserve sum context.
- `ucellc-mir::sum_layout`: provisional explicit-tag scalar
  value layouts, bounded nesting/size, no sentinel collision
  and invalid tag rejection. Ordinary scalar MIR explicitly
  fails closed on tagged sum signatures.
- Actor/async HIR explicitly reports `SumBackendUnsupported`
  on tagged or propagating expressions, avoiding an incorrect
  hot-update/continuation ABI.
- NEW restricted synchronous implementation: `ucellc-mir::tagged`
  now lowers shallow `Option<scalar>`/`Result<scalar,scalar>` into
  typed `Make/IsTag/Payload/Call` operations and explicit CFG
  `Return/Branch` exits. `?` returns a freshly typed failure
  immediately; success payload extraction occurs on the matching
  tag edge. `ucellc-llvm::tagged_llvm` emits real LLVM aggregate
  `{i8,i64}` or `{i8,i1}` native functions with checked
  add/subtract/multiply, malformed tag traps and a tagged main
  wrapper that exits 0 on Some/Ok, 1 on None/Err.
  `ucellc emit-mir/emit-llvm/build` source routing now selects
  this aggregate path rather than scalar sentinel substitution.
  Source tests and real .cer examples added, UNEXECUTED.
- NEW: first-class shallow tagged parameters and explicitly typed
  tagged locals now use exact aggregate LLVM parameter ABI;
  HIR contextual constructors follow formal argument types and
  `?` can consume a tagged local/argument. Tagged SSA verifier
  requires unique definitions and all-path availability for every
  value, rejecting sibling-branch reads/undefined registers.
- OPEN: mixed scalar/tagged return signatures, nested sums,
  tagged generics, deconstruction match, complete CFG
  joins, ownership/drop, stable FFI/CodeImage ABI and Actor/async
  continuation layout. No compilation/native ABI acceptance done.


## P0 continuation — tagged values as parameters/locals; SSA and static module linkage (SOURCE ONLY)

- `ucellc-mir::tagged` now has typed `Signature.parameters:
  Vec<Kind>`, where each argument may be a scalar or a shallow
  tagged value. `sum_expr` accepts typed sum locals and
  parameters, variants and typed calls; `let name:Result/...=`
  binds a tagged value without converting to an integer.
  `?` accepts sum locals/parameters and propagates the exact
  failure family. All supported payloads are scalar Copy types.
- `ucellc-llvm::tagged_llvm` now emits exact aggregate typed
  LLVM call arguments and function declarations in addition to
  tagged results. Native tests cover passing constructors,
  tagged forwarding and `?` on function parameters.
- `verify_ssa` checks registered parameter definitions,
  unique SSA definitions and guaranteed availability on every
  incoming forward CFG path; cross-branch/undefined reads,
  unreachable blocks and incorrectly typed destinations fail
  before LLVM emission. Positive and negative source tests
  added. The profile remains acyclic and does not yet support
  general phi/loop joins.
- The offline `ucellc-project` linker now permits shallow
  tagged public function calls in ONE static LLVM build and
  checks its DAG for a consistent tagged return ABI. Mixed
  tagged/scalar native returns, generic tagged functions and
  async signatures fail closed. Added project example and
  static LLVM typed-call test. This is NOT cross-image hot
  reload ABI or native FFI stability.
- Pending Rust/LLVM compilation, runtime and crash tests.
  Mixed return ABI, nested sums, aggregate enum patterns,
  generic ADTs, ownership-aware drop, Actor/async continuation
  and compiler diagnostics remain OPEN.


## P0 milestone — heterogeneous scalar/tagged calls and SSA-safe conditional joins (source-only)

- `ucellc-mir::tagged::Signature.result` changed from `Sum`
  to `Kind`; each synchronous function carries a distinct
  scalar or shallow tagged native return type. Tagged MIR now
  has one strongly typed native direct-call path for scalar and
  aggregate returns. Scalar calls can appear inside Option/Result
  constructors, typed lets, arithmetic and tagged success paths;
  implicit unwrapping and `?` in a scalar-returning function
  are rejected.
- `ucellc-llvm::tagged_llvm` emits matching per-function
  `i64/i1/{i8,payload}` return types and exact typed call
  instructions. Its executable main wrapper supports either
  scalar or tagged main while preserving the correct process
  exit semantics.
- `ucellc-llvm::emit_ir` and `ucellc-cli emit-mir` select
  this backend if any function has a tagged parameter or result.
  `ucellc-project` now validates concrete heterogeneous
  native signatures across static imports rather than
  restricting the whole source image to tagged returns.
- Tagged `if` / `else` can now merge forward to a new
  basic block when either branch falls through, and may
  contain an early return in one branch. Branch-local
  bindings and lexical block locals do not escape; SSA
  dominance checking rejects cross-branch undefined reads.
  No Phi, mutation joins, loops/backward CFG or async ABI.
- Added mixed-native and mixed-project .cer examples and
  positive/negative MIR/LLVM/project-linker source tests.
  All remain **uncompiled and unexecuted**.


## P0 follow-up — scalar match in tagged functions (SOURCE ONLY)

- Tagged MIR now lowers scalar-pattern `match` to strict
  forward-only typed CFG branches and supports both early
  tagged returns and fallthrough to a verified shared join.
  Integer scrutinees require wildcard coverage; boolean
  matches require both literal cases or wildcard. Duplicate
  patterns, wildcard before the last arm and mismatched
  literal/scrutinee types fail closed.
- The LLVM backend uses its existing typed comparison and
  branch operations; added source tests for exhaustive
  matching, forward joins and uninitialized branch-local
  rejection. `examples/mixed-native/matching.cer` added.
- The compiler does NOT yet parse or lower algebraic
  `Some/None/Ok/Err` patterns; no full ADT ownership, Phi
  merges or loop support. This remains a partial P0 milestone.
  No compilation or native execution ran.


## Tagged native integer division and ordering parity (SOURCE ONLY)

- Typed Tagged MIR adds `Divide`, `Remainder`,
  `Less/LessEqual/Greater/GreaterEqual`; comparison results
  remain bool and ordered operands must have the same concrete
  i64/u64 type. All reads remain subject to SSA dominance.
- The LLVM backend emits zero-divisor checks before sdiv/udiv/
  srem/urem and signed i64::MIN/-1 overflow checks before
  sdiv/srem. It uses exact signed vs unsigned ordering
  intrinsics to prevent silently changing comparisons.
- Added positive and negative source fixtures for the new
  native operations. No compilation, tests or benchmarks ran.
