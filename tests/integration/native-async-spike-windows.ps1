$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
cargo build -p native-async-guest --release
if ($LASTEXITCODE -ne 0) { throw "native-async-guest build failed" }
cargo run -p native-async-demo -- "target/release/native_async_guest.dll"
if ($LASTEXITCODE -ne 0) { throw "native async demo failed" }
