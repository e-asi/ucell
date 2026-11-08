# Verifies that ucell programs emit the exact bytes they promise.
# Exit-code checks alone cannot catch a broken printf route or a
# truncated string constant, so every case asserts on captured output.
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    cargo build -q -p ucellc
    if ($LASTEXITCODE -ne 0) { throw 'ucellc build failed' }
    $ucellc = Join-Path (Get-Location) 'target/debug/ucellc.exe'
    if (-not (Test-Path $ucellc)) { throw "missing $ucellc" }

    $cases = @(
        @{ File = 'examples/hello-stdout/main.cer';    Expect = @('hello from ucell') },
        @{ File = 'examples/hello-stdout/multi.cer';   Expect = @('[ucell] multiple strings!') },
        @{ File = 'examples/hello-stdout/escapes.cer'; Expect = @('q:"x" end') },
        @{ File = 'examples/hello-stdout/numbers.cer'; Expect = @(
            'sum(10) = 45',
            'u64 max  = 18446744073709551615',
            'bool     = 1'
        ) }
    )

    $failed = 0
    foreach ($case in $cases) {
        # 2>&1 folds clang's triple warning into the stream; substring
        # matching is unaffected because we assert on program output.
        # Under ErrorActionPreference=Stop a native stderr record becomes
        # terminating, so relax it only around this invocation.
        $previous = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        $output = & $ucellc run $case.File 2>&1 | Out-String
        $code = $LASTEXITCODE
        $ErrorActionPreference = $previous
        $problems = @()
        if ($code -ne 0) { $problems += "exit=$code" }
        foreach ($needle in $case.Expect) {
            if (-not $output.Contains($needle)) { $problems += "missing: $needle" }
        }
        if ($problems.Count -eq 0) {
            Write-Output ("PASS  {0}" -f $case.File)
        } else {
            $failed += 1
            Write-Output ("FAIL  {0}  [{1}]" -f $case.File, ($problems -join '; '))
            Write-Output $output
        }
    }
    if ($failed -ne 0) { throw "$failed stdout case(s) failed" }
    Write-Output 'stdout checks passed.'
}
finally {
    Pop-Location
}
