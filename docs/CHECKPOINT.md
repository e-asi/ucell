# ucell 开发检查点（核心语言主线）

**日期**：2026-11-02  
**唯一开发分支**：`feature/runtime-s0`（不修改 main）  
**主路线**：[`docs/CORE-ROADMAP.md`](CORE-ROADMAP.md)  
**源代码状态**：已提交但尚未编译、测试或验收。

## 一、用户最新决策（优先遵守）

开发重心从 PostgreSQL、持久化 Actor 日志和数据库事务切换回**编程语言本身**。按下列顺序持续实现：

1. P0 编译器完整性：.cer 词法/语法、类型系统、函数、泛型、模式匹配、Result/Option/错误处理、模块系统、完整 LLVM 原生编译。
2. P1 Actor 高并发：轻量 Actor、消息邮箱、选择性接收、M:N/work stealing、async I/O、线程/内存所有权与 GC/arena 策略。
3. P2 热更新：签名单文件可执行产物、版本化装载与函数入口、Actor 状态迁移、原子发布/失败回退、旧版本回收。
4. P3 性能：消息复制与内存占用、调度/网络 I/O、ABI 调用成本及基准。
5. P4 标准库生态：网络、文件、集合、时间、FFI/NIF/Port；数据库只能作为可选驱动。

**禁止：** 重新把 SQL、PostgreSQL 外部权威租约或数据库事务实现成编译器/Actor 默认依赖。分布式一致性方案暂后置，不应阻碍核心语言完成。

## 二、本次实际修改

### 已删除

已从开发分支删除如下纯 SQL 特化包全部已知文件（共 14 个）：

- `crates/ucell-postgres-authority/`：Cargo.toml、schema.sql、src/lib.rs、lease.rs、shared_lease_scheduler.rs、lease_control_plane.rs、tests/postgres_cas.rs
- `crates/ucell-provider-sql/`：Cargo.toml、src/lib.rs、guarded.rs、fenced_tcp_host.rs、tests/reconcile_postgres.rs
- `docs/ucell-postgres-authority.md`、`docs/ucell-provider-sql-reconciliation.md`

Cargo workspace 是 `crates/*` 动态成员；这两个 crate 删除后不再成为工作区包。原有通用 Actor、scheduler、代码装载、签名包和可选日志/owner-fence trait 保留，不再开发其 PostgreSQL 适配。

### 新源码

- `ucell-mailbox/src/lib.rs`：全局 FIFO 从 BTreeMap 更新为双向链结点 HashMap + 按标签 VecDeque 序号索引。发送、按标签取、任意取均为均摊预期 O(1)，不复制消息主体，容量、close 和等待行为保留。随后新增非阻塞 try_recv_tag/try_recv_any 及按标签/全局 FIFO 的有界单锁批量出队，减少一次批量获取时的重复锁开销；测试源码已补。
- `ucellc-hir/src/lib.rs`：新增 if/else、穷尽 match、嵌套 Block 的全路径返回分析，拒绝非 unit 函数隐式 fallthrough，while 不被当作必定执行。
- `ucellc-lexer/src/lib.rs`：checked 2/8/10/16 进制字面量解析、数字下划线位置检查和溢出诊断。

所有这些均附有未运行的源码测试。

## 三、下一轮从哪里接着开发

**先推进 P0：**

- 泛型声明 + 类型参数合法性与实例化策略；
- Result<T,E>/Option<T> AST → HIR → MIR 贯通，明确 `?` 传播的函数签名与错误 ABI；
- module/import 与跨文件符号表、稳定公开函数签名、增量构建；
- Typed MIR/LLVM 持续扩展（不可把“解析成功”冒充原生执行成功）。

随后推进 P1 的 Actor 选择性 receive 模式、邮箱批量入出队、调度预算和跨平台异步 I/O；P2 的完整单文件原生热更新与旧代码生命周期。具体顺序及验收要求见 `CORE-ROADMAP.md`。

## 四、继续开发与安全规则

- 继续**单个分支 `feature/runtime-s0`**；不新建功能分支，不修改 main。
- 保持用户之前的“源码先实现，后集中编译/测试/CI”要求。
- 每个小里程碑附源码正反例、错误边界和本文件检查点。
- 不把未验收源码表述为“全部完成”；最终必须执行多平台编译、单元测试、并发测试、基准、热更新失败注入及安全验收。
- 历史 SQL 与持久化专项记录可从 Git 历史查看，但**不再决定当前开发方向**。



## P0 continuation: scalar generic monomorphization + module/import static linker (2026-11-02)

- Only branch `feature/runtime-s0`. No SQL/PostgreSQL changes.
  No compilation, tests, CI, clang executable build, benchmark or
  cross-platform acceptance executed, per user request.
- Parser: Function gains `type_params:Vec<String>`; declarations such
  as `fn id<T>(x:T)->T` and bounded 8-param syntax now parse with
  duplicate/empty checks. Actor handlers reject generics. Program
  gains `imports:Vec<String>` with bounded, deduplicated dotted
  `import a.b;` declarations following `module`.
  MIR and native Actor transformed Function constructors were updated.
- New `ucellc-mir/src/monomorphize.rs`: closed-world, typed
  `i64/u64/bool` generic instantiation from scalar argument types
  and known function signatures. Substitute parameters, local
  annotations and returns; cache each concrete specialization
  once, max 256, and rewrite call sites including nested calls.
  Unsupported/uninferable/conflicting type parameters, aggregate
  or async generics and unsafe symbols are explicit errors.
  Even unused generic templates are signature-validated.
  Non-generic modules are passed through unchanged.
- `ucellc-cli::program` now specializes first before HIR/effect/
  ownership checks; `ucellc-mir::lower_functions` specializes for
  standalone native LLVM emit entry points. HIR rejects raw generic
  templates and unresolved imports; standalone MIR rejects unresolved
  imports. LLVM source tests cover independently emitted scalar
  generic symbols and ABI-typed calls.
- New `crates/ucellc-project`: static offline import resolver for
  modules mapped from `ROOT/app/math.cer` to `module app.math`.
  Enforces canonical source-root confinement, regular files,
  bounded source bytes/modules, exact module declaration, acyclic
  import DAG and explicit `pub fn` visibility; unresolved,
  private, ambiguous or duplicate native function symbols reject.
  Rewrites qualified/unqualified calls to deterministic LLVM-safe
  names; root module's main becomes executable `main`.
  Parser project metadata is removed only after successful link.
  Actor/aggregate cross-module ABI is deliberately unsupported.
- Compiler CLI now supports:
  `ucellc check-project ROOT_DIR ENTRY_MODULE`,
  `ucellc emit-project-llvm ROOT_DIR ENTRY_MODULE OUTPUT.ll`,
  `ucellc build-project ROOT_DIR ENTRY_MODULE OUTPUT`.
  Legacy single-file build emits explicit use-project diagnostic if
  unresolved imports exist, never silently ignores dependencies.
- New examples: `examples/generic-scalar/main.cer` and
  `examples/module-project/app/{math,main}.cer`.
  Source tests cover typed LLVM linking, imported generic
  specialization, reusing identical instantiations, conflicting
  inferences, unused template errors, private symbols, ambiguity,
  circular imports, missing path/module declarations and invalid
  imports; all tests UNEXECUTED.
- Documents updated: `docs/CORE-ROADMAP.md`,
  `docs/cer-language-spec-v0.1.md`,
  `docs/implementation-status.md`. These are source milestone
  descriptions, NOT acceptance signoff.
- Next P0: extend generic type inference with explicit type arguments,
  constraints/traits, aggregates, Option<T>/Result<T,E> and `?` in
  typed MIR + native LLVM; support public/imported Actor ABI and
  incremental project linking; improve diagnostic spans and then
  return to runtime P1 scheduling/I/O, P2 versioned hot update,
  P3 performance and P4 stdlib.


### Project entrypoint profile tightened (source-only)

- `ucellc-project::load` additionally requires the selected final
  project module to declare a **synchronous, non-generic, zero-arg
  `main`** returning unit or scalar i64/u64/bool, rejecting
  libraries with no executable entry and async/generic mains.
  Added negative entrypoint fixture; tests remain unexecuted.
- `ucellc-hir::check` rejects any unresolved `Program.imports`
  directly (with `UnlinkedImports` diagnostic), matching the
  standalone MIR fail-closed rule.
- This module link profile is native executable-only, not a general
  Actor dynamic package/FFI ABI or asynchronous multi-module compiler.


## P0 continued: expected-type generic inference, typed unit calls and unambiguous symbols

- Only `feature/runtime-s0`, main untouched. No compilation,
  unit/integration tests, CI, LLVM/clang execution, perf benchmarks
  or PostgreSQL-related development performed.
- `ucellc-mir::monomorphize` now uses declared scalar local types,
  return types and concrete function parameter signatures as context.
  Positive integer literal can specialize to u64 only when safely
  compatible; binding nonliteral arguments first makes `same(7,u64)`
  and `same(u64,7)` select the same native instantiation. Nested
  calls such as `same(id(7),x:u64)` propagate outer generic
  context into inner `id<u64>`. Bool comparison result does NOT
  change numeric operand specialization. Nonliteral conflicting
  scalar types fail closed.
- Specializer now scans `while` conditions as well as loop bodies
  for template references; otherwise it could remove declarations
  referenced only in conditions. Unsupported generic calls from
  async and Actor handlers fail closed rather than invoking a
  missing native symbol. Source tests cover the negative edges.
- `ucellc-mir::Instruction::CallUnit` represents a typed
  statement-only call to a void-return function. LLVM generator
  verifies original signatures, argument register types and emits
  `call void`. Function-as-value misuse fails; native cross-module
  unit calls get the same static symbol binding.
- `ucellc-project` mangler now uses length-prefixed source module
  path components, avoiding `app.math` vs `app__math`
  collision without nondeterministic source hashing. The linker's
  provisional ABI is NOT stable or production-verified.
- Next P0 milestone remains Option/Result and checked `?`
  semantics through HIR, typed CFG MIR and native LLVM; do not
  introduce an untyped sentinel-based shortcut. Follow with
  aggregate types, generic constraints, cross-module type symbol
  linking, then P1/P2/P3/P4 milestones in CORE-ROADMAP.


## P0 continued: bounded built-in scalar generic constraints (SOURCE ONLY)

- Single branch `feature/runtime-s0`, main untouched, no SQL code.
  No Rust compiler invocation, unit/integration tests, CI, clang
  build or benchmark was executed.
- Parser `Function` gains `type_bounds:Vec<Option<String>>`,
  paired with `type_params`. Grammar now accepts
  `fn twice<T:Integer>(x:T)->T{...}` and multiple bounded
  parameters such as `A:Scalar,B:Bool`. No dynamic trait ABI.
- `ucellc-mir::monomorphize` validates all bound names, including
  unused templates. `Integer` permits i64/u64; `Bool` permits
  bool; `Scalar`/omitted permits the existing 3 scalar kinds.
  Exact type instances are checked before generating native MIR
  functions; unknown constraints and wrong scalar type fail closed.
  `instance.type_bounds` is cleared after concrete specialization.
- Native Actor transformed Function constructors updated to include
  the new non-generic bound field. Parser/MIR/LLVM source tests added.
- Next P0: implement real tagged `Option<T>/Result<T,E>` layout,
  typed construction/destructuring and `?` early-exit through HIR,
  MIR, LLVM and async safety; don't use sentinel encodings or
  claim complete generics before ownership and aggregate ABI exist.


## P0 Option/Result/? tagged frontend and provisional value ABI — SOURCE ONLY

- Continued only on `feature/runtime-s0`, main not modified.
  No SQL/PostgreSQL features, no compilation/testing/CI/clang,
  no actual native execution or benchmark.
- `ucellc-parser` now recognizes high-precedence postfix `?`,
  stores it in existing Unary AST operator `try`, tests nested
  call/arithmetic expression precedence.
- `ucellc-hir` expands `Ty` with distinct `Option(Box<Ty>)`
  and `Result(Box<Ty>,Box<Ty>)` variants, validates built-in
  type argument arities and contextual constructors `Some(value)`,
  `None()`, `Ok(value)`, `Err(value)`; constructors are reserved
  function names. Nested/grouped constructor expressions retain
  context. Unconstrained None/Err cannot infer a type and fail.
- The `?` operator checks that the enclosing function returns
  the same sum family, and for Result the operand E matches the
  enclosing Result E exactly; success payload types may differ.
  It rejects non-sum operands or unsupported enclosing functions.
  HIR source tests cover Option and Result success, nested
  values, wrong error type and wrong argument shape.
- New `ucellc-mir::sum_layout` has a provisional packed
  discriminant + explicitly aligned payload description for
  bounded nested i64/u64/bool Option/Result. It checks discriminator
  membership/validity, no integer sentinel/null pointer overlap,
  maximum depth 16 and value size 4096, with source tests.
- **NOT EXECUTABLE YET:** Existing typed scalar MIR/LLVM still
  rejects sum signatures after shape validation. Async/Actor
  HIR explicitly rejects tagged sum/`?` until hot-updatable
  continuation ABI is designed. Do not describe this as fully
  implemented native `Result/Option` or `?` codegen.
- Next P0 implementation: typed sum MIR
  `MakeVariant/Tag/ExtractPayload`, early-return `?` CFG,
  scoped cleanup and LLVM aggregate type/call ABI; integrate
  ordinary function calls and error propagation, then
  additional match patterns (Some/None/Ok/Err) and ownership
  of nested aggregates. Continue generics/modules and then
  P1 Actor, P2 hot reload, P3 performance, P4 stdlib.


### Linked native ABI gate

- `ucellc-project` now rejects imported/exported tagged
  Option/Result function signatures until the cross-module call
  layout is fully lowered and versioned. This is a fail-closed
  source-only safeguard; current project linker is scalar-only.
  Negative test added, unexecuted.


## 2026-11-02 P0: Real restricted tagged Sum MIR -> native LLVM (SOURCE ONLY)

- Continue **ONLY** `feature/runtime-s0`; do not create a new branch,
  do not change main, do NOT reintroduce SQL/PostgreSQL.
  As requested, no Rust compilation, cargo tests, clang IR validation,
  execution, CI, benchmarks, Linux/Windows or failure acceptance ran.
- New `crates/ucellc-mir/src/tagged.rs`: a separate typed
  synchronous `Option<i64/u64/bool>` and
  `Result<i64/u64/bool,i64/u64/bool>` MIR. Explicit
  `Make{sum,variant,payload}`, `IsTag`, `Payload`,
  typed direct `Call`, checked scalar arithmetic, equality and
  `Exit::{Return,Branch,Jump}` across basic blocks.
  `?` checks the source tag, early-returns a newly constructed
  correct outer `None` or `Err(E)`, and extracts the success
  payload only on the success edge. It supports contextual
  parenthesized `(Some(...))?` in the limited profile.
  Missing return, invalid tag/variant, incorrect E family,
  wrong argument kinds, unsupported control flow and trailing
  unreachable code fail closed. Verifier includes signature
  and variant-type checks; negative tampering fixture added.
- New `crates/ucellc-llvm/src/tagged_llvm.rs`: LLVM native
  aggregate return ABI internally uses `{ i8, i64 }` for wide
  payloads and `{ i8, i1 }` for bool-only payloads. Fully
  independent tag, no integer sentinel, separate payload and
  invalid-tag traps. Signed/unsigned checked add/subtract/multiply
  use LLVM overflow intrinsics, checked signed unary negation,
  typed comparisons, direct native tagged calls and explicit
  branch/return are emitted. The tagged executable main returns
  PROCESS exit 0 for Some/Ok (regardless of payload), exit 1
  for None/Err, to avoid misreporting Ok(12) as process failure.
  This process policy is not a public C/FFI ABI.
- `ucellc-llvm::emit_ir` now dispatches to the tagged backend
  whenever any synchronous function has a tagged result.
  `ucellc-cli` `emit-mir` also chooses the dedicated tagged
  MIR path, rather than treating tagged values as scalar registers.
  `emit-llvm`, `build`, `run` use `emit_ir`; however native
  execution has **NOT** been performed.
- New sources in `examples/tagged-native/`: real Result
  `read()? -> process()? -> main` and Option
  `Some/None` exhaustive if/else. Source tests cover nested
  calls, ? failure early return, distinct tags, checked arithmetic,
  LLVM aggregate calls, contextual constructors, wrong E and
  wrong tagged variant verification.
- **STRICT CURRENT LIMITS**: all functions in a tagged compilation
  unit must return shallow tagged sums; parameter arguments and
  locals must be i64/u64/bool scalar only. Only typed scalar let,
  scalar expressions (+,-,*,==,!=,! and checked neg),
  direct tagged calls, variant returns, ? and exhaustive
  returning if/else. No mixed scalar/tagged ABI, nested sums,
  sum-valued locals/arguments, tagged generics, match
  Some/None/Ok/Err, loops, generic drop/ownership, Actor/async
  continuation, cross-module public ABI or FFI. Those must be
  rejected, NOT silently interpreted.
- Previous CHECKPOINT statements of 'tagged MIR not yet
  implemented' describe the **prior** milestone and are now
  superseded by this section. Nevertheless all Rust/LLVM,
  platform, linker, runtime and semantic validation are OPEN.
- Next: actual user-defined enum/struct algebraic pattern
  coverage and typed CFG joins; mixed scalar/tagged function
  interface, LLVM call ABI, ownership-aware drop and Result
  error conversion; cross-module type signatures, generics and
  Actor/async continuation-frame ABI. Continue with P1 Actor
  runtime and P2 hot-upgrade priorities after compiler P0.


## P0: shallow tagged parameters, locals, verified SSA and static multi-module LLVM (SOURCE ONLY)

- **Branch `feature/runtime-s0` only**; `main` unchanged.
  No SQL/PostgreSQL code added. Per user-established policy,
  did NOT run cargo, Rust compilation, EUnit, unit/integration
  tests, CI, LLVM verifier, clang native build, benchmarks or
  Windows/Linux acceptance.
- `crates/ucellc-mir/src/tagged.rs`:
  * `Signature.parameters` now stores `Kind`, allowing
    scalar OR shallow tagged arguments; `Lower::expr_as`
    routes actual arguments by exact type.
  * Explicitly typed sum-valued `let` locals, sum-valued
    parameters, return of tagged bindings and `?` on tagged
    locals/arguments are now lowered without sentinel values.
    Constructors in formal tagged positions inherit type
    context, but sum-family/type mismatches fail closed.
  * Added source tests for local → function argument →
    local → `?` propagation and invalid constructors/locals.
- `crates/ucellc-llvm/src/tagged_llvm.rs` now emits correct
  native LLVM `{i8,i64}` or `{i8,i1}` parameter types
  for tagged sum arguments, preserving exact callee ABI
  across static calls. HIR also resolves constructors under
  formal tagged argument expected types.
- `verify_ssa` on tagged MIR rejects undefined SSA registers,
  multiple definitions, branch-external uses and unreadied
  terminator operands; incoming predecessor sets are intersected
  over a strict forward-only CFG to avoid values from a sibling
  branch being read. Added direct wrong-SSA negative source tests.
- `crates/ucellc-project/src/lib.rs`: permits tagged function
  signatures ONLY for one statically compiled LLVM image.
  Chooses one global scalar or tagged return ABI, rejects
  mixing those return profiles, async and generic tagged
  declarations and nested/unsupported tagged arguments.
  Entrypoint may return a shallow tagged type in tagged mode.
  `examples/tagged-native/forwarding.cer` and
  `examples/tagged-project/` added; cross-module LLVM tests
  assert exact aggregate callee signatures.
- **Still NOT verified or production-ready.** Next P0:
  real generic `Option/Result` monomorphization, typed
  Some/None/Ok/Err pattern matching, mixed scalar/tagged
  native function calls with a single verifier, sum-valued
  CFG joins and ownership/drop, then cross-code-image ABI
  and async/Actor frame schema. Complete P1 Actor runtime,
  P2 hot reload, P3 performance, P4 stdlib as laid out in
  `docs/CORE-ROADMAP.md`.


### Static linker Variant constructor bug fixed (SOURCE ONLY)

- The first tagged-project source audit found that the old module
  resolver treated `Some/None/Ok/Err` as ordinary unqualified
  functions, making even `return Ok(7)` fail before reaching MIR.
  `ucellc-project::resolve` now leaves these contextual compiler
  intrinsics intact across all static module rewrites.
- Public/user functions named `Some/None/Ok/Err` now fail closed
  both in the project linker and the standalone tagged MIR
  signature builder; they cannot shadow the compiler's tagged
  constructors. Added source tests for successful constructor
  resolution through the project and negative shadowing.
- ABI scope remains one LLVM image, without cross-version,
  external FFI or Actor hot-upgrade compatibility. No code was
  compiled, linked or tested.


## 2026-11-02 P0 next: heterogeneous scalar + tagged call ABI and if-join lowering (SOURCE ONLY)

- Work continued on **the same `feature/runtime-s0` branch**.
  No SQL/PostgreSQL code was added; `main` was not changed.
  Per user-established instruction, NO cargo check/build/test,
  clang, llvm-as, integration tests, CI or benchmarks were run.
- `ucellc-mir/src/tagged.rs`: `Signature.result` is now
  `Kind` rather than always `Sum`. `Lower::call_value`
  reads the concrete callee result and parameter types
  (scalar or shallow tagged); `scalar_expr` supports typed
  scalar-returning calls and `sum_expr` still supports
  tagged constructors and calls. `Return` uses the actual
  declared result kind; scalar-result functions cannot
  use `?`, even if their operands are tagged.
  MIR verifier checks call/result/argument kinds against each
  exact declared signature. Source negative fixtures reject
  implicit sum-to-scalar and wrong-family conversions.
- `ucellc-llvm/src/tagged_llvm.rs` generates exact
  `i64/i1/{i8,payload}` result and call argument types for
  every native function. A mixed program with scalar main
  uses scalar process-exit conversion; tagged main returns 0
  for Some/Ok and 1 for None/Err. Mixed normal/Result LLVM
  output fixture added.
- `ucellc-llvm/src/lib.rs` and `ucellc-cli/src/main.rs`
  select tagged MIR/LLVM when ANY signature contains a
  shallow sum, including an argument to a scalar-returning
  function. Pure scalar compilation continues using the
  original scalar backend.
- `ucellc-project/src/lib.rs`: closed-world static imports
  accept typed scalar and tagged returns in one private LLVM
  image. Reject nonconcrete return types, unsupported
  generic/async declarations, sum nesting and unsupported
  argument types in this tagged profile. Cross-code-image,
  shared-library, hot-update and FFI ABIs remain unimplemented.
- Tagged `Statement::If` now supports returning or falling
  through to forward-only SSA-safe join blocks; empty else is
  allowed and unguarded registers are never fabricated. Lexical
  `Block` restores its outer local binding environment;
  new branch-local bindings cannot escape and still must
  pass SSA dominance checks. No loops/backedges, Phi values
  or mutation across conditional joins yet.
- New examples `examples/mixed-native/`,
  `examples/mixed-project/`, and positive/negative MIR,
  LLVM and module-linking source fixtures. Not run.
- Next P0: pattern matching on tagged constructors
  Some/None/Ok/Err; general typed CFG/Phi joins and
  ownership/drop semantics, generic tagged values and
  reusable module ABI. P1 Actor scheduling/IO, P2 hot
  reload, P3 optimization, P4 stdlib follow the
  `docs/CORE-ROADMAP.md` priority plan.


## 2026-11-02 P0 continued: finite scalar match inside tagged CFG (SOURCE ONLY)

- All source changes stayed in `feature/runtime-s0`;
  main was unchanged. No SQL/PostgreSQL or distributed
  durability work was introduced. User-requested deferral
  of compile/test/CI/benchmarks remains in effect.
- `crates/ucellc-mir/src/tagged.rs` now imports `MatchArm`
  and `Pattern` and implements `Lower::match_arms`. It
  evaluates the typed scalar scrutinee once and lowers
  finite bool/i64/u64 literals through ordered typed
  equality + forward branches, with a final exhaustive
  fallback arm. It rejects duplicate literals, a wildcard
  before the last arm, incompatible scalar pattern kinds,
  nonexhaustive integer matches and nonexhaustive booleans.
  Branch bodies can return, propagate `?` or fall through;
  arm-local bindings do not escape; open predecessor blocks
  jump to a final forward-only SSA-safe join. Existing
  verification guards cross-arm uninitialized registers.
- Native LLVM source tests validate scalar-pattern comparisons,
  branches and join labels inside functions returning Result/
  Option. Negative fixtures validate nonexhaustive/duplicate
  and escaped local cases. New example at
  `examples/mixed-native/matching.cer`.
- This is **SCALAR** match support in a tagged-return function.
  Algebraic variant match patterns (`Some/None/Ok/Err`),
  scrutinee destructuring, Phi values, mutable control-flow
  joins, loops, generic enum patterns, async/Actor and stable
  hot-update ABI are still pending. No Rust compilation,
  llvm-as, clang, unit tests, integration or benchmarks
  were run.


## 2026-11-02 P0 arithmetic continuation: checked native div/rem/order (SOURCE ONLY)

- Still only `feature/runtime-s0` and never `main`.
  No SQL, no PostgreSQL dependencies, no cargo compiler,
  clang verifier, tests, CI or native execution.
- `ucellc-mir::tagged`: added verified binary operations
  Divide, Remainder, Less/LessEqual, Greater/GreaterEqual.
  Integer divisions and ordered comparisons require exact
  matching i64/u64 scalar types; ordered results are bool.
  SSA verifier lists all operands/destinations for the new
  operations and still forbids uninitialized/cross-branch
  uses.
- `ucellc-llvm::tagged_llvm`: integer `/` and `%`
  explicitly branch to trap on divisor 0; signed i64 min
  divided or remainder by -1 also traps before LLVM
  `sdiv/srem` so no LLVM poison/UB is relied upon.
  Signed/unsigned comparisons emit `icmp slt/sle/sgt/sge`
  or `icmp ult/ule/ugt/uge` based on source scalar kind.
  Added LLVM-IR-oriented regression fixtures, NOT executed.
- Pending: nested tagged destructuring and ownership,
  generic Option/Result specialization, Phi joins, loops,
  Actor/async frame ABI, dynamic hot-update signatures.


## 2026-11-02 P0 scalar match exhaustiveness hardening (SOURCE ONLY)

- Continued on `feature/runtime-s0` without SQL/PostgreSQL changes.
- The tagged MIR match lowering now refuses an unreachable final wildcard
  when both `true` and `false` have already been matched. This makes
  dead-arm diagnostics consistent with existing duplicate literal checks.
- Added two negative regression fixtures for both boolean arm orders.
- The code has NOT been compiled, run, unit-tested or benchmarked, following
  the current source-only workflow. Pattern destructuring for
  `Some/None/Ok/Err`, Phi joins and ownership are still outstanding.


## 2026-11-02 P0: Shallow Option/Result pattern destructuring (SOURCE ONLY)

- Parser AST now represents `Some(name)`, `None()`, `Ok(name)` and
  `Err(name)` in match arms. The parser validates variant payload arity.
- HIR validates the variant family against the scrutinee, rejects
  duplicate/non-exhaustive variant coverage, and gives each payload
  binding a typed, arm-local lexical scope.
- Tagged MIR builds ordered forward branches with `IsTag`, extracts
  successful `Payload` only within the selected arm, and merges
  non-returning arms via the existing forward CFG join. Invalid variant
  family, duplicate coverage, arity, cross-arm bindings and redundant
  trailing wildcard reject rather than silently falling back.
- Added positive and negative MIR source fixtures for both Option and
  Result. All source changes remain on `feature/runtime-s0`.
- **No cargo check/test/build, LLVM verification or native acceptance
  has run.** The change remains unverified until the later gate.
  This is a shallow scalar sum profile, not nested generic ADTs,
  arbitrary structural patterns, ownership-aware moves or Actor/async ABI.


## 2026-11-02 P0 semantic hardening: unreachable match arms (SOURCE ONLY)

- Corrected HIR branch reachability: an arm following exhaustive
  `true/false`, `Some/None`, or `Ok/Err` coverage now receives
  `UnreachablePattern`, even without a preceding wildcard.
- Reinitialized lexical bindings at the start of EACH arm, avoiding a
  mistaken carryover of a previous variant payload binding into a
  malformed/incompatible subsequent arm. Removed the prior conditional
  reset and kept strict arm-local scope.
- Added HIR negative fixtures for redundant wildcard arms across
  boolean, Option and Result domains, plus invalid-variant scope.
- Remains **uncompiled and untested** under the source-only workflow;
  neither compiler conformance nor LLVM execution is established.


## 2026-11-02 P0 continued: sum match ergonomics and CFG safety (SOURCE ONLY)

- Parser now accepts bare `None` as a nullary match pattern as well
  as `None()`. `Some/Ok/Err` still require a named scalar payload.
  Existing constructor-expression behavior is unchanged.
- Added MIR regression fixtures for one-time evaluation of a
  sum-returning match scrutinee call, a forward join after arms that
  fall through, and rejection of pattern payloads escaping their arm.
- Keeps signed/native hot-upgrade, runtime, and database architecture
  untouched; all work remains on `feature/runtime-s0`.
- No compilation, unit tests, CI, LLVM verification, or benchmarks
  were executed. Source-level implementation is not acceptance.


## 2026-11-02 P0/P1/P2 safety continuation (SOURCE ONLY)

All changes stayed on `feature/runtime-s0`; `main` was untouched.
Per the agreed workflow: no Rust compilation, unit tests, CI, LLVM validation,
benchmark or platform acceptance has been executed. Existing tests are
regression **sources**, NOT a pass report.

### Compiler P0
- Non-Copy algebraic `Pattern::Variant` had made the legacy scalar
  `ucellc-mir` match lowering non-exhaustive and moved a pattern out
  of a shared borrow. Corrected scalar MIR to match by reference,
  explicitly dereference literal payloads and reject variant patterns
  that require the tagged-sum backend.
- Added a negative scalar-backend regression and
  `examples/tagged-native/variant-match.cer` demonstrating typed
  `Some/None/Ok/Err` branches with mixed scalar + tagged calls.
- Remaining: complete generic ADTs, SSA Phi, borrow/drop ownership,
  native Actor/async aggregates, cross-image ABI, real conformance gates.

### Actor scheduler P1
- The task injector and shutdown stop flag now share a short admission
  mutex, preventing publishing an enqueue after the shutdown boundary.
  Rejected job values are dropped outside that mutex to avoid
  destructor reentrancy deadlocks.
- After worker joins, global injector jobs are drained and dropped
  outside locks even if cloned handles remain alive; unexecuted work is
  discarded and is NOT a delivery guarantee.
- Self-shutdown by a scheduler worker no longer attempts to join its
  own thread. Added source regressions covering queued-job retirement
  and worker-initiated shutdown.
- Still missing: preemption of long-running user handlers, actor-wide
  structured shutdown, fairness under load, native IOCP/epoll and
  validated throughput/memory measurements.

### Hot upgrade P2
- UpgradeCoordinator tracks the actual staged version, pins the former
  active image, and rolls back the default registry entry on a failed
  health gate. Stage failures now distinguish duplicate/retention.
- CodeRegistry adds mutex-atomic `activate_if_active(expected,new)`.
  Upgrade activation/rollback use CAS so a concurrent publisher is
  NEVER silently overwritten. A changed default returns
  `ConcurrentActivation` and leaves the phase pending.
- VersionedCell rejects same-version/different-release identity as a
  false no-op and defers old native image drops until AFTER the
  migration state mutex is released. Source tests cover destructor
  callbacks reentering that same cell.
- **LIMITATION:** a failed health gate rolls back ONLY the default
  code publication, NOT already migrated actor states, I/O side
  effects, suspended continuations, or partial distributed releases.
  Full orchestrated shadow-state rollback remains open.


## 2026-11-02 P0 compiler-wide non-Copy Pattern integration (SOURCE ONLY)

- The `Pattern::Variant{name,binding}` AST addition invalidated
  several pre-existing paths that assumed `Pattern: Copy`.
  The legacy scalar MIR now borrows patterns and rejects sum patterns;
  module import rewriting, generic monomorphization and native async
  Actor snapshot rewriting explicitly clone patterns.
- `ucellc-async-mir` now borrows pattern literals and rejects tagged
  patterns pending a real typed sum continuation-frame ABI. A negative
  source regression was added.
- `ucellc-native-async/actor_post_await` borrows bool patterns and
  retains its exhaustive true/false-only patch contract.
- `ucellc-continuation` source fingerprints now include the
  algebraic constructor and payload-binding identifier, so different
  patterns cannot silently reuse an old suspended plan identity.
- This integration prevents known source-level enum-exhaustiveness
  and non-Copy move errors, but has **NOT** passed cargo check,
  llvm-as, runtime tests, CI, or platform tests.


## 2026-11-02 P2/P3/P4: Actor checkpoint, memory, timer and shared table (SOURCE ONLY)

- VersionedCell now exposes opaque, pinned per-Actor
  `StateCheckpoint` values and `restore_after_upgrade` to roll back
  exactly one version transition if the current revision is still
  the expected successor. Every successful handler turn/migration
  increments a nonwrapping revision; saturation rejects new writes.
  Checkpoints carry a per-cell pointer-unique owner token to prevent
  state from another Actor being restored.
- Snapshot restore drops old code images outside the Actor state mutex.
  Source regressions cover clean restore, stale revision after a
  post-migration message, foreign-Actor checkpoint, and revision
  exhaustion. This is NOT a global release transaction nor a
  rollback of irreversible effects.
- `ucell-memory::BufferPool` now tracks cached capacity in O(1)
  instead of summing all pooled vectors on every return. Large
  allocations and buffer zero-initialization occur after releasing
  the shared pool mutex, reducing cross-Actor lock contention.
- `ucell-timer` no longer joins its own worker when a callback owns
  and shuts down the timer service. A source-level regression was
  added for this lifecycle path.
- `ucell-table::ShardedTable` uses a per-table seeded RandomState
  for shard selection rather than unseeded DefaultHasher, and offers
  `get_cloned` to read values without holding a shard lock while
  downstream user code runs.
- All tests and benchmark assertions above are source fixtures.
  **No builds, cargo tests, LLVM validation or benchmarks were run.**


## 2026-11-02 next continuous batch: lock-safe conversions, atomic rollback, bounded migrations (SOURCE ONLY)

- `ucell-upgrade::VersionedCell::migrate` now captures a canonical checkpoint and calls user-defined conversion outside the Actor state lock. It validates the expected revision, old release identity and schema at publication, returning `StateConflict` if a handler raced; no partially converted data is committed. Added converter reentrancy and concurrent-dispatch regression sources.
- `migrate_additive_batch_bounded` adds a caller-specified canonical output-byte budget (default public `migrate_additive_batch` budget: 64 MiB) for candidate states. Memory budget failures occur before any Actor state lock is acquired or mutations are committed.
- `restore_batch_after_upgrade` now supports process-local, all-or-nothing multi-Actor checkpoint restoration. It validates the provenance of each checkpoint, forbids duplicate Actor pointers, CAS-checks each Actor revision, requires a consistent upgraded native release identity, then swaps all states under deterministically ordered locks. Guest resources are dropped only after all locks have been released.
- `ucell-schema::encoded_size` computes exact canonical wire lengths without constructing a temporary serialization buffer. It enforces the same maximum depth, field counts and byte limit as `encode`; batch admission now calls it. Schema adaptation uses an indexed target-field map instead of a quadratic repeated linear scan.
- `ucell-memory::BufferPool` no longer pools zero-capacity Vec leases, closing a case where a pure byte budget could admit arbitrarily many zero-byte bucket objects.
- More complete architecture notes are in `docs/actor-shutdown-batch-upgrade.md`.
- **Source-only**. None of the added tests, code paths, race conditions, LLVM, Cargo, CI, Windows/Linux run-time behaviors or benchmarks have been executed/verified. SQL/PostgreSQL remains outside the language core.


## 2026-11-02 ongoing hardening: prepared-image pin and destructor reentrancy (SOURCE ONLY)

- `CodeRegistry::try_stage_pinned` now inserts the staged image and returns an Arc execution pin under the SAME registry mutex, eliminating the preflight-stage-to-pin reclaim window. The previous `try_stage` and `stage` APIs are retained as wrappers for callers that do not require a preparation pin.
- UpgradeCoordinator now owns a `staged` image pin from successful `prepare_verified` through preflight and migration commit. Aborted releases drop that pin outside coordinator locks before attempting targeted retirement.
- Failed `prepare_verified` admission hands the rejected CodeImage back, releases its phase mutex, then runs the native keepalive destructor. Successful commit similarly moves previous and staged pins out of mutex state and drops them after releasing phase lock.
- New regression sources test rejection callback reentry and staged image survival during concurrent reclaim. No compiler, runtime, CI, or performance validation has been executed.


## 2026-11-02 additional source hardening: preflight baseline and abort path

- Single-Actor additive migration delegates to the common optimistic batch path for consistent state revision checking and lock-free candidate construction; an identical release remains a zero-revision no-op.
- UpgradeCoordinator now captures and pins the *expected active baseline* at preflight, rather than reading whatever is active immediately before activation. `activate_if_active` rejects external publisher changes instead of overwriting them.
- Added `cancel_prepared` for `Prepared/Preflight` phases. It clears the target and image guards, transitions to Aborted, then attempts targeted inactive image retirement outside coordinator mutexes. It cannot cancel a published Active/Migrating release.
- New negative regression sources cover preflight publication races, cancellation, previously staged image retirement, and one-Actor additive idempotence.
- CAUTION: compare-and-activate currently compares active version IDs, not a monotonically increasing activation-generation counter; a complete ABA-resistant publication epoch remains a separate follow-up. No code/test/CI/bench verification was executed.


## 2026-11-02 continued: ABA-resistant publication epochs (SOURCE ONLY)

- `CodeRegistry` now increments a nonwrapping `epoch: u64` on every successful active publication, exposing `snapshot_active`, `active_ticket`, and `activate_if_snapshot(expected_version,expected_epoch,new_version)`.
- The coordinator captures a version+epoch at preflight, publishes the staged image by that exact CAS ticket, and stores the resulting published epoch. Failure rollback must match both the staged version and its publication epoch, preventing A->B->A ABA overwrite by a competing publisher.
- The healthy commit gate also requires the active ticket to match the publication that this coordinator activated. Otherwise it returns `ConcurrentActivation` without falsely claiming successful release.
- Stage, preflight, cancellation and commit continue retaining and dropping appropriate old/new CodeImage pins outside coordinator locks.
- New test sources cover activation ABA, rollback ABA and superseded success gate. **None were compiled or executed**. Full multi-node publication orchestration and real ABI validation remain open.


## 2026-11-02 continuing source-only: panic-safe Actor dispatch, superseded publisher retirement and tagged payload proofs

- `ucell-upgrade::VersionedCell::dispatch`: reject handler panic and invalid shadow-state result without dropping panic payloads or arbitrary handler return values under the Actor state lock. Successful publication also moves the old canonical state outside the lock before disposal. Source regressions use reentrant destructors to prove intended lock ordering; **not yet executed**.
- `UpgradeCoordinator::abandon_superseded`: explicit escape from Active/Migrating when a later publisher has changed the (version, epoch) active ticket. It clears the superseded coordinator's version pins, marks it Aborted, and attempts targeted image retirement outside locks, without overwriting the succeeding publication. It intentionally DOES NOT roll back already migrated Actors or external side effects. Source regression covers callback reentry during native unload.
- `ucellc-mir/tagged`: a second forward-CFG dataflow verifier now requires every `Op::Payload` to be dominated by a verified matching sum tag, either a known `Op::Make` or an `Op::IsTag` branch. Edge facts for Option/Result (exactly two tag alternatives) are intersected across all incoming CFG paths. Forged unguarded payloads and ambiguous merge-path extraction reject instead of reaching LLVM. This is a narrow shallow sum profile, not arbitrary nested ADT or Phi.
- `ucell-code-lifetime`: source regression ensures activation returns `EpochExhausted` without modifying the active publication when the nonwrapping epoch is saturated.
- All source changes remain on `feature/runtime-s0`. No build, cargo check/test, LLVM verification, native execution, CI or benchmark was performed, per the existing source-only development convention. Validation is an outstanding task.


## 2026-11-02 scheduler Runnable panic isolation (SOURCE ONLY)

- `ucell-scheduler::worker_loop` wraps each Runnable turn in `catch_unwind`; one Rust-panic task is discarded without killing its scheduler worker and reducing available execution threads.
- Native guest panic payload destructors are dropped outside injector, admission and worker-thread mutexes, while retaining the current Runnable Arc until the payload is disposed.
- Added a regression fixture where panic payload destructor re-enters the scheduler injector and enqueues more work. It must finish on the same surviving worker after the original panic.
- This is not hard CPU preemption and cannot isolate process abort, segfault or native UB. A user-defined Runnable that panics while holding its own scheduling token may still need higher-level supervision; `ActorTask` already handles its own handler termination. No test has been run.


## 2026-11-02 continuous P0/P1/P2: contextual sum matching and lock-short Actor turns (SOURCE ONLY)

- Actor `VersionedCell::new` materializes declared defaulted fields before storing canonical state. `snapshot()` captures version + Value in one short critical section, but encodes wire bytes outside the Actor mutex.
- Added an opt-in `dispatch_optimistic` API. It runs the handler over a detached state snapshot with no Actor mutex held and uses a revision + CodeImage identity + schema compare at commit; a competing handler/migration produces `StateConflict`, not lost updates. It deliberately does not retry handlers with irreversible external effects. Existing serialized `dispatch` semantics are unchanged.
- Regressions cover self-reentrant optimistic handlers, direct competing dispatch, stale-result destructor reentrancy, handler panic payload cleanup and unchanged state on failure. These are source-only fixtures.
- `ucell-runtime::shutdown` now marks ALL heterogeneous Actor mailboxes closed before dropping queued messages and notifying exits, then waits for scheduler workers. This avoids exit callback observers seeing arbitrary partially-shutdown sibling states and frees queued native pins before a blocked handler joins.
- `ucell-scheduler` now also catches a panic from destructor cleanup of failed Runnable or its panic payload, preventing one faulty guest cleanup from killing a worker. Includes a regression for a panic payload whose own Drop panics.
- Tagged MIR supports `match Some(...)` or `match Err(...)` when the enclosing function's concrete Option/Result return kind provides the correct constructor type. It rejects missing/wrong family context, preserving the shallow sum profile. LLVM IR regression sources cover the new lowering.
- All modifications use `feature/runtime-s0`. No compiler/test/CI execution occurred; these are NOT acceptance statements. Full generic ADT, Phi, ownership, native async and cross-image ABI are still pending.


## 2026-11-02 P0/P1/P4 continuous: MIR-proven payload fastpath and reentrant cleanup (SOURCE ONLY)

- Tagged LLVM emission now trusts the mandatory, preceding tagged MIR `verify_payload_tags` dominance pass. `Op::Payload` no longer emits a second tag extraction, `icmp ne`, and trap branch after successful branch proof. When native sum storage already matches its scalar payload kind, the result is bound directly by `extractvalue` instead of an extra `add 0`; a wide scalar boolean still requires `trunc i64 to i1`. Native `main` keeps its independent invalid-tag check, and division/overflow checks remain.
- HIR `match` scrutinee handling now matches the tagged MIR contract: `Some(...)`/`None()`/`Ok(...)`/`Err(...)` may inherit a precise Option/Result type from the enclosing function's declared return kind (including redundant parentheses), while ambiguous or wrong-family expressions still produce a context diagnostic. Source tests cover both paths.
- Runtime Actor termination now isolates panic payload destructor panics and processes queued messages one-by-one: a guest `Drop` panic cannot skip the remaining message drains and strand the Actor in non-quiescent state. Immediate and scheduled exit callback panic payload cleanup are also isolated without holding mailbox locks. Source tests exercise nested unwind cleanup and one-shot exit.
- TimerService now isolates native callback `Drop` panics on cancel, rejection, shutdown, and timer-worker execution. Pending callbacks are drained individually to avoid leaving other pinned native resources behind when one destructor panics. Source tests cover worker survival and full teardown.
- ucell-io pinned completion dispatch and synchronous buffer lease callbacks now dispose nested guest panic payloads before releasing the exact CodeImage retention guard, and return `CallbackPanicked` rather than letting a second Rust unwind escape. Source regression covers the nesting.
- ShardedTable key replacement/removal no longer invokes user-defined key `Drop` while a shard write lock is held. Replacement uses `get_mut` + `mem::replace`; removal uses `remove_entry`, releasing the lock before key destruction. A regression uses a key `Drop` that probes shard lock availability.
- **Status: source and test fixtures committed to `feature/runtime-s0` only.** No cargo compilation, tests, CI, LLVM assembly, native execution, sanitizer, or performance benchmark was run. This is not a claim of production safety or measured speedup.


## 2026-11-02 P0: typed SSA Phi and native LLVM predecessor provenance (SOURCE ONLY)

- Tagged MIR added typed Op::Phi at forward joins. Existing local assignment operators =, +=, -=, *= and /= now create new registers; nested lexical blocks preserve updates to preexisting bindings.
- If/else and exhaustive match now merge all live predecessor environments into i64/u64/bool or shallow Option/Result Phi values. Returning arms do not contribute edges, and single live predecessors do not require Phi.
- SSA verifier requires Phi at block start, exactly one live and type-compatible incoming register for every real predecessor, and no duplicate or missing predecessor entries.
- LLVM emits scalar and aggregate Phi. CRITICAL: checked arithmetic and tag guards split a MIR block into extra LLVM tagok labels, so the original bbN is not necessarily a legal Phi predecessor. Writer tracks the true terminal LLVM label of each MIR block and uses it for incoming Phi sources. Regression tests cover checked arithmetic in both if and match arms.
- HIR assignment now propagates LHS expected type to Some/None/Ok/Err constructor RHS; integer compound operators reject sum values. Added examples/tagged-native/phi-branches.cer.
- Tagged native ABI validates sum parameter tags at entry; compiler-generated same-image match dispatch reads those already validated tags without repeated range traps. A public or cross-image ABI requires separate validation and is not claimed.
- ShardedTable added per-shard clear that drops keys/values outside locks and isolates panicking destructors; atomic capacity claims are rolled back on unwind during hash insertion.
- Not implemented: loop backedges and loop Phi, general nested/user-defined ADTs, cross-image stable ABI, complete ownership and async Actor lowering.
- Entire change set is source-only: NO cargo check/test, CI, LLVM verification, native execution, sanitizer or benchmark has been run. Branch remains feature/runtime-s0, main untouched, no SQL/PG core dependency.


## 2026-11-02 continued P0 compiler integration: reproducible Phi and lazy bool expressions (SOURCE ONLY)

- Typed if/match Phi insertion is now sorted by the lexical local variable names rather than traversing a randomly seeded HashMap. Independent lowering/LLVM emission runs on the same .cer AST should allocate identical SSA register numbers and produce deterministic text. Added repeat-run source regressions for MIR and native LLVM IR; these were NOT run.
- Tagged MIR now lowers `&&` and `||` using an actual short-circuit CFG. RHS is reached only on the applicable boolean branch; a bool Phi merges the skip constant with the RHS value. Nested boolean expressions remain forward SSA, and an RHS Option/Result `?` may early-return without being evaluated on the skip edge. Added MIR + LLVM regression sources.
- Standalone function call expressions such as `f(3);` now execute without requiring a bound return value. Standalone `f()?;` propagates Option/Result failure and discards the success payload without escaping a lexical binding. Unsupported arbitrary expression statements remain explicit errors.
- Replaced an obsolete negative regression that expected integer `+=` to fail after assignments were implemented. It now tests a genuinely unsupported aggregate compound assignment, with a positive test for integer `+=`.
- `ShardedTable::insert` now releases its shard write lock before destroying a capacity-rejected user key, complementing existing replacement/removal and `clear` lock-safe destructors. A key whose Drop reenters its table is covered by source regression.
- Added `examples/tagged-native/short-circuit.cer` documenting boolean short-circuiting, standalone calls and Result propagation.
- Outstanding P0 compiler: loop backedge Phi/termination, complete generic ADT, ownership/drop, module ABI and real LLVM native validation. All changes stay on `feature/runtime-s0`, source-only with NO cargo, LLVM, CI, runtime or benchmark execution. PostgreSQL/SQL is not part of core.


## 2026-11-02 P0 compiler milestone: while-loop SSA backedges (SOURCE ONLY)

- Tagged MIR now lowers `while bool { ... }` to a preheader, typed loop-header Phi nodes for preexisting locals, a condition branch, body and exit block. Header Phi incoming values include the zero-iteration preheader state and any surviving body backedge. Early-returning bodies omit the backedge; body-local bindings never escape the loop.
- Loops carry i64/u64/bool and shallow Option/Result locals, preserve checked arithmetic and integrate boolean short-circuit (`&&`, `||`) and typed `?` propagation in the condition. Nested while loops are covered by source fixtures.
- Replaced the old forward-only tagged SSA verifier with whole-CFG reachability, fixed-point block dominance, complete register definition indexing, per-use dominance, and per-Phi predecessor-edge dominance. A later-numbered loop body may now legitimately supply an earlier loop-header Phi. Malformed/duplicate/missing Phi edges remain errors.
- Reworked `verify_payload_tags` into iterative must-tag dataflow. Proof facts are intersected across all incoming edges, including loop backedges; one iteration cannot confer a false `Some/Ok/Err` payload guarantee on subsequent iterations. Added a forged MIR regression where a loop carries Some first and None on its backedge yet attempts an unchecked Some extraction.
- LLVM writer defers resolution of Phi operands until ALL native LLVM block terminal labels have been emitted. This is required for backedge operands pointing to future blocks and for safety checks splitting a MIR block into tagok continuations. The completed Phi uses the real post-check LLVM predecessor, not a guessed bbN label.
- Added `examples/tagged-native/while-phi.cer`, nested loop tests, early-return and malformed-condition tests, and native LLVM loop Phi tests.
- Source-lowering profile does NOT yet include break/continue, general user-defined/nested ADTs, global ownership/drop inference or stable cross-image native ABI. The iterative SSA verifier is a correctness-first bootstrap and not yet optimized for very large functions.
- As agreed, this batch modified ONLY `feature/runtime-s0` and **did not execute any compilation, cargo test, LLVM verification, CI, native run or benchmark**. New code and tests remain unverified source; this is not an acceptance report.


## 2026-11-02: explicit break/continue through scalar and tagged compiler pipelines (SOURCE ONLY)

- The .cer parser now recognizes semicolon-terminated `break;` and `continue;` as distinct Statement variants. HIR tracks lexical `loop_depth` and rejects either keyword outside a while loop as LoopControlOutsideLoop.
- Tagged MIR tracks a stack of LoopFrame contexts. A `continue` emits Jump to the INNERMOST loop header and contributes its register environment as an additional backedge Phi input. A `break` emits Jump to the INNERMOST loop exit and contributes its environment to that exit's typed Phi, alongside the loop condition's normal false edge. No body-local binding escapes the enclosing loop.
- Nested while loops maintain independent targets and typed environments; early returns do not produce fictitious backedges. Multi-continue and break/zero-iteration exit Phi regressions were committed.
- LLVM's existing delayed Phi incoming-label patching supports break/continue jumps whose checked integer arithmetic split native blocks into trap and continuation tails; new IR fixtures exercise real predecessor labels.
- Legacy scalar MIR has a matching innermost-loop target stack and Jump semantics. Native Actor source generation emits break/continue under a lexical loop depth guard and retains its existing per-loop step budget.
- Project linking, generic monomorphization, native async Actor source rewriting, continuation fingerprints, effects and ownership traversals were updated for the new AST variants. Native async continuation MIR still rejects unsupported loop control rather than silently translating it.
- Added `examples/tagged-native/break-continue.cer`.
- IMPORTANT LIMITS: Source and regression fixtures only. No Cargo compilation/tests, LLVM native verification, sanitizer, CI or benchmarks run. Loop-control semantics and all cross-module backends remain unverified; ownership path sensitivity, Actor scheduling, all generic ADTs and stable cross-image native ABI remain pending.


### 2026-11-02 final source-only loop-control hardening

- New keywords `break` and `continue` are reserved by the parser's identifier consumer, including local and function binding names, not merely recognized in statement position.
- Native Actor generator has explicit source regressions confirming generated inner-loop break/continue while keeping the existing per-loop execution-step budget. Scalar and tagged MIR regression sources cover nested loops, multiple early continues, break-exit Phi, and invalid loop control outside any while.
- No tests, native LLVM verification, Cargo compilation, runtime execution, CI, memory sanitizer, or benchmark were run; all status entries are implementation-source claims only.


## 2026-11-02 P0 ownership: live CFG joins, local borrow roots, cyclic move analysis (SOURCE ONLY)

- `ucellc-ownership` now stops scanning unreachable code following `return/break/continue`. `if` and `match` join ONLY normally live branches; a terminated move no longer contaminates unrelated paths. Existing lexical locals are preserved at block exits but inner declarations cannot escape. Moving a value and reinitializing it before a subsequent read is represented as a real reinitialization, not an irreversible false move flag.
- `LoopExits` collects `break` exit states and `continue` backedge states per innermost loop. The loop checker uses conservative monotone header/exit state joins and fixed-point re-analysis, catching a value moved on one iteration and used again on the next. Iteration work is bounded; insufficient convergence reports `OwnershipLoopAnalysisLimit` rather than granting safety.
- Added a SHARED per-function `fuel` budget to prevent malicious nesting from multiplying per-loop fixed-point scans exponentially. Exhaustion reports `OwnershipAnalysisLimit` and compilation through the existing CLI safety checks is rejected.
- Each borrow binding retains a conservative set of local source roots. Moving an owned root while referenced now reports `MoveWhileBorrowed`; overwriting it reports `AssignWhileBorrowed`. Aliases inherit roots; branch joins union possible roots. Outer bindings borrowing a shorter-lived local across ordinary block exit, break or continue report `EscapingLocalBorrow`.
- Constant false `&&` / true `||` skip ownership scanning of unreachable RHS moves. Primitive scalar binary computations now classify Copy in the AST approximation.
- Regressions committed for exiting/returning branches, nested break/continue moves, loop-carried reuse, full reinitializations, borrow alias chains, lexical expiry, borrow escape and total analysis budget; **tests were NOT run**.
- Confirmed `ucellc-cli::program` and `project_program` already call HIR, effects and ownership checks on the specialized linked AST; this analysis is connected to the front-end build paths.
- Added `docs/ownership-flow-p0.md` for transfer rules, known limits and future typed-MIR work.
- IMPORTANT: This remains a conservative AST checker, NOT a fully sound, field-sensitive/nonlexical Rust-style borrow checker. Full typed ownership regions, recursive reference provenance, native FFI alias safety and Send/Sync proof still remain. No Cargo, LLVM validation, native execution, CI or benchmark performed. Only `feature/runtime-s0` updated, no SQL or Postgres core dependency introduced.


## 2026-11-03 ongoing P0/P1/P4: conservative borrow roots and atomic Actor batch ingress (SOURCE ONLY)

- Ownership checker added lexical-root validation for address-of expressions: borrowing arbitrary call results, temporaries or the versioned Actor state directly is rejected until typed MIR can materialize an owned temporary/borrow region. New diagnostics include `BorrowTemporary`, `BorrowUnknownRoot` and `BorrowActorState`. This remains a conservative AST approximation, NOT a sound borrow checker.
- Copy classification now recursively recognizes `Option<T>` and `Result<T,E>` only when **all** payload types are Copy; containers with String or any Owned payload remain move-only. Source regressions cover both cases.
- `ucell-runtime::ActorRef::try_send_batch(Vec<M>)` implements bounded, all-or-nothing FIFO enqueue under a single mailbox lock and at most one scheduler wake token. `SendBatchError<M>` returns the original Vec on full/closed/stopped failure without payload copies. Empty batches succeed. `available_capacity` returns non-reserving headroom and reports zero after close/shutdown.
- `ucell-mailbox::TaggedMailbox::try_send_batch(Vec<(Tag,M)>)` admits indexed batches atomically, preserving global and per-tag FIFO. Preflights both queue capacity and the entire u64 sequence-number range before mutating either index. Failed batches preserve queue state and return all original tagged messages; `available_capacity` exposes non-reserving headroom.
- Added source regressions for FIFO ordering, capacity overflow, sequential sequence exhaustion, shutdown, native destructor reentrancy on rejected batches and retry ownership. Added `docs/actor-batch-backpressure.md`.
- NO compilation, unit tests, native execution, LLVM validation, fuzzing, CI or benchmarks were performed this turn. This work is not performance-measured or production-validated. All commits remain in `feature/runtime-s0` only; `main` and SQL/PG core untouched.


## 2026-11-03 compiler ownership output kinds and selective mailbox intrusive indexes (SOURCE ONLY)

- `ucellc-ownership` now builds a local map of explicitly declared function output kinds after front-end specialization. Calls to known `i64/u64/bool` or shallow fully-Copy `Option/Result` returning functions are Copy; calls returning `String` or a tagged value containing any Owned payload remain move-only. Unrecognized/external/native calls continue to be assumed Owned. Actor handlers receive their own local return-kind map without changing the compiler's existing HIR/effects checking.
- This fixes false `UseAfterMove` diagnostics on repeated reads of results returned from user-defined scalar functions. Source regression tests cover scalar, Copy sum and Owned sum returns; NOT executed.
- `ucell-mailbox` now has one intrusive global FIFO plus one intrusive per-tag FIFO indexed through the SAME message nodes. Each node stores global and tag previous/next sequence links. A compact `TagList` stores only first/last/length, replacing per-tag separately allocated `VecDeque<u64>` indexes. Both global and selective remove operations are expected O(1) and do not duplicate payloads.
- The indexed queue preserves atomic capacity and full u64 sequence-range checks for batch sends. Closed tags are removed from the tag map when empty; reinsertion starts a fresh list with correct FIFO ordering.
- `close`, single tagged send and atomic tagged batch send publish Condvar notifications AFTER releasing the queue lock, reducing wakeup contention without breaking the ordinary predicate-check-under-mutex protocol.
- Added source-only regressions for alternating tag/global removal, empty/reinserted tag lists, waiting selective receivers after batch and close, and a deterministic 6,000-operation reference model of mixed queue traffic.
- Future needs: actual native compile/test, Miri/sanitizer, multi-producer race tests, benchmark memory/throughput/latency against previous per-tag VecDeque design, actor I/O integration, typed MIR ownership and hot-code ABI.
- Only `feature/runtime-s0` changed. NO compilation, unit test execution, LLVM verification, CI or benchmark has been performed, and this is NOT a proven throughput improvement or production-ready native runtime.


## 2026-11-03 P1/P2: indexed multi-tag receive, local handoff, graceful Actor quiescence (SOURCE ONLY)

- `ucell-mailbox::TaggedMailbox` has `try_recv_select(&[Tag])`, `recv_select(&[Tag],Duration)`, and `try_recv_select_batch(&[Tag],max)`: inspect only per-tag queue heads and choose the minimum global sequence. Selection cost is O(number of candidate tags) rather than O(unmatched backlog). Duplicate tags do not alter order; unmatched messages retain their global and per-tag FIFO. Zero tags cannot block waiting for an impossible predicate.
- Added `close_and_take_pending()`: atomically close ingress and return all remaining pending tagged messages in global FIFO order, without executing message/user destructors under queue locks. Already consumed/in-flight messages are not recalled.
- Added `try_handoff_to(&destination)`: a same-process, same-type, all-or-nothing FIFO handoff across queues. Both queue mutexes are acquired by stable address order; target capacity, checked sequence range and HashMap reserve work are preflighted before moving any payload. On success source is closed, target retains its older queued messages followed by source pending messages; on failure source/target message state stays unchanged. This is NOT an end-to-end hot upgrade protocol.
- Scheduler worker wake handles switched from a contended Mutex<Vec<Thread>> to OnceLock<Vec<Thread>> initialized before Scheduler::new returns. Wakeups now read immutable handles without a separate lock. Queue cleanup during shutdown catches panicking native Runnable/keepalive Drop and attempts cleanup of all remaining jobs, including nested payload panics.
- `VersionedCell::dispatch`, `dispatch_optimistic` and `migrate` now isolate a second panic when disposing a first guest panic payload; they return HandlerPanicked or MigrationPanicked without advancing the Actor revision or publishing a partially migrated state. Native abort, segmentation faults and FFI UB remain beyond unwind isolation.
- `ActorRef::close_after_drain()` stops admission but lets already admitted messages execute. It transitions to closed with a single ExplicitClose notification after the final handler finishes. `ActorStatus::drain_requested` exposes the pending graceful shutdown; `available_capacity` reports zero during draining. Immediate close() and Runtime shutdown may override the drain and drop queued messages, with exit delivery still fenced by the final handler/destructor barrier. HandlerStopped/Panicked retains its own terminal reason.
- `SupervisedRef<M>` now exposes stable-address `try_send_batch`, non-reserving `available_capacity`, and `close_after_drain`. It clones the ActorRef before calling user-visible close callbacks rather than holding the supervisor address lock. Administrative ExplicitClose does not automatically restart a Permanent/Transient child.
- Regressions committed but NOT EXECUTED: multi-tag receive fairness and waiting/close, reference-model selective FIFO, copy-free native message handoff, opposite-direction lock ordering, full/closed/overflow rejection, scheduler shutdown panicking Drop, serialized/optimistic Handler panic payloads, converter panic, graceful backlog drain/override, supervisor permanent policy.
- All modifications remain in `feature/runtime-s0`. No Cargo/LLVM compilation, tests, sanitizers, race/fuzz execution, CI or benchmarks were run. This remains source-only and is not a production hot-upgrade or measured performance claim.


## 2026-11-03 P1 rolling-restart supervisor source milestone (NOT EXECUTED)

- Added `Supervisor::request_rolling_restart()`: explicit manual all-child replacement, even for Temporary restart policy, using `Child::close_after_drain()` rather than fault-restart's queue-dropping `close()`. It preflights restart budget and rejects overlapping requests with `SupervisorError::RestartPending`.
- Reuses the existing restart batch barrier: do not publish ANY new stable ActorRef until EVERY old affected Actor has reached quiescence. The normal `poll()` management loop completes factory replacement and charges restart intensity when publishing.
- Source regressions test a blocked Handler with queued backlog, admission rejection while draining, manual restart of Temporary child, budget rejection without closing an existing Actor, overlapping restart request rejection, empty-group no-op and a TWO-child group in which one completed child must not publish while its sibling is still running.
- `docs/actor-batch-backpressure.md` now distinguishes graceful local factory restart from true CodeImage/versioned state and multi-node upgrade transactions. Factory panics, publication failures and in-flight external side effects still require release-level coordination.
- No compile, tests, CI, LLVM verifier, sanitizers, runtime execution or performance benchmarks have been run. Source committed to the existing `feature/runtime-s0` branch; no SQL/PG core dependency and no main-branch changes.


## 2026-11-03 P1: true sequential rolling restarts (SOURCE ONLY)

- Retained the existing `Supervisor::request_rolling_restart()` API for all-child coordinated quiescence before any stable address publication.
- Added `Supervisor::request_sequential_restart()` and `sequential_restart_pending()`. Whole-tree budget is checked first, then only ONE child at a time is drained, replaced and published by `poll()`; siblings remain available until their own turn. Manual restart deliberately includes Temporary policy.
- Supervisor tracks `rolling_remaining` and `rolling_active`, rejects overlapping manual/fault restart batches, cancels the remaining plan on terminal factory/spawn failure and clears rollout state on shutdown.
- Regressions added (not run): two-child sequential progress while the first handler blocks, unaffected sibling still accepting sends, zero downtime for unselected sibling, and budget failure without any closure.
- As with the group barrier, this is an Actor factory restart—not native code-image replacement, state migration, health-gated atomic hot upgrade or distributed transaction.
- Source-only on `feature/runtime-s0`. No compilation, unit tests, LLVM verifier, CI, sanitizers or benchmarks.


## 2026-11-03 P1/P2: selected sequential rolling restarts and CAS-bound migration receipts (SOURCE ONLY)

- Supervisor supports `request_sequential_restart_children(&[usize])`: caller-specified ordered subset, with duplicate/out-of-range rejection before ANY child is closed, and full restart-budget preflight before draining. New registrations are rejected while either manual/group/fault batch is pending, preventing index drift during a rollout. Legacy `add` rejects with RuntimeError::Shutdown; checked `try_add` returns RestartPending.
- Added `SequentialRestartProgress` snapshot via `sequential_restart_progress()`: total requested, successfully published children, active child index, remaining count and whether the active child is still awaiting quiescence. It is not proof of code-image health or cross-node rollout success.
- Selective receive `try_recv_any_batch`, `try_recv_tag_batch`, `try_recv_select_batch` now cap each call to `MAX_RECEIVE_BATCH=4096`, even if caller passes usize::MAX, bounding queue-lock occupancy and receive-turn allocations. More pending items remain for the next turn in FIFO order. Added >8K message source tests of partial batch draining.
- Upgrade state batches gain `BatchMigrationReceipt`: an exact checkpoint collection created from the SAME snapshots used by the successful CAS commit. `migrate_additive_batch_checkpointed_bounded` (and default-64MiB convenience variant) returns it; `rollback(&[&VersionedCell])` calls the multi-Actor rollback with per-cell revision, identity, source-state and **exact target release ID** fencing under every Actor mutex. No Actor is restored if another one changed since migration. A receipt is one-use for successful rollback by revision fencing.
- Existing `migrate_additive_batch[_bounded]` retain their Result<usize> API, delegating internally to the checkpoint-producing path. Existing public `restore_batch_after_upgrade` signature is preserved; receipt rollback adds a stricter required-release check. Added receipt source tests: success, rejected different Actor order, intervening Actor turn, same target version with different Release ID, and memory-budget rejection without partial publication.
- Source-only changes on `feature/runtime-s0`; not compiled, not run, not LLVM-verified, not fuzzed, not benchmarked. This is NOT end-to-end atomic hot upgrade: external I/O, native handler lifecycle, CodeImage call routing and in-flight frames still require coordinated release fencing.


## 2026-11-03 P1/P2 safepoint milestone: gated rolling deployments + reversible Actor pause (SOURCE ONLY)

- Supervisor gained `request_sequential_restart_children_gated(&[usize])` for explicit operator approval between sequential child publications. Each successful replacement enters `awaiting_approval` instead of automatically draining the next child. `approve_next_sequential_step()` checks ALL already published replacement children are still healthy (alive/ingress open), not only the latest. `cancel_sequential_remaining()` stops further replacement without undoing already published Actors or external side effects. Gated `wait_and_poll()` returns immediately while awaiting approval, rather than waiting on an unrelated Actor exit channel.
- `ucell-mailbox::TaggedMailbox::try_recv_select_batch` now merges selected per-tag FIFO heads with a min-heap and deduplicates requested tags, reducing batch selection from O(messages * tags) rescan to O(unique tags + messages * log(unique tags)), subject to existing `MAX_RECEIVE_BATCH=4096`. Regression source compares global FIFO against the reference model including duplicates, absent tags and one-tag/zero-tag selections.
- `ucell-upgrade::BatchMigrationReceipt::verify_published` checks that the exact migrated Actor collection is still at the target version/Release ID and expected revisions, under consistently ordered cell locks. It is observational, not a reservation; gateway ingress must remain frozen until release activation.
- `ucell-runtime` now offers REVERSIBLE cooperative Actor quiescence via `request_pause_after_drain()->Result<ActorPause<M>,PauseError>`. Admission is frozen immediately; admitted messages continue executing. `ActorPause` is exclusive and epoch-bound, with `is_quiescent()` and consuming `resume(self)`. Dropped pause tokens fail closed (no implicit reopen), terminal Actor close/panic/runtime shutdown overrides pause. `ActorStatus` distinguishes pause request from terminal close.
- Fixed a scheduler race: the last Handler turn captures its paused/scheduled decision inside ONE mailbox critical section and returns using that captured state; a concurrent resume and new ready token cannot make the retiring task execute an extra handler turn.
- `ucell-upgrade` now depends on `ucell-runtime` and exposes `migrate_additive_paused_batch[_bounded]`: before changing ANY state, require unique Actor pause tokens that all report quiescent; then reuse exact multi-cell CAS and bounded-memory preparation. The caller still owns the Actor-to-cell mapping and must separately fence async/FFI callbacks and activate verified native CodeImages.
- Added `docs/HOT-UPGRADE-SAFEPOINT.md` with host sequencing, fail-closed recovery and explicit limits. Source-only regressions include pause/resume, quiescence with pending messages, stopped handler, lost token, single-handler scheduling, paused migration success/rejection and multi-step gate cancellation.
- IMPORTANT: These are implementation **sources**, not an accepted end-to-end hot-upgrade transaction. Signed bundle admission, image call-route publication, async I/O/FFI side-effect fencing and multi-node coordination remain separate. No compilation, tests, LLVM verifier, CI, sanitizers or benchmarks were run; `main` remains untouched and SQL/PG is not in the runtime core.


## 2026-11-03 P2: coordinated live release, pinned handler routing and rollback (SOURCE ONLY)

- `ucell-runtime` gained `ActorPauseBatch<M>::acquire`, `all_quiescent`, `pauses`, `resume_all` and `cancel`. Duplicate Actor targets are rejected before any pause. Partial acquisition failure reopens successfully acquired peers; interrupted recovery reports the number actually reopened rather than silently succeeding. `resume_all` returns the remaining token group on incomplete quiescence or partial resume, preserving fail-closed recovery.
- `ucell-upgrade::PausedReleaseSession<M>` holds pause tokens and matching VersionedCells throughout process-local migration and CodeRegistry publication. It requires a preflighted/pinned coordinator image, rejects duplicate state cells and batches over 1,024 BEFORE freezing ingress, performs bounded all-cell additive state migration, verifies the receipt and activates the target via CAS on the registry publication epoch. Failed activation attempts full state rollback and keeps Actors frozen if rollback conflicts.
- `PausedReleaseSession::finish_healthy_with_routes` is the public healthy path: it requires all paused Actors' Handler routes to point to the exact active CodeImage. `rollback_unhealthy` restores old Actor states/default release while still frozen. Both return `ActorPauseBatch` WITHOUT automatically resuming Actor execution; a previously existing FnMut/native Handler is not magically replaced by changing the CodeRegistry default.
- `ucell-upgrade::VersionedActorRoute<M>` is a pinned, hot-rebindable native Handler shim. Each message snapshots an `Arc<HandlerVersion>` under a short route lock, then executes its mutable callback while holding the associated CodeImage pin; no route lock is held across guest handler execution. `rebind` requires a quiescent pause token, exact previous Release ID and exact target Release ID, and returns a `HandlerRebindReceipt` retaining the OLD Handler and image for rollback. This is the actual source-level callback route switch, but native ABI admission is still an external Host responsibility.
- HandlerVersion drops the guest Handler FIRST, then its native CodeImage pin, isolating panicking user/FFI destructors. `CodeRegistry::reclaim` and `retire_if_unpinned` isolate panicking native unload hooks and continue releasing unrelated images; the UpgradeCoordinator also isolates rejected/staged/retired native-image Drop paths.
- `verify_paused_routes` and `PausedReleaseSession::verify_handler_routes` validate the entire paused Actor group against the SAME active-image Arc, with a final registry publication epoch check. A stale Handler prevents healthy commit or release of the group. The host must still serialize independent CodeRegistry publishers through the final `ActorPauseBatch::resume_all`.
- Crucial identity repair: ActorId slot/generation is ONLY unique within a Runtime. Pause tokens verify their actual mailbox Arc via `belongs_to`, duplicate sets compare underlying mailbox identities, native Handler receipts retain a concrete ActorRef and require it on rollback. An otherwise identical ActorId from another Runtime cannot authorize rebinding. Added source regression covering two independent runtimes with colliding ActorIds and a successful full-state/handler cutover.
- Integration source tests (NOT EXECUTED): healthy state+registry+native route publish and recovery; unhealthy rollback of all three; wrong-epoch ABA conflict; unfinished Handler; post-migration external state writer; stale and wrong target Release IDs; group mixed-route refusal; handler destructor ordering; native keepalive panics; cross-Runtime identity; duplicate preflight and pinned old CodeImage reclamation.
- Source-only status. NO Cargo compilation, unit tests, native execution, LLVM verification, sanitizer, CI or benchmark performed. This is still NOT an all-lock atomic, cross-node, async/FFI-safe or side-effect-reversible release manager. Detailed sequence and limitations: `docs/HOT-UPGRADE-SAFEPOINT.md`. All code remains in `feature/runtime-s0`; `main` and SQL/PG core unchanged.


## 2026-11-03 P1/P2: Actor native async leases and all-work safepoints (SOURCE ONLY)

- `ucell-runtime::ActorRef::try_begin_external_work` now records bounded external async work (limit `MAX_ACTOR_EXTERNAL_WORK=65536`) while holding the SAME mailbox lock as pause admission and terminal close. New work is rejected after pause/drain/close/shutdown; `ActorWorkGuard` is single-owner and removes its registration only after external completion. `ActorStatus::external_work`, `ActorRef::is_paused` and `ActorPause::is_quiescent` now account for this work, not just queued/running messages.
- Terminal Actor exit delivery and Supervisor replacement are delayed until all registered external async/FFI work guards are dropped, preventing old Actor generations from being considered completely dead while native callbacks are outstanding. The final guard can safely publish the one-shot exit event outside the inbox mutex.
- `ucell-upgrade::VersionedActorRoute::try_begin_native_work` adds a `NativeWorkLease<M>`: an Actor work guard paired with a pinned `Arc<HandlerVersion<M>>` for the exact originating CodeImage. This is lifecycle accounting, NOT a native reactor. Lease cleanup callbacks run at actual completion/Drop (multiple hooks supported) in registration order, outside mailbox/route locks, before release of the old HandlerVersion pin, with the Actor counter released LAST. Panicking cleanup hooks do not strand later hooks or the safepoint.
- Added source-only race fixtures for external admission versus pause, native completion on a separate OS thread, cleanup panic, ordered multi-hook cleanup, continued CodeImage pinning across registry activation, delayed terminal exit, and end-to-end Actor state/Handler migration refusing to proceed until old native work finishes.
- `UpgradeCoordinator::verify_rollback_publication` provides an early exact-target version + publication-epoch gate before receipt state rollback. This prevents an ALREADY superseded registry release from triggering an incompatible state restore; it is NOT an exclusive writer lock and a publisher that races after preflight can still cause a fail-closed partial rollback. A source regression covers supersession before rollback.
- Updated `docs/HOT-UPGRADE-SAFEPOINT.md` with explicit async lease ownership, cleanup timing, cancellation requirements and remaining callback/side-effect hazards.
- NO Cargo compilation, unit test execution, LLVM/native verification, CI, sanitizer, race/fuzz tool or benchmark was run. Committed only to `feature/runtime-s0`; `main` is unchanged, and PostgreSQL/SQL is not a language runtime dependency.


## 2026-11-03 P2: process-local exclusive publication ownership (SOURCE ONLY)

- `ucell-code-lifetime::CodeRegistry` added a process-local `PublicationPermit<'_>`: an exclusive, non-cloneable writer guard independent from the registry's image-map mutex. All public image-changing paths `activate`, `activate_if_active`, and `activate_if_snapshot` return `RegistryError::PublicationBusy` rather than overwrite while another release holds the permit. Read-only snapshots, image pins and native async callbacks remain available.
- `UpgradeCoordinator` added `acquire_publication`, `verify_preflight_publication`, `activate_permitted`, and `commit_permitted` for an owner to publish or restore using the SAME permit without recursively locking it. Foreign-registry permits are rejected. An additional preflight baseline version+epoch validation runs AFTER acquiring the writer and BEFORE pausing Actors, closing the stale-preflight/ABA admission window.
- `PausedReleaseSession::begin` obtains the permit before issuing its `ActorPauseBatch`; competing releases fail before freezing any new Actor. `migrate_and_activate` and health/rollback finalization are permit-bound. `PublishedActorBatch` now transports the original permit together with the final pause tokens, guaranteeing the CodeRegistry writer remains owned until `resume_all` completes. On interrupted resume, the remaining pause tokens AND permit are returned to the operator. Dropping unfinished permits leaves Actors frozen (fail closed) rather than reopening mixed-release ingress.
- Updated existing intentionally-racy tests: a foreign `registry.activate` must now return PublicationBusy while any release session/final pause group owns the writer; rollback succeeds under its own permit, and a second coordinator fails before pausing unrelated Actors. Added stale preflight epoch test, same-code-image ABA test, cross-thread competing writers, final healthy-resume protection, and fail-closed dropped-group source tests.
- Explicit limits: this is a process-local writer fence for **CodeRegistry publication**, not a global lock on direct VersionedCell writes, external I/O, raw FFI pointers, arbitrary bypassing native callbacks or multiple independent CodeRegistry instances. Native ABI verification, callback safety and distributed release remain unimplemented acceptance gates.
- No compilation, unit-test execution, LLVM, sanitizers, CI or performance benchmarks were run. Only `feature/runtime-s0` was changed; `main` and SQL/PG core remain untouched.


## 2026-11-03 P2: rejected CodeImage teardown panic containment (SOURCE ONLY)

- On the sole development branch `feature/runtime-s0`, changed `ucell-code-lifetime::CodeRegistry::stage` so native keepalive destructors from rejected images are isolated with the same nested-panic-safe cleanup policy already used for retired CodeImages. A duplicate-version or full-capacity staging error now returns its original `RegistryError` even if native image teardown panics.
- Added source-only regression for both duplicate staging and capacity-exhausted staging using a panic-on-drop native resource. The test asserts the destructor was invoked, the registry active ticket was preserved, and no rejected image was inserted.
- `try_stage` and `try_stage_pinned` continue returning rejected images to their callers. Those callers retain the responsibility for isolating untrusted native teardown when dropping rejected objects.
- No compilation, unit tests, CI, LLVM verification, native execution, sanitizers or benchmarks were executed. This is source-only; native resource destructors that abort the process rather than unwind remain outside Rust panic containment. No SQL/PostgreSQL core dependencies introduced; `main` untouched.


## 2026-11-03 P0: callable argument binding parser hardening (SOURCE ONLY)

- Continued on the sole development branch `feature/runtime-s0`; `main` untouched, and no SQL/PostgreSQL work.
- The `.cer` parser now rejects duplicate parameter names in ordinary functions, Actor constructors and Actor handlers at their declaration boundary, before entering HIR/native lowering. Previously repeated declarations could create ambiguous parameter bindings when downstream symbol tables indexed names.
- Added a 256-parameter upper bound to every callable parameter list, with a parser diagnostic rather than unbounded accumulation. The 256-argument profile is a provisional compiler resource limit; it is not evidence that native or Actor ABI codegen supports every size up to the cap.
- Source-only positive and negative regression tests cover duplicate ordinary function parameters, duplicate Actor constructor/handler parameters, a valid distinct pair, and the 256-versus-257 boundary.
- No compilation, unit tests, LLVM verifier, native execution, CI, fuzzing, sanitizers or performance benchmarks executed. This milestone is not an acceptance signoff. Continue with comprehensive typed MIR/LLVM, safe type resolution and eventual actual compiler/test gates.


## 2026-11-03 P0: bounded recursive generic type parsing (SOURCE ONLY)

- On the existing `feature/runtime-s0` branch, `ucellc-parser::ty` now uses a depth-bounded recursive implementation. It rejects type syntax requiring 32 or more nested generic wrappers around a terminal scalar (`MAX_TYPE_DEPTH=32` counting the terminal leaf) before arbitrary recursion can exhaust the compiler stack.
- Generic type applications now explicitly reject an empty argument list and reject more than 32 arguments at each nesting level, limiting AST expansion at each recursive node. These are resource-safety parser limits, **not** a claim the type checker or LLVM backends accept every syntactically valid generic type.
- Added source-only positive/negative boundary tests for 31 vs. 32 nested wrapper levels, 32 vs. 33 generic arguments, empty type arguments, function return types and Actor state fields.
- This does not yet bound all parser expressions or statements, and it does not implement aggregate/trait lowering. Subsequent work must extend resource ceilings to expression depth, AST node counts and total source limits without altering correct supported program semantics.
- NO Cargo compilation, tests, LLVM verification, native execution, fuzzing, CI or benchmarks were performed, consistent with the existing source-first instruction. `main` untouched; no SQL/PostgreSQL dependencies introduced.


## 2026-11-03 P0: duplicate top-level symbol rejection (SOURCE ONLY)

- The `.cer` parser now detects duplicate top-level declarations across ordinary functions and Actors, including function/function, Actor/Actor, and function/Actor collisions in both orders. Name-based downstream symbol tables cannot silently overwrite a declaration with the same module-level name.
- Added a positive multiple-unique-item test and four negative duplicate-symbol cases. This does not introduce function overloads or establish intermodule symbol compatibility; the project linker continues to own imported symbol resolution.
- Source-only change on `feature/runtime-s0`. No builds, tests, CI, LLVM execution, sanitizers or benchmarks executed. `main` unchanged, SQL not reintroduced.


## 2026-11-03 P0: tagged MIR symbol ABI validation (SOURCE ONLY)

- In `ucellc-mir::tagged::verify`, require each `FunctionMir` definition to match the corresponding function name and exact `Signature` registered in the passed symbol table before SSA/tag proofs. Previously the verifier could accept a self-definition with an absent, stale or incompatible symbol-table ABI, even though direct call checks consulted that table.
- Added positive regression for an exact function signature, and negative cases for a missing self symbol, mismatched parameter type and mismatched return type. This closes a verifier boundary for future standalone MIR optimization/linking passes; it does not establish a stable external C/FFI ABI.
- Only `feature/runtime-s0` modified; `main` untouched, no PostgreSQL/SQL core changes. No compilation, EUnit/Cargo tests, LLVM verifier, native execution, CI, fuzzing, sanitizers or benchmarks were executed. Test source is committed but unexecuted.


## 2026-11-03 P0: bounded tagged MIR instruction validation (SOURCE ONLY)

- The public `ucellc-mir::tagged::verify` now rejects more than 65,536 total MIR operations across all basic blocks before SSA dominance construction and iterative tagged payload analysis. This is an explicit per-function resource budget in addition to existing 4,096-block and 16,384-register limits.
- Instruction counting uses `checked_add` and rejects arithmetic overflow; malformed or externally transformed MIR cannot force the verifier to process unbounded repeated operations merely by reusing previously defined register references.
- Added an unexecuted negative test containing 65,537 duplicate-destination boolean constants. It checks that the instruction-budget diagnostic occurs before the later SSA duplicate-definition check. The bound is provisional and should be benchmarked under realistic compiler workloads at final acceptance.
- Source only on `feature/runtime-s0`; `main` unchanged. No Cargo compilation, tests, LLVM verifier, native execution, fuzzing, sanitizers, CI or benchmarks executed. SQL/PostgreSQL not introduced.


## 2026-11-03 P0: all-edge tagged Phi variant proof (SOURCE ONLY)

- Extended `ucellc-mir::tagged::verify_payload_tags` to propagate a verified Option/Result variant tag through a **sum-valued SSA Phi** only when each predecessor edge explicitly proves the same tag of that edge's incoming source register. This is an edge-sensitive must-analysis, not a guess based on the last predecessor or the Phi result type.
- The proof participates in the existing iterative CFG fixed-point pass so cyclic backedges cannot inherit an unchecked tag based solely on the first iteration. The final payload-extraction verification uses the same all-edge proof.
- Added a source-only MIR regression with two branches constructing `Some(i64)`, a sum Phi at their join, and a direct `Some` payload extraction; this is now provable without an extra IsTag branch. Changing either predecessor construction to `None` makes the proof fail closed.
- This improves MIR verifier/optimization compatibility; ordinary source lowering does not yet optimize away all redundant tag checks. No new public cross-release ABI or native FFI support is implied.
- Single branch `feature/runtime-s0`; `main` unchanged; SQL/PostgreSQL not introduced. Source and regression were committed without compiling, executing tests, invoking LLVM verifier, running CI, fuzzing, sanitizers or benchmarks.
