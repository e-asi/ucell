$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
cargo run -p ucellc -- async-llvm-build examples/continuations/native-source.cer Work 1 target/cer-llvm-work
if ($LASTEXITCODE -ne 0) { throw "LLVM async native project compilation failed" }
$schema = Get-Content "target/cer-llvm-work/async-schema.txt"
$typeId = ($schema | Where-Object { $_ -match '^type_id=' }) -replace '^type_id=', ''
if ([string]::IsNullOrWhiteSpace($typeId)) { throw "LLVM async generated Actor type ID missing" }
cargo run -p native-async-demo -- "target/cer-llvm-work/target/release/ucell_llvm_async_work.dll" $typeId
if ($LASTEXITCODE -ne 0) { throw "LLVM async signed native Guest scenario failed" }
