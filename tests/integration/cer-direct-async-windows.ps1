$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
cargo run -p ucellc -- async-direct-build examples/continuations/native-source.cer Work 1 target/cer-direct-work
if ($LASTEXITCODE -ne 0) { throw "direct .cer async native build failed" }
$schema = Get-Content "target/cer-direct-work/async-schema.txt"
$typeId = ($schema | Where-Object { $_ -match '^type_id=' }) -replace '^type_id=', ''
if ([string]::IsNullOrWhiteSpace($typeId)) { throw "missing direct native Actor type ID" }
cargo run -p native-async-demo -- "target/cer-direct-work/target/release/ucell_direct_async_work.dll" $typeId
if ($LASTEXITCODE -ne 0) { throw "direct native async signed-host scenario failed" }
