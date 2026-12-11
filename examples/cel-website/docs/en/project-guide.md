# Getting started with Cel projects

## Build the tools from source

Run these commands at the repository root. On Windows, use a Rust MSVC toolchain and an MSVC linker. On Linux, use Rust and the system linker. Standalone LLVM AOT builds and explicitly enabled native segments also need `clang`. Set `CEL_CLANG` to select its path.

```powershell
cargo build --locked -p cel -p cel-noded
$cel = (Resolve-Path target/debug/cel.exe).Path
& $cel --version
& $cel run examples/hello-stdout/main.cer
```

On Linux, use `target/debug/cel` in place of the PowerShell executable variable. Add `--release` to build the tools under `target/release`. Managed JIT execution uses the embedded Cranelift backend.

## Create your first project

Choose an unused project name in a writable directory. The following commands assume `cel` is on your PATH.

```sh
cel new my_app
cel get-deps my_app --json
cel check my_app --json
cel run-project my_app main --json
cel compile my_app --json
cel pack my_app --json
cel run my_app/dist/my_app.cpl --json
cel escriptize my_app --json
cel run my_app/dist/my_app.cps --json
```

The template creates `cel.config`, `src/main.cer`, and `src/math.cer`. The math module exports `twice/1` and the entry returns `42`. In managed execution, `42` is the Cel result and the successful process exits with status zero. A standalone AOT executable can use an integer result as its process status. See [deployment](../deployment/README.md).

## Project layout and configuration

| Setting | Default or behavior |
| --- | --- |
| Configuration | `cel.config` uses Erlang-style terms, each ending with a period. The loader also recognizes `ucell.config`, `rebar.config`, `uMakefile`, and `Emakefile`. Having both Cel config names is an error. |
| `app`, `vsn`, `entry` | Directory name, `0.1.0`, and `main`. The entry module contains the `main/0` function. |
| `src_dirs` | `src/` if present, otherwise the project root. |
| `out_dir` | `cbin/` for verified compiled modules and successful project-check caches. |
| `dist_dir`, `escript_name` | `dist/` for packaged and native artifacts. The script name defaults to the application name. |
| `deps`, `nifs` | Local and Git dependencies, and declarations for trusted native libraries. |

```erlang
{app, demo}.
{vsn, "0.1.0"}.
{entry, main}.
{src_dirs, ["src"]}.
{out_dir, "cbin"}.
{dist_dir, "dist"}.
{escript_name, "demo"}.
{deps, [{local_lib, {path, "../local_lib"}}]}.
```

Git dependencies can select a branch, tag, or revision. They are checked out in `_build/deps/` and pinned in `cel.lock`. Commit the lockfile and use `cel get-deps DIR --update` when you intentionally change the resolved revisions. Path dependencies use the supplied working tree. Check, compile, and pack prepare dependencies as needed.

## Daily commands

| Task | Command and result |
| --- | --- |
| Check one source file | `cel check FILE.cer --json`. Read `ok` and `diagnostics`. |
| Check a project | `cel check DIR --json`. Read `checked`, `cached`, and module diagnostics. Use `--force` to recheck. |
| Run a program | `cel run FILE.cer --json`. Read `result`, `stdout`, and `diagnostics` separately. |
| Evaluate an expression | `cel eval "21 * 2" --json`. The final expression supplies the result. |
| Work interactively | `cel shell`. Run `help().` for commands and `quit().` to leave. |
| Check formatting | `cel fmt FILE.cer --check`. Differences yield a nonzero status. |
| Run tests | `cel test tests/stdlib --json`. Read the counts, backend, and elapsed time. |

See the [CLI reference](cli.md) and the [network service guide](../services/network.md).
