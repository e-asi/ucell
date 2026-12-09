# Cel 正式命名、工程组织与编译产物统一实施规范（最终版）

> 第 05 份专项执行文档 · v2.0 最终命名方案 · 2026-11-30
>
> 替代此前《Ucel 正式命名、工程组织与编译产物统一实施规范》。本版以 Cel / `cel` 为唯一目标公开命名；UCell / `ucell` 是原工程命名，Ucel / `ucel` 是此前讨论过的中间候选，不再作为新的输出或品牌。
>
> 基准仓库：`e-asi/ucell`；基准分支：`opt/actor-runtime-performance-20261129`；已审查提交：`3e011c82a48a25371bbf4c1aa2b506b5876588c1`。
>
> 本文用于指导后续实际修改，不表示已经重命名仓库、修改代码或完成验收。开始实施时重新确认分支 HEAD，并对照最新源码调整路径。

## 0. 决策摘要

本次统一的是语言品牌、命令入口、工程目录、文件格式及编译/加载契约，而不是为仿生概念重新发明底层计算机术语，也不是单纯批量替换字符串。

| 项目 | 最终决定 |
| --- | --- |
| 语言品牌 | **Cel**（读作 Cell，/sel/，塞尔）；中文名：细胞单元；原设计理念来自 Unit Cell |
| 主命令 | `cel` / `cel.exe`，集成编译器、VM、构建、打包及调试 |
| 虚拟机 | Cel VM |
| 节点发现服务 | `cel-noded`（独立辅助服务，不是第二个编译器） |
| 源码 | `.cer`，保持不变 |
| 编译模块 | `.ccm` |
| 跨项目应用加载包 | `.cpl`，Cell Release Load |
| 可执行脚本包 | `.cps` |
| 签名发布及热更新包 | `.cpr`，Cell Release Package |
| 原生可执行程序 | Windows PE `.exe`；Linux ELF，通常无扩展名 |
| 项目配置 | `cel.config` |
| 依赖锁 | `cel.lock` |
| 轻量构建文件 | `uMakefile`（沿用现有可选构建文件及兼容机制，本次不另改名） |
| 默认编译目录 | **`cbin/`（Cell Binary）**，替代 `ebin/`，不采用 `ubin/` |
| Git 依赖目录 | `_build/deps/<依赖名>/` |
| 最终交付目录 | `dist/` |
| 头文件 | 不引入语言头文件机制，不创建默认 `include/` 目录 |
| 独立编译器程序 | 不再对外分发 `ucellc`，也不新增独立 `celc`；内部编译器库保留，调试命令并入 `cel` |

**已确定的原则**：`.cpl`、`.cps`、`.cpr` 是不同用途的包，不合并为一个可任意切换信任等级的入口。所有 Cel 自有源码/编译产物后缀均为三个英文字母；配置、锁文件及 OS 标准文件后缀不受该规则约束。

**实施建议而非已实现事实**：真正编译后的 `.ccm`、无源码跨项目 `.cpl`、明确的 `release`/`load`/`verify` 命令契约、资源访问与版本化加载需要进一步开发。本文中的新增命令和配置示例描述目标行为，不能当作当前版本命令直接执行。

---

## 1. 生物学设计理念与术语边界

Cel 是原 Unit Cell（细胞单元）理念的简洁命名，读作英文 Cell。独立细胞通过组合形成有功能的器官，器官组成完整身体，身体在 VM 提供的运行环境中工作。Cel 是项目品牌，不是 Common Expression Language 的简称，也不意味着与其语法或运行时兼容。

| 概念 | 定义 | 技术映射 |
| --- | --- | --- |
| Cell（细胞） | 独立状态、行为、生命周期的运行单元 | Actor / 轻量运行单元 |
| Organ（器官） | 具有明确职责、可组合的代码模块 | Module、公开接口、服务定义 |
| Body（身体） | 由模块、服务、资源与依赖构成的完整应用 | Application / 应用包及运行实例 |
| VM | 为运行单元提供执行、调度、内存、消息与版本管理 | Cel VM |
| Evolution（进化） | 保持必要身份和状态的在线行为演进 | Hot upgrade / code change |

Body 是完整应用的逻辑概念，不新增 `.body` 后缀或强制 `body` 关键字。Cell、Organ、Body 描述软件架构层次，而不是要求每种概念都对应一种语法或磁盘文件。

不要求将现有 `.cer` 语法中的 `actor`、`module`、`ActorRef` 全部改成生物学名称。它们是否成为语言关键字应由单独的语言兼容性提案决定，不能混入本次命名整改。调度器、JIT、MIR、ABI、FFI、TCP 等标准术语继续使用。保留无传统追踪式 GC、所有权、Actor 隔离和单文件应用打包的既定技术方向。

---

## 2. 文件类型与五种构建模式

统一五种 Cel 专属后缀：`.cer`、`.ccm`、`.cpl`、`.cps`、`.cpr`。其中 `.cer` 是输入，另外四种为专属构建产物；第五种构建模式为原生 AOT，沿用操作系统可执行文件格式。`compile`、`pack`、`escriptize`、`release`、`build` 是五种独立可用的构建命令，不要求按固定顺序逐一手工执行。各命令可自动准备所需依赖及中间产物。

### 2.1 产物定义及映射

| 文件 | 英文名称 | 当前对应 | 目标职责 | 生成命令 |
| --- | --- | --- | --- | --- |
| `.cer` | Cell Source | `.cer` | 编写程序、模块和服务 | 人工编辑 |
| `.ccm` | Compiled Cell Module | `.ucm` | 经过编译和验证的独立模块表示，支持增量构建及 VM 链接 | `cel compile` |
| `.cpl` | Cell Release Load | 普通 `.ucp` | 提供给其他项目直接加载、复用模块、类型、服务与资源的单文件库包 | `cel pack` |
| `.cps` | Cell Package Script | escriptize `.ucp` | 具有入口的 VM 可执行脚本应用包 | `cel escriptize` |
| `.cpr` | Cell Release Package | `.arb` | 签名发布、受信部署、版本迁移和生产热更新 | `cel release` |
| `.exe` / ELF | Native Executable | AOT 程序 | 目标平台原生机器码程序，不需要额外安装 Cel VM | `cel build` |

英文名称为项目约定，不要求扩展名严格等于英文名称的首字母。`.cpl` 的核心含义必须写明“跨项目无源码加载与复用”，不能在文档中仅称为普通可执行应用包。

### 2.2 运行及产物流程

```text
                       .cer 源码
                           |
                Parser / HIR / Typed MIR
                           |
                    所有权与优化分析
                    /                \
          VM 模块编译路径            LLVM AOT 路径
                 |                        |
           cbin/*.ccm                原生机器码与链接
              /  |  \                     |
          .cpl .cps .cpr*          dist/app.exe 或 app
            |    |    |                    |
            +----+----+               操作系统执行
                 |
               Cel VM

* .cpr 可按发布 profile 包含受管编译模块或原生目标产物及迁移元数据；
  不强制所有签名发布包都来自同一种编译路径。
```

原生扩展 `.dll`、`.so`（未来适用的平台可有 `.dylib`），链接中间件 `.o`/`.obj`、调试符号等沿用平台标准，不新增 Cel 自有扩展名。

### 2.3 三类包边界

| 能力 | `.cpl` | `.cps` | `.cpr` |
| --- | --- | --- | --- |
| 供其他项目编译期解析公开接口 | 核心 | 非核心 | 不作为通用依赖入口 |
| 加载后调用公开模块 | 核心 | 供自身运行 | 由发布契约控制 |
| 创建 Cell、启动服务 | 核心 | 支持 | 支持 |
| 无原始源码运行/链接 | 必须 | 必须 | 目标 profile 必须；迁移旧源码型发布须另行处理 |
| 命令行独立启动 | 非核心，可显式入口 | 核心，必须有入口 | 非核心 |
| 本地动态加载与兼容替换 | 支持，受策略约束 | 非核心 | 支持，经验证的发布入口 |
| 强制数字签名 | 否，可由本地信任策略额外要求 | 否 | 必须 |
| 发布计数器、防重放 | 非必需 | 非必需 | 必须 |
| 生产远程部署与授权热更新 | 不作为授权发布入口 | 禁止走发布入口 | 核心 |
| 可选原生代码 | 受信任并按平台选择 | 受信任并按平台选择 | 由签名覆盖并按目标及 ABI 检查 |

不同格式可复用公共的容器读写、资源存储和校验实现，但必须区分 magic、格式版本、解析器入口、运行权限和信任策略。不能通过改扩展名绕过签名验证。

---

## 3. 工程组织：沿用现有 rebar3 风格

### 3.1 `cel new game`

当前 `new` 仅生成项目配置与 `src/main.cer`、`src/math.cer`，新规范保持最小脚手架，不预创建空的构建目录。

```text
game/
├── cel.config
└── src/
    ├── main.cer
    └── math.cer
```

新项目不产生 `include/`。`.cer` 公共类型、函数和宏通过模块及导出机制复用。仓库自身供 Rust/C FFI 使用的 C ABI 头文件属于内部工具链，不应因语言不采用头文件而盲目删除。

### 3.2 `cel get-deps`

```text
game/
├── cel.config
├── cel.lock                    # 存在需要锁定的依赖时生成
├── src/
│   ├── main.cer
│   └── math.cer
└── _build/
    └── deps/
        ├── network/
        │   ├── cel.config
        │   └── src/
        └── pathfinder/
            ├── cel.config
            └── src/
```

- Git 依赖统一存放在根项目 `_build/deps/<name>/`；传递依赖共享同一解析图及锁文件。
- 本地路径依赖直接引用原项目路径，不复制、不修改其源文件。
- `.cpl` 依赖读取包的公开接口和模块，不强制解压源码；如需缓存，建议使用 `_build/deps/<name>/` 内的内容寻址包缓存，不能误认为源代码项目。
- 锁文件应记录实际解析的身份与版本；Git 使用精确 commit，包使用内容摘要及格式/接口版本。本地路径可记录可复现性限制与可选内容摘要。
- 当前实现仅支持 Git/Path；新增 Package 类型及严格锁定为待开发项。禁止随意扫描 `_build/deps` 中已不属于依赖图的历史目录。

### 3.3 `cel compile`

沿用当前扁平、项目范围内唯一模块名以及统一输出目录的机制。默认 `cbin/` 收集主项目及实际依赖图中需要的编译模块；不照搬 rebar3 的 `_build/default/lib/<app>/ebin/` 分层输出，不另设 `ubin/`。

```text
game/
├── cel.config
├── cel.lock
├── src/
│   ├── main.cer
│   └── math.cer
├── _build/
│   └── deps/
│       ├── network/
│       └── pathfinder/
└── cbin/
    ├── main.ccm
    ├── math.ccm
    ├── network.ccm
    └── pathfinder.ccm
```

模块名与文件名/声明一致，允许 `src/` 内按业务建立多级子目录，不能由目录名自动改变模块身份。重名模块应在明确可诊断的链接阶段拒绝。`.cpl` 内已编译模块可以直接引用或经验证后缓存至 `cbin/`；不应重新解析它的源码。示例中 `cbin/` 的依赖模块只是当前集中输出策略，不表示必须把所有依赖复制进每个应用包。

### 3.4 最终交付布局（执行全部相关命令后的示例）

```text
game/
├── cel.config
├── cel.lock
├── src/
│   ├── main.cer
│   ├── player/
│   │   ├── player.cer
│   │   └── player_data.cer
│   └── world/
│       └── world.cer
├── priv/                        # 可选：配置、静态文件、模板、图片等
├── native/                      # 可选：Rust NIF 工程
│   └── fast_math/
│       ├── Cargo.toml
│       └── src/lib.rs
├── test/                        # 可选：测试源码
├── _build/
│   └── deps/
│       ├── network/
│       └── pathfinder/
├── cbin/
│   ├── main.ccm
│   ├── player.ccm
│   ├── player_data.ccm
│   ├── world.ccm
│   ├── network.ccm
│   └── pathfinder.ccm
└── dist/
    ├── game.cpl
    ├── game.cps
    ├── game-v0.1.0-r1.cpr        # 示例：按版本和发布计数器命名
    ├── game.cmd                  # 可选 Windows .cps 启动包装器
    └── game.exe                  # Linux 构建时通常为 game
```

`priv/`、`native/`、`test/` 均为按需目录。完整资源打包和 `.cpl` 内 NIF 分发属于目标功能，不宣称当前 pack 已经实现。`dist/` 文件取决于执行的命令，并非 `compile` 一次产生所有文件。Windows/Linux 原生文件分别构建，跨平台模块包与平台专用 NIF 的可移植性也须区别。

### 3.5 项目配置（目标语法）

保持现有 Erlang Term 风格配置，不引入另一种必须学习的配置语言。

```erlang
%% cel.config
{app, game}.
{vsn, "0.1.0"}.
{entry, main}.
{src_dirs, ["src"]}.
{out_dir, "cbin"}.
{dist_dir, "dist"}.
{escript_name, "game"}.
{deps, [
    {network, {git, "https://example.org/network.git", {branch, "main"}}},
    {pathfinder, {git, "https://example.org/pathfinder.git", {tag, "v1.0.0"}}},
    {common, {path, "../common"}},
    {assets_service, {package, "../libs/assets_service.cpl"}}
]}.
{nifs, [
    {fast_math, "native/fast_math"}
]}.
```

以上 URL 为示例，不是实际仓库。`{package, ...}` 是待添加的目标配置。`uMakefile` 作为现有可选轻量构建文件继续使用，本版不新增 `cMakefile`；旧 `rebar.config`/`Emakefile` 兼容读取机制保留或经明确迁移策略处理；不得因为旧配置文件名兼容就试图编译 Erlang `.erl`/`.hrl`。`out_dir`、`dist_dir` 保持可配置，用户显式配置的旧 `ebin` 不应被静默删除；新项目默认只使用 `cbin`。

---

## 4. 命令与操作语义

### 4.1 统一主入口

| 目标命令 | 行为 | 默认输出 |
| --- | --- | --- |
| `cel new game` | 最小项目脚手架 | `game/cel.config`、`game/src/` |
| `cel get-deps [DIR]` | 解析及获取声明的依赖 | `_build/deps/`、`cel.lock` |
| `cel check [DIR/FILE]` | 静态及适用后端检查 | 诊断，不发布产物 |
| `cel compile [DIR]` | 自动准备依赖，增量编译模块 | `cbin/*.ccm` |
| `cel pack [DIR]` | 生成可被其他项目复用的应用加载包 | `dist/<app>.cpl` |
| `cel escriptize [DIR]` | 生成具有入口的脚本应用 | `dist/<name>.cps` |
| `cel release [DIR]` | 校验并签名发布包，不默认推送节点 | `dist/<app>-v<vsn>-r<counter>.cpr` |
| `cel build [DIR/FILE]` | LLVM AOT，针对指定 OS/架构链接 | `dist/<app>.exe` 或 `dist/<app>`（项目模式） |
| `cel run FILE` | 运行源码、脚本包，或显式入口的加载包 | 应用输出 |
| `cel load FILE.cpl` | 在指定持续存在的 VM/Shell 会话加载库包 | 已注册模块与服务定义 |
| `cel inspect FILE` | 只读检查头部、版本、导出、资源及签名信息 | 人类/JSON 输出 |
| `cel verify FILE.cpr` | 验证签名、目标、格式及指定信任策略 | 验证结果，不执行代码 |
| `cel upgrade FILE.cpr` | 针对指定运行节点或本地持续 VM 执行在线发布 | 事务状态与结果 |
| `cel shell` | 交互式执行、加载与管理 | 会话 |
| `cel emit-mir` / `cel emit-llvm` | 编译器诊断和 IR 导出 | 文本 IR |
| `cel test` / `cel doc` | 测试、文档工具 | 测试结果/API 文档 |

`release` 与 `upgrade` 分离是目标命令语义：现有 `upgrade_cli` 会在项目模式完成兼容检查、签名和发布计数器处理，实施时将生成 `.cpr` 的公共部分抽取复用，不创建另一套签名逻辑。若保留旧的“构建并推送”便捷命令，应明确授权和目标，默认不隐式发布。单次 `load` 进程退出后不会让模块在另一个进程中自动生效：应通过持续 Shell、嵌入 API 或有授权的目标 VM 会话完成加载。

### 4.2 使用示例（实施完成后的目标）

所有面向用户的入口（编译、运行、Shell、调试、打包、部署）都使用 `cel`。节点发现 `cel-noded` 是独立辅助服务，不是另一套编译器。直接运行单个 `.cer` 和原生 `build` 单文件模式仍可使用，不要求每个脚本创建完整项目。

```powershell
cel new game
cd game
cel get-deps
cel compile
cel pack
cel escriptize
cel build
cel release --key <private-key-file>
cel run dist/game.cps
cel inspect dist/game.cpl
```

尖括号为占位符，执行时替换为实际参数。签名 CLI 参数沿用/明确迁移现有 `--key`、`--key-id`、`--counter`、`--out` 等选项。目标节点、信任根、密钥 ID 与计数器检查必须符合当前发布系统。不能把测试用 dev key 当生产密钥，也不能在示例中嵌入私钥。

---

## 5. `.ccm`：真正的编译模块

### 5.1 当前差距

已审查基准 `src/ucellc-project/src/bundle.rs` 的 `encode_ucm`、`check_ucm_cache`、`compile_modules` 保存模块名、源码文本、FNV-1a 源码指纹与校验。`pack_project_checked` 仍将源码字符串打包。因此旧 `.ucm` 是带校验的源码缓存，不是可以独立链接的编译模块；把扩展名改成 `.ccm` 并不能自动完成目标。

### 5.2 目标格式

`.ccm` 应保存稳定、可验证、平台无关的编译表示（例如版本化 Typed MIR / 字节码 / 可链接中间表示，由编译器专项确定具体编码），包括：

- 固定 magic、格式主/次版本、编译器 IR/ABI/语义版本、所需特性及目标限制。
- 模块身份、内容指纹、公开函数名及 arity、参数/返回类型、类型定义、trait 契约、公开宏元数据（需要时）。
- 符号引用、依赖接口摘要、泛型可供实例化的类型化 IR 与必要约束。
- 函数体、状态描述、异常及挂起点、所有权/资源契约等必要执行信息。
- 可选调试符号与行号映射；原始源码不是执行或消费接口的前提。
- 受控长度/数量/嵌套/解码内存与 CPU 配额、完整性摘要，以及严格的 IR 验证。

不直接序列化 Rust 内存布局、进程内指针、机器相关枚举布局或未经版本化的内部结构。独立模块可以由 VM 链接、JIT，AOT 如需要静态链接须有相应兼容 profile。泛型和宏所需表示应可验证；不把“无源码”理解为无法反编译或保护商业秘密的保证。

### 5.3 增量构建

缓存键应覆盖源码摘要、编译器/IR 版本、编译参数、依赖公开接口指纹、实际代码生成策略及目标平台；跨模块内联/单态化若依赖对方实现，还需记录实现指纹。不能仅靠源码 FNV-1a 判断模块可复用。正确处理删除、重命名、配置变化、依赖更新和失效的传递传播；只发布通过检查的产物，临时文件原子替换，构建失败不留下半更新模块集合。

---

## 6. `.cpl`：Cell Release Load（应用加载包）

### 6.1 核心契约

`.cpl` 是为**其他项目复用**设计的单文件应用库包（Cell Release Load）。发布者构建一次，消费者只持有包文件即可编译引用公开接口、运行调用、创建 Cell、启动服务、访问相关资源，既不需要原始 `.cer` 源码，也不需要原项目的目录、构建仓库或编译器前端重新解析源码。

它不是默认启动的脚本，也不是经过简单校验就能授权生产热更新的发布包。允许消费者将库组合进自己的应用，服务启动须遵循明确生命周期/依赖与权限；加载模块不默认启动所有服务或执行任意初始化代码。

### 6.2 包内组成（逻辑结构，非物理目录要求）

```text
library.cpl
├── Header          格式、版本、profile、长度及限制
├── Manifest        应用名称、版本、依赖、公开入口、目标约束
├── Modules         已编译、可独立链接的 .ccm 模块
├── Exports         函数、类型、泛型、trait、服务接口
├── Services        Application / Supervisor / GenServer / Cell 启动契约
├── Schema          类型、消息及状态迁移契约
├── Resources       priv/ 下声明的静态资源
├── Native          可选目标平台 DLL/SO 与依赖、摘要和 ABI
└── Integrity       校验及内容摘要（不是发布授权）
```

允许包直接保存编译模块区和独立接口索引，不要求生成一组物理 `.ccm` 文件后再压缩。包依赖是声明外部依赖还是嵌入闭包，应有显式选项/清单；默认不得悄悄混入无关历史依赖或私钥、`.git`、整个 Rust target 缓存。

### 6.3 消费示例

```text
GameServer/
├── cel.config
├── src/main.cer
└── libs/
    ├── network.cpl
    └── pathfinder.cpl
```

```erlang
{deps, [
    {network, {package, "libs/network.cpl"}},
    {pathfinder, {package, "libs/pathfinder.cpl"}}
]}.
```

以下仅为目标调用示意，函数签名取决于库实际公开接口：

```cer
module main.
main() ->
    network:start(),
    network:listen(8080),
    path = pathfinder:find(1, 100),
    print(path).
```

### 6.4 跨项目使用流程（目标）

发布者在库工程运行 `cel pack`，生成 `dist/network.cpl`；消费者只获取这个文件并在 `cel.config` 声明 package 依赖。`cel compile` 解析其导出接口并验证/链接所需 `.ccm`，`cel run` 或持续 VM 会话按需加载执行。消费者无需 clone 库源码、复制 `.cer` 或手工引入每个模块。若 `.cpl` 声明外部依赖，应同时按 manifest/lock 准备对应依赖；包含完整依赖闭包的自足包应能单文件离线使用。

在长期运行的 VM 内，加载、服务启动、停止、重载和卸载应有显式管理 API。`cel load network.cpl` 仅是命令设计示例，必须指向持续 VM/Shell 会话或嵌入式宿主，不能让已退出的 CLI 进程假装完成跨进程加载。加载包不等同于远程授权发布。生产环境变更必须按 `.cpr` 签名与发布策略处理。

### 6.5 加载及生命周期

1. 读取受限长度的 header/manifest，识别包类型、版本及目标；验证内容摘要并实施解码额度。
2. 解析依赖并核验版本、模块冲突、导出接口、泛型 IR 和类型身份；先构建候选目录。
3. 验证所有模块和执行表示，通过 VM 注册/链接公开符号，再按需 JIT；未提交候选不可被其他 Cell 观察。
4. 按信任策略选取并加载原生扩展，固定代码镜像和资源生命周期。未经授权的 Native 不得从普通 `.cpl` 自动执行。
5. 提供显式服务启动/停止与资源 API；服务归属应用实例，失败时清理已准备资源。
6. 本地兼容重载应使用现有版本隔离、Actor 安全点、状态迁移与 CodeImage pin；生产授权发布必须走 `.cpr` 入口，不能利用普通加载绕过政策。
7. 卸载需等待在途函数、Cell、异步操作、回调及资源引用解除，或者报告阻塞原因；不强制卸载仍在使用的动态库。

资源读取须支持内存直接读与必须落盘的资源两种情况。后者使用应用/版本隔离缓存、文件摘要、路径约束、安全替换及失败清理；Windows DLL 文件占用不能导致新旧代码/资源悄悄混用。对外明确资源版本绑定及释放时机。包无需依赖源项目存在。

### 6.6 验收

将生产者项目 `pack` 后，只复制 `library.cpl` 到另一干净目录；移走生产者源码、原 `cbin`、Git checkout 和临时缓存。断网情况下消费者能够：编译引用公开函数和类型，创建包内 Cell，显式启动和停止服务，读取资源，在受信 NIF 可用平台调用原生扩展。验证私有符号不可绕过导出访问，接口不兼容/缺依赖/重名模块/损坏包被拒绝，加载失败不污染运行目录。至少覆盖两个不同应用之间的调用和跨版本重载。

---

## 7. `.cps`、`.cpr` 与原生 AOT

### 7.1 `.cps`：Cell Package Script

由 `escriptize` 生成，复用 `.ccm` 与适当容器组件，但必须有可执行 profile、合法入口及清晰的启动参数契约。Linux 使用 `#!/usr/bin/env cel` 及执行权限；Windows 默认 `cel run app.cps`，可按现有实现生成同名 `.cmd` 包装器（安全引用路径与参数），文件关联为可选安装行为。不能将 `.cps` 宣传为不依赖 VM 的 OS 原生程序。入口缺失或不匹配需报错；运行后退出码、stdout/stderr、命令行参数保持一致。

### 7.2 `.cpr`：Cell Release Package

保留 `.arb` 的独立安全语义，兼容现有 source/managed/native 发布 profile，逐步迁移至无源码编译表示，不能简单删除现有发布支持。

- 包含目标平台/ABI、版本与发布计数器、模块/原生镜像、Actor 类型/Handler ID、状态 Schema、迁移契约、资源摘要、签名及密钥 ID。
- 现有 SHA-256 内容完整性、Ed25519 签名、防回退/防重放、版本兼容及 CodeImage 生命周期必须保留。签名覆盖所有有安全意义的元数据和内容索引；新格式使用明确版本和签名域分离。
- 独立信任根、允许目标、密钥轮换、最低接受计数器和本地部署权限；先校验，后 staging、preflight、准备、提交。未授权代码不得执行初始化。
- 拒绝伪造、截断、错误 ABI/目标、错误签名、过期计数器、未声明依赖、重复条目、超限文件；不降级为 `.cpl`。发布计数器分清签发与节点接受/提交状态，不能用打包成功冒充热更新成功。
- 保持 Actor 状态迁移、挂起帧、消息、IOCP/epoll 完成事件及原生回调 pin；不引入用户未要求的业务灾难恢复或数据库共识机制。

### 7.3 原生可执行程序（Native Executable）

`cel build` 保留 LLVM AOT 路径：Windows PE `.exe`、Linux ELF 无后缀，按目标架构/ABI 编译链接。交付无需用户安装独立 VM，但可按需静态或动态链接必要运行时/系统库；不得声称所有现有 Actor/async 特性均已可原生编译。

需要明确每个 profile 的语言特性支持、链接依赖、目标平台、调试/Release、LTO/PGO（后续可选优化）、死代码消除和运行资源策略。对不支持的特性显式诊断，不静默回退/改变语义。AOT 不默认具有热更新；如提供该模式，需额外链接经验证的版本化动态调用及发布运行时。原生生成 `.dll`/`.so` 等扩展产物仍使用系统约定。

---

## 8. 当前源码定位与迁移范围

以下为已读取基准源码的主要位置；链接统一固定到审查提交。实际实施从最新 HEAD 重新搜索，不把历史行号作为唯一定位依据。

基准：[3e011c82](https://github.com/e-asi/ucell/commit/3e011c82a48a25371bbf4c1aa2b506b5876588c1)

| 文件或模块 | 已核对现状 / 修改重点 |
| --- | --- |
| [`src/ucell-eval/src/build_cli.rs:71-125`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucell-eval/src/build_cli.rs#L71-L125) | `new` 最小脚手架，配置中写死 `ucell.config`、`ebin`；迁移 `cel.config`、`cbin`，保持仅生成 src/config |
| [`build_cli.rs:127-205`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucell-eval/src/build_cli.rs#L127-L205) | `get-deps` 与 `compile` 入口，compile 后 NIF 构建/加载；需保证产物和 NIF 失败的一致性 |
| [`build_cli.rs:208-292`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucell-eval/src/build_cli.rs#L208-L292) | pack/escriptize 共用入口、build 自调用 `build-project`；区分输出格式并改自调用名称 |
| [`src/ucellc-project/src/config.rs:15-19`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/config.rs#L15-L19) | DepSpec 目前只有 Path/Git；新增 Package |
| [`config.rs:37-147`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/config.rs#L37-L147) | 默认路径、配置查找、`_build/deps`、源码扫描；新增依赖图限定及 .cpl 接口解析 |
| [`config.rs:158-190`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/config.rs#L158-L190) | 目录递归及排除 `ebin`；新增排除 `cbin` 和实际自定义输出目录 |
| [`src/ucellc-project/src/deps.rs:21-108`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/deps.rs#L21-L108) | Git/Path 拉取、传递依赖与旧 lock 写入；按身份和锁文件解析，避免缓存目录冒充正确版本 |
| [`src/ucellc-project/src/bundle.rs:93-122`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/bundle.rs#L93-L122) | UCM1 源码缓存格式与旧 FNV 校验；设计真实 CCM 版本化格式 |
| [`bundle.rs:136-185`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/bundle.rs#L136-L185) | 自动依赖、所有模块集中输出，缓存按源码判断；改变文件后缀和编译 IR 表示 |
| [`bundle.rs:188-270`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/bundle.rs#L188-L270) | UCP1 源码容器、escriptize 标记、shebang、Windows launcher；区分 CPL/CPS 并打包编译模块与资源 |
| [`bundle.rs:301-352`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucellc-project/src/bundle.rs#L301-L352) | 旧包全量读入、未先限制模块数即分配，重复名称覆盖；新格式有界校验及独立链接 |
| [`src/ucell-eval/src/upgrade_cli.rs`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucell-eval/src/upgrade_cli.rs) | 现有签名 source profile、版本化 `.arb` 输出、计数器；抽取 release 生成与 upgrade 部署公共能力 |
| [`src/ucell-eval/src/cli.rs`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucell-eval/src/cli.rs) | 命令分派、run 包识别、JSON 输出；统一主入口、诊断及不同包类型识别 |
| [`src/ucell-cli/Cargo.toml`](https://github.com/e-asi/ucell/blob/3e011c82a48a25371bbf4c1aa2b506b5876588c1/src/ucell-cli/Cargo.toml) / `src/ucellc-cli/Cargo.toml` | 主程序名 ucell，依赖 ucellc 库；改公开二进制，保留内部库并迁移 emit 命令 |
| `src/ucell-arb`、`ucell-loader`、`ucell-release`、`ucell-upgrade`、`ucell-code-lifetime` | 复用已有签名、加载、版本 pin 与迁移，不重写不必要的运行时 |
| `src/ucell-nested-vm/src/nif.rs` | 现有 Rust NIF 生成与加载；完善按应用版本、平台、信任与资源路径进行加载 |
| `Cargo.toml`、`Cargo.lock`、README、docs、examples、tests、scripts、CI、安装/发布脚本 | 全局命名一致性、产物路径、脚本、fixture、旧格式负例与迁移文档 |

### 8.1 全局命名与兼容策略

| 原 | 新 |
| --- | --- |
| UCell / ucell（原品牌及命令）；Ucel / ucel（中间候选） | Cel / cel |
| ucell-noded（原）/ ucel-noded（中间候选） | cel-noded |
| ucell.config / ucell.lock；ucel.config / ucel.lock（中间候选） | cel.config / cel.lock |
| ebin（原）/ ubin（中间候选） | cbin |
| UCM1 / .ucm | 新版 CCM 格式 / .ccm |
| UCP1 普通 / .ucp | CPL 格式 / .cpl |
| UCP1 executable / .ucp | CPS 格式 / .cps |
| ARB v1 / .arb | CPR 格式 / .cpr |
| ucellc 独立程序 | cel 子命令；编译器内部库保留，不引入新的独立 celc 程序 |

Rust crate 与内部 Rust 模块可以分批将 `ucell-*` 改为 `cel-*`、`ucellc-*` 改为 `celc-*`，但不要先做无约束全仓替换。应保持编译依赖图完整，内部 ABI 符号（例如 `ucell_guest_v1`）、magic、签名域、协议版本、模块类型 ID、已有持久化状态及第三方 NIF 导出必须逐项决策。改动它们可能造成真实 ABI/协议断裂，不属于单纯的品牌改名。首选保留既有 ABI 并通过显式版本过渡，或发布清楚的兼容断点及迁移工具。

基准仓库为 `e-asi/ucell`；本次正式命名采用 Cel，但不代表已经将远程仓库更名为 `e-asi/cel`。仓库改名、组织/注册表发布及外部商标核查另行决定，不默认执行远程重命名。

**公开命名冲突及安全约束**：已有 [Common Expression Language（CEL）](https://cel.dev/) 项目，Cel 与其名称存在搜索、包名和品牌混淆风险；既定方案仍采用 Cel，不擅自改回 Ucel。README 首段、发布说明及搜索元数据应使用完整描述（例如 `Cel — Cell-oriented programming language`）区分，不声称与既有 CEL 项目有关联。外部商标、域名、Cargo 包名、命令 PATH 冲突尚未完整核查。若已有同名可执行程序，安装器应检测并提示，不直接覆盖。`.cer` 与证书、`.cpl` 与 Windows Control Panel applet 等既有扩展名可能冲突；须用独立 magic 和命令显式识别。尤其不能在 Windows 默认全局关联或双击执行 `.cpl`，必须由 Cel 解析器通过显式包加载 API 识别，防止将其交给系统控制面板加载器。

迁移期间允许受控读取旧文件名/格式（如 `ucell.config`、旧 lock、`.ucm`、`.ucp`、`.arb`）；若实际工作区已经采用中间候选 `ucel.config` / `ucel.lock`，一并纳入迁移检查。新输出只生成 `cel.config`、`cel.lock` 及最终格式；对旧格式采用明确 reader 或重新构建/重新签名，不把后缀更改当作格式升级。`cel.config` 优先作为新配置入口，若多个候选配置同时存在且内容不一致，应显式诊断并要求选择/迁移，不能默默合并；旧目录不自动删除。兼容读入不等于允许未签名包走签名部署入口。未实际落地的 `.cem`、`.ceb`、`.cep`、`.cpg`、`.crp` 只是历史候选，不需要为它们新增格式 reader。

实施重命名时还应分别核查：Cargo workspace/package/bin 名、Rust import、可执行文件自调用、CLI 帮助及 shell completion、环境变量、安装程序、配置发现优先级、锁文件序列化标签、源代码目录排除规则、发布脚本、测试夹具与 shebang。内部 crate 可按 `cel-*`、`celc-*` 统一（以实际依赖图及命名冲突检查为准）；`celc-*` 是编译器内部组件，不是对外工具。保留安全协议字段或旧符号时在兼容表中说明原因，避免用“旧字符串全部消失”作为验收条件。

---

## 9. 实施任务与依赖

本表为建议的开发顺序，不要求创建额外分支。与前三份性能/编译器/内存计划及第 04 份全仓审计计划共享任务台账，避免重复开发；安全及所有权正确性前置于无源码二进制执行与零拷贝优化。

| ID | 优先级 | 任务 | 前置 | 完成标准 |
| --- | --- | --- | --- | --- |
| NAM-01 | P0 | 固定最新基线与命名清单 | 无 | 枚举旧命令、路径、扩展、ABI、测试；区分公开改名与内部兼容 |
| NAM-02 | P0 | 主程序和配置统一为 cel | 01 | Windows/Linux 主入口、旧兼容策略、节点服务与安装脚本一致 |
| NAM-03 | P0 | 最小脚手架与 `cbin` | 02 | new 仅 src/config；默认 cbin，配置覆盖有效；无语言 include/ubin |
| NAM-04 | P0 | 统一 CLI 及编译器入口 | 02 | emit-mir/emit-llvm 可经 cel 使用，独立编译器二进制不再对外依赖 |
| NAM-05 | P0 | 依赖锁与发现组织修复 | 03 | 仅解析声明依赖及传递闭包，精确 Git SHA，冲突诊断、离线构建 |
| NAM-06 | P0 | CCM 编译表示、格式与 verifier | 01、04、05 | 真实编译模块、接口元数据、安全有界读取、后端语义验证 |
| NAM-07 | P0 | CCM 增量构建与原子提交 | 06 | 依赖接口/实现变更正确失效，失败不污染旧产物 |
| NAM-08 | P0 | CPL 包格式与跨项目链接 | 06、07 | 仅持包文件即可编译/加载/调用公开接口，无源码前端回退 |
| NAM-09 | P0 | CPL 依赖类型与锁文件 | 05、08 | package 依赖、精确摘要锁定，传递依赖与模块冲突正确 |
| NAM-10 | P0 | CPL 服务、资源及加载生命周期 | 08、09 | 显式启动/停止、资源/NIF 策略、加载失败无部分可见状态 |
| NAM-11 | P0 | CPS 独立脚本 profile | 06、08 | 执行入口、参数、退出码、shebang、Windows launcher |
| NAM-12 | P0 | CPR 独立签名发布与命令迁移 | 01、02 | 复用现有签名信任链、版本计数器、旧 ARB 兼容，拒绝跨格式降级 |
| NAM-13 | P0 | 热更新与版本化加载联动 | 10、12 | 正确状态迁移、CodeImage pin、旧版本回收；普通包不绕过发布 |
| NAM-14 | P1 | AOT 原生交付与平台矩阵 | 04、06 | PE/ELF 可执行，支持范围准确，必要运行时按需链接 |
| NAM-15 | P1 | 文档、例子、工具及迁移说明 | 02–14 | 新文件和命令一致；旧名只出现在有意保留的兼容与历史说明 |
| NAM-16 | P0 | 统一验收与发布门禁 | 02–15 | 全部必需测试通过，产物可用，无安全降级；记录仍未支持的 profile |

建议按 NAM-01 → 02/03/04 → 05 → 06/07 → 08/09/10/11 → 12/13/14 → 15/16 分批执行。NAM-12 可在格式及 ABI 边界确定后独立推进。不是要求未经测试一次性合并所有改动：用户既有“功能开发优先、后续统一验收”偏好可通过阶段检查点体现，但每项高风险安全机制必须补上回归用例，不能跳过最终门禁。

---

## 10. 验收矩阵与失败规则

以下为必须执行的验收计划，不是已运行的测试结果。每项验收记录基准 SHA、目标平台、构建参数、实际命令、退出码、日志及产物摘要。未运行标记 NOT RUN，失败标记 FAIL，不能凭文档宣布 PASS。

| 验收项 | 最低要求 |
| --- | --- |
| NEW | Windows/Linux `cel new` 成功，模板仅配置和源码，不建 `include/`；配置默认 `cbin` |
| DEPS | Git/Tag/Rev/Path/Package、传递依赖、冲突、变更、离线及锁定测试；缓存不冒充锁定版本 |
| COMPILE | 首次/重复/依赖改动/模块删除/失败重试，验证只使用声明依赖，正确产生 `cbin/*.ccm` |
| CCM | 删除原始源码后独立链接；截断、伪造长度、未知版本、非法 IR、私有符号访问拒绝 |
| CPL | 两个不同项目仅共享 `.cpl`，复用公开类型、函数、Cell、服务和资源；本地重载和卸载测试 |
| CPS | Linux shebang、Windows cel run/.cmd，命令参数、stdout/stderr、退出码，缺入口拒绝 |
| CPR | 正确签名、损坏签名、未知密钥、错误目标/ABI、计数器回退、篡改元数据、错误包类型拒绝 |
| UPGRADE | 持续负载下版本切换、状态/挂起帧兼容、失败前不发布、旧版本在解除所有 pin 后回收 |
| AOT | Windows PE、Linux ELF 各自可启动；未安装独立 VM 的环境验证，明确原生动态依赖与支持特性 |
| RESOURCE | priv 路径与摘要、重名、路径穿越、符号链接、原生依赖、文件占用和版本隔离 |
| SECURITY | reader 在分配前限制长度/数量；fuzz 破损文件；普通包不能伪装签名包；不可信 Native 拒绝执行 |
| CLI | 统一 cel，旧命令策略清晰，配置优先级、--json、错误码、路径空格、中文路径一致 |
| DOC | 新文档、模板、安装及帮助只用目标命名；历史映射有说明；不将建议功能写成已实现 |

测试应包含独立编译器/VM/原生后端的差分检查，保留现有 CI 及长稳、性能验收要求。不要虚构测试通过、吞吐增益或完整安全审计结论。涉及签名验证、状态迁移、资源生命周期失败时采用 fail-closed，保持旧版本可用或明确报错；不通过吞异常、跳过验签、自动关闭额度来获得绿色结果。

## 11. 与此前四份计划的关系

- 01 VM 与 Actor 运行时性能：不因命名改动破坏调度、消息、网络 I/O 热路径；复用运行时机制。
- 02 语言扩展与编译器性能：CCM 的类型化 IR、泛型链接、所有权 verifier、增量缓存等归属编译器能力；不重复定义语法。
- 03 无 GC 内存管理：加载、迁移、卸载和旧镜像回收须遵守所有权、引用计数及资源额度，不引入传统追踪 GC。
- 04 全仓综合审计：依赖锁、ABI、加载安全、包解码上限、签名计数器、版本回收、CI 作为统一正确性门禁。

本规范负责固定公开命名、工程组织和五种构建模式的契约。若前四份文档或旧版第 05 份规范出现 `ucell`、`ucel`、`ebin`、`ubin`、`.ucm`、`.ucp`、`.arb` 等历史命名，以这里的新公开命名为后续实施目标；历史源码链接、ABI、签名域、测试 fixture 等按迁移规则处理，不强行全局替换。

## 12. 执行交接与最终确定的规范

将本文作为第 05 份计划的唯一现行版本，避免同时执行旧 Ucel 命名版。继续在现有优化分支上实施，先核对 HEAD 与已完成任务，既不默认重命名远程仓库，也不另建新分支。建议每批任务提交一组逻辑一致的变更并更新任务状态：ID、基准提交、变更文件、已运行测试、阻塞、后续任务。第 04 份全仓审计仍负责总体安全/正确性门禁；格式与工程任务遇到前置问题时关联原任务，不重复开发或绕过门禁。

```text
语言           Cel（细胞单元）
主命令         cel
虚拟机         Cel VM
节点发现       cel-noded
工程配置       cel.config
依赖锁定       cel.lock
源码目录       src/
编译目录       cbin/
依赖目录       _build/deps/
交付目录       dist/
语言头文件     无

.cer           源码
.ccm           编译模块
.cpl           应用加载包：其他项目无需引入源码即可加载模块、服务和资源
.cps           可执行脚本包：escriptize，依托 VM 执行
.cpr           独立签名发布包：部署、升级及安全热更新
.exe / ELF     原生 AOT 可执行程序：操作系统直接执行
```

**最终采用 Cel / `cel` 与 `cbin/`，不是 UCell / `ucell`、Ucel / `ucel` 或 `ubin/`。** 保留现有 rebar3 风格的简单构建体系，以一条主命令组织五种构建方式，不合并用途不同的加载包、脚本包、发布包。不只是重命名，还需要落实无源码复用、独立编译模块、正确依赖锁定与安全发布等真实契约。

## 13. 本文的范围及限制

本规范以会话内已经确定的要求和上述提交的源码抽查为依据，未执行仓库修改、编译、包加载或 CI。目标二进制格式的具体字段编码、稳定 IR 版本、CLI 参数细节及旧格式保留期限由实际实施评审确定；不默认宣称任何新格式或命令已经支持。本版基于已提供的第 05 份规范及后续命名决定更新，未重新读取最新 HEAD 或声称完成新的源码审计；历史证据链接保持原样。Cel 与已有 CEL 项目的重名风险已经注明，语言名称、文件后缀的外部商标/注册表/文件关联冲突尚未完整核查。`uMakefile` 保留原文件名是为避免未经明确要求的额外迁移。实施前重新读取最新分支并更新任务台账。
