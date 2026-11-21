$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
cargo build --release -p ucell-native-guest --target-dir target/guest-v1
if ($LASTEXITCODE -ne 0) { throw "V1 build failed" }
cargo build --release -p ucell-native-guest --features state-v2 --target-dir target/guest-v2
if ($LASTEXITCODE -ne 0) { throw "V2 build failed" }
cargo run --release -p native-hot-upgrade -- "target/guest-v1/release/ucell_native_guest.dll" "target/guest-v2/release/ucell_native_guest.dll"
if ($LASTEXITCODE -ne 0) { throw "Native upgrade demo failed" }
