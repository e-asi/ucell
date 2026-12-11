# Build, deploy, and update Cel applications

## Choose an execution mode

| Goal | Command | Deployment requirements |
| --- | --- | --- |
| Run source or check a service configuration | `cel run FILE.cer` or `cel run-project DIR ENTRY` | Cel with its embedded Cranelift backend, module sources, and any platform NIFs. |
| Produce incremental modules | `cel compile DIR` | Versioned `cbin/*.ccm` modules and source metadata. |
| Ship a portable application | `cel pack DIR` | Run `dist/<app>.cpl` with Cel on the target machine. |
| Ship a launchable script | `cel escriptize DIR` | Run `dist/<name>.cps` with Cel or its generated launcher. The Windows launcher needs Cel on PATH. |
| Build a standalone synchronous program | `cel build FILE.cer [OUTPUT]` or `cel build DIR --out OUTPUT` | Target executable built with clang, the platform linker, and required value runtime. |
| Update a trusted actor entry | `cel release`, `cel bundle sign`, `cel publish` | A signed `.cpr`, trusted public keys, release counters, and an entry plan. |

Portable packages and scripts contain integrity checks. Signed releases add trust and replay protection. See the [release workflow](hot-update.md).

## Deploy an application

1. Run `cel check DIR --force --json` and the application tests. For standalone AOT, build and run the linked executable to verify the exit convention.
2. Choose the execution identity, target platform, artifact, configuration, and libraries. Prepare a working data directory and file root.
3. For a service, set the listener, I/O permissions, request limits, shutdown grace period, output and memory policy, and application arguments. Verify discovery and exported schemas for multi-node deployments.
4. Check process status, the status stream on stderr, the health endpoint, and real requests. Verify framing, connection cleanup, and committed actor state.
5. When enabling native segments, compare the same program under the default Cranelift, strict native, and native-preferred profiles. Confirm the selected backend and business results.

Managed execution puts the business value in the execution report and uses process status for success or failure. A standalone AOT result can contribute directly to the platform exit status. Inspect the convention for your target.

## Package the Cel toolchain

The repository provides Windows and Linux packaging scripts. Check the target release's toolchain, artifact manifest, Cel command, discovery tool, and value runtimes. From a clean extraction, verify the version, source execution, portable packages, native build prerequisites, and deployment examples. See [toolchain packaging](发布打包指南.md), the [Windows candidate package](Windows候选包.md), and [release validation](../validation/README.md).
