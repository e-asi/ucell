# CPU 与工具链发布策略（PLAT-04）

- **状态**：已冻结（适用于 `1.0.0-rc.1` 及后续 1.0.x 发行线）
- **日期**：2026-11-24
- **关联任务**：`PLAT-04`、`TOOL-04`

---

## 1. 发行目标与 CPU 指令集基线

| 剖面 | 目标三元组 | CPU 指令集基线 | 适用场景 |
| --- | --- | --- | --- |
| **Windows x64 发行包（主支持）** | `x86_64-pc-windows-msvc` | 标准 x86-64（SSE2） | 跨机分发的 `ucell.exe`、`ucellc.exe`、`ucell-noded.exe`、`ucell_value_runtime.lib` |
| **Linux x64 发行包（目标支持）** | `x86_64-unknown-linux-gnu` | 标准 x86-64（SSE2），最低 glibc 按 CI 发行镜像固定 | Linux 服务器部署（需干净机 E3 复验，`PLAT-03`） |
| **本机性能基准（非分发）** | 宿主同构 | `-C target-cpu=native` / `-march=native` | 仅限 `tests/performance/` 本机基准对比，**禁止进入发行产物** |

- **严格区分本机优化与分发产物**：
  - 发行脚本与发布流水线**禁止**传递 `-C target-cpu=native` 或 `-march=native`，防止生成的二进制在无 AVX2/BMI2 的目标机上触发 `SIGILL` / `STATUS_ILLEGAL_INSTRUCTION`。
  - 宿主原生段缓存（`PLAT-02`）已将运行时 CPU 特征指纹（`sse2/avx/avx2/bmi2/fma`）纳入缓存键，确保本机编译的原生段与宿主硬件特征一一绑定。

---

## 2. 工具链锁定与可追溯构建（配合 TOOL-04）

1. **依赖锁定**：所有发行构建必须使用 `cargo build --release --locked --offline`（或锁定 `Cargo.lock`）。
2. **工具链记录**：每次发行构建通过 `node scripts/provenance.cjs generate --out <manifest.json> <artifacts...>` 生成 `ucell-provenance-v1` 清单，将产物 SHA-256 与 `gitCommit`、`Cargo.lock` SHA-256、`rustc`/`cargo`/`clang` 版本及宿主平台绑定；发布前必须通过 `node scripts/provenance.cjs verify <manifest.json>` 校验。
3. **原生段外部工具链约束**：
   - `ucell run/eval/serve/shell` 使用内嵌 Cranelift JIT，源码 ARB 也可由 VM 加载。这些入口均可在没有 `clang` 的节点运行。
   - 同步 AOT（`ucell build`）与显式 `--native-segments` 需要 `clang` 与平台链接器。服务显式采用 `--native-segments-mode preferred` 时，在启动协商阶段可以选择可恢复的 Cranelift 后端。

---

## 3. 其他平台评估结论

| 平台 | 当前状态 | 准入条件 |
| --- | --- | --- |
| **Windows GNU (`x86_64-pc-windows-gnu`)** | 暂不作为 1.0 主发行目标 | 仅在出现明确 MinGW 嵌入需求且完成 MSVC/GNU ABI 隔离验证后立项 |
| **macOS (`aarch64-apple-darwin`)** | 暂不作为 1.0 服务器发行目标 | 需独立完成 Mach-O 动态库加载与 `ucell-value-runtime` 链接验证 |
| **Linux ARM64 (`aarch64-unknown-linux-gnu`)** | 1.1 候选目标 | 依赖干净 ARM64 CI 节点与 ADR-0002 Tier 1（Cranelift）评估结论 |
