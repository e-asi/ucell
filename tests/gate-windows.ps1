param(
    [string]$Clang = $env:UCELL_CLANG,
    [switch]$SkipNative
)
# One-command local gate. Mirrors .github/workflows/runtime-s0.yml so a local
# green run means the push gate is green too.
# Usage:
#   ./tests/gate-windows.ps1                 # rust + clippy + all native
#   ./tests/gate-windows.ps1 -SkipNative     # rust + clippy + dynamic execution
$ErrorActionPreference = 'Stop'
$previousClang = $env:UCELL_CLANG
Push-Location (Split-Path -Parent $PSScriptRoot)
$results = @()
function Step([string]$name, [scriptblock]$body) {
    $start = Get-Date
    & $body
    if ($LASTEXITCODE -ne 0) { throw "gate step failed: $name" }
    $elapsed = [int]((Get-Date) - $start).TotalSeconds
    $script:results += [pscustomobject]@{ Step = $name; Seconds = $elapsed }
    Write-Output "PASS  $name  ($elapsed`s)"
}
try {
    if ([string]::IsNullOrWhiteSpace($Clang)) { $Clang = 'clang' }
    $resolved = Get-Command $Clang -CommandType Application -ErrorAction SilentlyContinue
    if ($resolved) { $env:UCELL_CLANG = $resolved.Source }
    elseif (-not $SkipNative) { throw 'clang not found on PATH; pass -Clang or -SkipNative' }

    Step 'cargo test --workspace --all-features' {
        cargo test --workspace --all-features --locked --no-fail-fast -- --test-threads=1
    }
    Step 'cargo clippy -D warnings' {
        cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    }
    Step 'ucell stdlib .cer unit tests' {
        cargo run -q --bin ucell -- test tests/stdlib
    }
    Step 'dynamic language and Actor execution' { ./tests/integration/dynamic-checks-windows.ps1 }
    if (-not $SkipNative) {
        Step 'actor-counter demo' { cargo run -q -p actor-counter }
        Step 'compiler-native (IR + O0/O2 executions)' { ./tests/integration/compiler-native-windows.ps1 }
        Step 'stdout content checks' { ./tests/integration/stdout-checks-windows.ps1 }
        Step 'cer native upgrade' { ./tests/integration/cer-native-spike-windows.ps1 }
        Step 'signed GuestV1 group code_change' { ./tests/integration/guest-native-code-change-windows.ps1 }
        Step 'vm native upgrade' { ./tests/integration/vm-native-upgrade-windows.ps1 }
        Step 'native guest upgrade' { ./tests/integration/native-spike-windows.ps1 }
        Step 'native async guest' { ./tests/integration/native-async-spike-windows.ps1 }
        Step 'generated async guest' { ./tests/integration/cer-generated-async-windows.ps1 }
        Step 'llvm async guest' { ./tests/integration/cer-llvm-async-windows.ps1 }
        Step 'direct async guest' { ./tests/integration/cer-direct-async-windows.ps1 }
    }
    Write-Output ''
    $results | Format-Table -AutoSize | Out-String | Write-Output
    Write-Output 'All gate steps passed.'
}
finally {
    $env:UCELL_CLANG = $previousClang
    Pop-Location
}
