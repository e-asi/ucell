$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
cargo run -p ucellc -- async-build examples/continuations/native-source.cer Work 1 target/cer-async-work
if ($LASTEXITCODE -ne 0) { throw "async .cer native generation/build failed" }
$schema = Get-Content "target/cer-async-work/async-schema.txt"
$typeId = ($schema | Where-Object { $_ -match '^type_id=' }) -replace '^type_id=', ''
if ([string]::IsNullOrWhiteSpace($typeId)) { throw "generated Actor type ID missing" }
cargo run -p native-async-demo -- "target/cer-async-work/target/release/ucell_async_work.dll" $typeId
if ($LASTEXITCODE -ne 0) { throw "generated .cer async native demo failed" }
