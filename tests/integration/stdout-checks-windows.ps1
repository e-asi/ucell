param(
    [string]$Clang = $env:UCELL_CLANG,
    [ValidateRange(1, 300)][int]$TimeoutSeconds = 10,
    [ValidateRange(1, 600)][int]$BuildTimeoutSeconds = 120
)
# Compile first, then compare only the program's raw output streams.
# This checks every byte, including output order, extra text and newlines.
$ErrorActionPreference = 'Stop'
$previousClang = $env:UCELL_CLANG

function Invoke-CapturedProcess([string]$FilePath, [string]$Arguments, [int]$LimitSeconds) {
    $info = [Diagnostics.ProcessStartInfo]::new($FilePath)
    $info.Arguments = $Arguments
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $stdout = [IO.MemoryStream]::new()
    $stderr = [IO.MemoryStream]::new()
    $process = $null
    try {
        $process = [Diagnostics.Process]::Start($info)
        # Drain both pipes concurrently to avoid blocking a verbose compiler.
        $stdoutTask = $process.StandardOutput.BaseStream.CopyToAsync($stdout)
        $stderrTask = $process.StandardError.BaseStream.CopyToAsync($stderr)
        if (-not $process.WaitForExit($LimitSeconds * 1000)) {
            $process.Kill()
            [void]$process.WaitForExit(5000)
            throw "Process timed out after ${LimitSeconds}s: $FilePath $Arguments"
        }
        $stdoutTask.GetAwaiter().GetResult()
        $stderrTask.GetAwaiter().GetResult()
        return [pscustomobject]@{
            ExitCode = $process.ExitCode
            Stdout = $stdout.ToArray()
            Stderr = $stderr.ToArray()
        }
    }
    finally {
        if ($null -ne $process) { $process.Dispose() }
        $stdout.Dispose()
        $stderr.Dispose()
    }
}

Push-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
try {
    if ([string]::IsNullOrWhiteSpace($Clang)) { $Clang = 'clang' }
    $env:UCELL_CLANG = (Get-Command $Clang -CommandType Application -ErrorAction Stop).Source
    $cargo = (Get-Command cargo -CommandType Application -ErrorAction Stop).Source
    $utf8 = [Text.Encoding]::UTF8
    $metadataResult = Invoke-CapturedProcess $cargo 'metadata --locked --no-deps --format-version 1' $BuildTimeoutSeconds
    if ($metadataResult.ExitCode -ne 0) {
        throw "Cannot locate build artifacts: $($utf8.GetString($metadataResult.Stderr))"
    }
    # Cargo resolves CARGO_TARGET_DIR (including relative paths) for us.
    $metadata = $utf8.GetString($metadataResult.Stdout) | ConvertFrom-Json
    $compilerBuild = Invoke-CapturedProcess $cargo 'build -q -p ucellc --locked' $BuildTimeoutSeconds
    if ($compilerBuild.ExitCode -ne 0) {
        throw "ucellc build failed: $($utf8.GetString($compilerBuild.Stderr))"
    }
    $ucellc = Join-Path $metadata.target_directory 'debug/ucellc.exe'
    if (-not (Test-Path -LiteralPath $ucellc)) { throw "missing $ucellc" }
    $output = Join-Path $metadata.target_directory ('stdout-checks/' + [Guid]::NewGuid().ToString('N'))
    [void](New-Item -ItemType Directory -Path $output -Force)

    # The Windows C runtime writes stdout in text mode: printf LF becomes CRLF.
    # escapes.cer deliberately prints no newline; all expected text is UTF-8.
    $cases = @(
        @{ File = 'examples/hello-stdout/main.cer'; Expect = "hello from ucell`r`n" },
        @{ File = 'examples/hello-stdout/multi.cer'; Expect = "[ucell] multiple strings!`r`n" },
        @{ File = 'examples/hello-stdout/escapes.cer'; Expect = 'q:"x" end' },
        @{ File = 'examples/hello-stdout/numbers.cer'; Expect = "sum(10) = 45`r`nu64 max  = 18446744073709551615`r`nbool     = 1`r`n" },
        @{ File = 'examples/user-types/main.cer'; Expect = '42' },
        @{ File = 'examples/user-types/field-order.cer'; Expect = '21' },
        @{ File = 'examples/collections/main.cer'; Expect = "sum=8; $([char]0x4f60)$([char]0x597d)`r`n" },
        @{ File = 'examples/collections/evaluation-order.cer'; Expect = "12i:11`r`n" },
        @{ File = 'examples/collections/embedded-nul.cer'; Expect = "A`0B" }
    )
    $failed = 0
    foreach ($case in $cases) {
        $exe = Join-Path $output ([IO.Path]::GetFileNameWithoutExtension($case.File) + '.exe')
        # Windows filenames cannot contain quotes. Quote both paths for PS 5.1
        # as well as PS 7; ProcessStartInfo.ArgumentList is unavailable on 5.1.
        $arguments = 'build "{0}" "{1}"' -f $case.File, $exe
        $build = Invoke-CapturedProcess $ucellc $arguments $BuildTimeoutSeconds
        if ($build.ExitCode -ne 0) {
            throw "Native build failed for $($case.File): $($utf8.GetString($build.Stderr))"
        }
        $result = Invoke-CapturedProcess $exe '' $TimeoutSeconds
        $expected = $utf8.GetBytes($case.Expect)
        $problems = @()
        if ($result.ExitCode -ne 0) { $problems += "exit=$($result.ExitCode), expected 0" }
        if ($result.Stderr.Length -ne 0) { $problems += "unexpected stderr: $($utf8.GetString($result.Stderr))" }
        if ([Convert]::ToBase64String($result.Stdout) -cne [Convert]::ToBase64String($expected)) {
            $problems += "stdout bytes differ: expected $([BitConverter]::ToString($expected)); got $([BitConverter]::ToString($result.Stdout))"
        }
        if ($problems.Count -eq 0) {
            Write-Output ("PASS  {0} ({1} stdout bytes, empty stderr, exit 0)" -f $case.File, $expected.Length)
        } else {
            $failed += 1
            Write-Output ("FAIL  {0}  [{1}]" -f $case.File, ($problems -join '; '))
        }
    }
    if ($failed -ne 0) { throw "$failed stdout case(s) failed" }
    # The local gate checks LASTEXITCODE after invoking each script. Child
    # processes launched through .NET do not update PowerShell's variable.
    $global:LASTEXITCODE = 0
    Write-Output 'Exact stdout checks passed.'
}
finally {
    $env:UCELL_CLANG = $previousClang
    Pop-Location
}
