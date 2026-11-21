$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
cargo run -p ucellc -- actor-build examples/cer-player/v1.cer Player 1 target/cer-player-v1
if ($LASTEXITCODE -ne 0) { throw "V1 Actor build failed" }
cargo run -p ucellc -- actor-build examples/cer-player/v2.cer Player 2 target/cer-player-v2
if ($LASTEXITCODE -ne 0) { throw "V2 Actor build failed" }
cargo run -p cer-native-upgrade -- "target/cer-player-v1/target/release/ucell_generated_player.dll" "target/cer-player-v2/target/release/ucell_generated_player.dll" "target/cer-player-v1/initial-state.bin" "target/cer-player-v1/message-catalog.bin" "target/cer-player-v2/message-catalog.bin"
if ($LASTEXITCODE -ne 0) { throw ".cer native migration demo failed" }
