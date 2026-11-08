# S0 native guest integration scenario (experimental)

This example creates **two trusted local native dynamic libraries** with the provisional C ABI, signs two experimental ARB bundles (with an intentionally public, insecure test key), verifies each, stages code in separate content-addressed directories, loads via the host OS, then upgrades a live Player Actor while a single TCP client stays connected.

The script is source-only and **has NOT been compiled or run** during this phase.

Linux: bash scripts/native-spike-linux.sh

Windows PowerShell: ./scripts/native-spike-windows.ps1

Expected intended path:

1. Compile native V1 and V2 cdylibs into separate directories.
2. Build two different ARBs with a local EXAMPLE-ONLY key.
3. Verify signature, release counter, target and payload digest before staging and loading.
4. Call native V1 handler from ucell-app; client sends ADD 50 and receives 50.
5. Stage/load V2, run V2 native migrate over canonical V1 state; publish new state and native handler together.
6. Same TCP stream receives VERSION 2, GOLD 50, ADD 5 -> 55.

Not demonstrated/guaranteed: trusted production release signing, multi-process node migration, security isolation against malicious code, seamless migration of suspended guest continuations, remote callbacks, OS-dependency-safe unload, HTTP/2, IOCP-specific cancellation, compatibility matrix, performance. No production deployment until independent Windows and Linux tests and native lifetime audits pass.
