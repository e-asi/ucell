param(
    [string]$Clang = $env:CEL_CLANG,
    [ValidateRange(1, 300)][int]$TimeoutSeconds = 10
)
$ErrorActionPreference = 'Stop'
$previousClang = $env:CEL_CLANG
$previousErrorMode = $null
Push-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
try {
    # Expected llvm.trap cases must terminate without Windows crash dialogs
    # or WER interaction. The child inherits this process error mode.
    if (-not ('CelNativeGate.ErrorMode' -as [type])) {
        Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
namespace CelNativeGate {
    public static class ErrorMode {
        [DllImport("kernel32.dll")]
        public static extern uint SetErrorMode(uint mode);
    }
}
'@
    }
    $previousErrorMode = [CelNativeGate.ErrorMode]::SetErrorMode(2)
    [void][CelNativeGate.ErrorMode]::SetErrorMode($previousErrorMode -bor 2)
    if ([string]::IsNullOrWhiteSpace($Clang)) { $Clang = 'clang' }
    $clangPath = (Get-Command $Clang -CommandType Application -ErrorAction Stop).Source
    $env:CEL_CLANG = $clangPath
    & $clangPath --version
    if ($LASTEXITCODE -ne 0) { throw 'Cannot run Clang' }
    & ./tests/integration/compiler-smoke-windows.ps1
    & cargo build --locked -p cel -p cel-value-runtime
    if ($LASTEXITCODE -ne 0) { throw 'Cannot build cel and the native value runtime' }

    $metadataJson = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate build artifacts' }
    $metadata = $metadataJson | ConvertFrom-Json
    $compiler = Join-Path $metadata.target_directory 'debug/celc.exe'
    $valueRuntime = Join-Path $metadata.target_directory 'debug/cel_value_runtime.lib'
    $linkArgs = @('-x', 'none', $valueRuntime, '-fms-runtime-lib=dll',
        '-lkernel32', '-luserenv', '-lws2_32', '-lbcrypt', '-lntdll', '-ladvapi32', '-lsynchronization')
    $output = Join-Path $metadata.target_directory 'compiler-smoke'
    $cases = @()
    $sources = Get-ChildItem examples/tagged-native, examples/mixed-native,
        examples/hello, examples/generic-scalar -Filter '*.cer' -File | Sort-Object FullName
    foreach ($source in $sources) {
        $cases += @{ Name = $source.Directory.Name + '-' + $source.BaseName; Exit = 0 }
    }
    foreach ($project in @('module-project', 'tagged-project', 'mixed-project')) {
        $cases += @{ Name = $project; Exit = 0 }
    }
    foreach ($case in (Get-Content examples/native-checks/cases.json -Raw | ConvertFrom-Json)) {
        $name = 'native-checks-' + [IO.Path]::GetFileNameWithoutExtension($case.source)
        $priorQuota = $env:CEL_MAX_HEAP_BYTES
        try {
            if ($case.maxHeapBytes) { $env:CEL_MAX_HEAP_BYTES = [string]$case.maxHeapBytes }
            & $compiler emit-llvm (Join-Path examples/native-checks $case.source) (Join-Path $output "$name.ll")
            if ($LASTEXITCODE -ne 0) { throw "Native fixture emission failed: $name" }
        } finally { $env:CEL_MAX_HEAP_BYTES = $priorQuota }
        $cases += @{ Name = $name; Exit = [int]$case.exit }
    }
    & $compiler emit-llvm examples/collections/extended-types.cer (Join-Path $output 'extended-types.ll')
    if ($LASTEXITCODE -ne 0) { throw 'Native fixture emission failed: extended-types' }
    $cases += @{ Name = 'extended-types'; Exit = 42 }
    $mutualTailIr = Join-Path $output 'mutual-tail.ll'
    & $compiler emit-llvm tests/integration/mutual-tail.cer $mutualTailIr
    if ($LASTEXITCODE -ne 0) { throw 'Native fixture emission failed: mutual-tail' }
    $mutualTailText = Get-Content -LiteralPath $mutualTailIr -Raw
    if ($mutualTailText -match 'call i64 @cel_rotate\(' -or
        [regex]::Matches($mutualTailText, 'call i64 @cel_walk\(').Count -ne 1) {
        throw 'Native mutual tail calls must lower to jumps'
    }
    $cases += @{ Name = 'mutual-tail'; Exit = 42 }
    $results = @()
    foreach ($case in $cases) {
        foreach ($level in @(0, 2)) {
            $exe = Join-Path $output ($case.Name + "-O$level.exe")
            & $clangPath -x ir "-O$level" (Join-Path $output ($case.Name + '.ll')) @linkArgs -o $exe
            if ($LASTEXITCODE -ne 0) { throw "Native compilation failed: $($case.Name) -O$level" }
            $info = [Diagnostics.ProcessStartInfo]::new($exe)
            $info.UseShellExecute = $false
            $info.CreateNoWindow = $true
            $process = [Diagnostics.Process]::Start($info)
            try {
                if (!$process.WaitForExit($TimeoutSeconds * 1000)) {
                    $process.Kill()
                    $process.WaitForExit()
                    throw "Native execution timed out: $($case.Name) -O$level"
                }
                if ($process.ExitCode -ne $case.Exit) {
                    throw "Unexpected exit: $($case.Name) -O$level, got $($process.ExitCode), expected $($case.Exit)"
                }
                $results += [pscustomobject]@{
                    Case = $case.Name; Optimization = "O$level"; Exit = $process.ExitCode
                }
            }
            finally { $process.Dispose() }
        }
    }
    # Exercise the public build command and explicit CEL_CLANG path too.
    $hello = Join-Path $output 'hello-cli.exe'
    & $compiler build examples/hello/main.cer $hello
    if ($LASTEXITCODE -ne 0) { throw 'celc build failed with CEL_CLANG' }
    $runtime = Join-Path $metadata.target_directory 'debug/cel.exe'
    $deployment = Join-Path $output 'native-deployment'
    New-Item -ItemType Directory -Force -Path $deployment | Out-Null
    & $compiler check examples/native-checks/callables.cer
    if ($LASTEXITCODE -ne 0) { throw 'celc check failed for callable parity fixture' }
    & $compiler check examples/native-checks/type-aliases.cer
    if ($LASTEXITCODE -ne 0) { throw 'celc check failed for type-alias parity fixture' }
    & $compiler check examples/native-checks/inherent-impl.cer
    if ($LASTEXITCODE -ne 0) { throw 'celc check failed for inherent impl parity fixture' }
    & $compiler check examples/native-checks/remainder-assignment.cer
    if ($LASTEXITCODE -ne 0) { throw 'celc check failed for remainder assignment fixture' }
    & $compiler check examples/native-checks/coalesce.cer
    if ($LASTEXITCODE -ne 0) { throw 'celc check failed for coalescing fixture' }
    $aliasProject = 'tests/integration/projects/inherent-alias'
    & $compiler check-project $aliasProject audit.main
    if ($LASTEXITCODE -ne 0) { throw 'celc check-project failed for inherent alias fixture' }
    $floatEntry = 'tests/integration/native-main-float.cer'
    $floatEntryExe = Join-Path $output 'invalid-float-main.exe'
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $checked = ((& $compiler check $floatEntry 2>&1 | ForEach-Object { $_.ToString() }) -join "`n").Trim()
    $checkedCode = $LASTEXITCODE
    $ErrorActionPreference = $prevEap
    if ($checkedCode -ne 1 -or !$checked.StartsWith('MainFloatReturn:')) {
        throw "Expected native check to reject a floating-point main: $checked"
    }
    $ErrorActionPreference = 'Continue'
    $built = ((& $compiler build $floatEntry $floatEntryExe 2>&1 | ForEach-Object { $_.ToString() }) -join "`n").Trim()
    $builtCode = $LASTEXITCODE
    $ErrorActionPreference = $prevEap
    if ($builtCode -ne 1 -or $built -cne $checked) {
        throw "Native check and build disagree on a floating-point main: $built"
    }
    $deployCases = @(
        @{ Name = 'callables'; Args = @('build', 'examples/native-checks/callables.cer'); Exit = 42; Stdout = '42'; Compiler = $compiler },
        @{ Name = 'type-aliases'; Args = @('build', 'examples/native-checks/type-aliases.cer'); Exit = 42; Stdout = '42'; Compiler = $compiler },
        @{ Name = 'inherent-impl'; Args = @('build', 'examples/native-checks/inherent-impl.cer'); Exit = 42; Stdout = '42'; Compiler = $compiler },
        @{ Name = 'inherent-alias-project'; Args = @('build-project', $aliasProject, 'audit.main'); Exit = 42; Stdout = '42'; Compiler = $compiler },
        @{ Name = 'loop-braces'; Args = @('build', 'tests/integration/loop-braces.cer'); Exit = 42; Stdout = '42'; Compiler = $compiler },
        @{ Name = 'mutual-tail'; Args = @('build', 'tests/integration/mutual-tail.cer'); Exit = 42; Stdout = '42'; Compiler = $compiler },
        @{ Name = 'remainder-assignment'; Args = @('build', 'examples/native-checks/remainder-assignment.cer'); Exit = 42; Stdout = 'ir42'; Compiler = $compiler },
        @{ Name = 'coalesce'; Args = @('build', 'examples/native-checks/coalesce.cer'); Exit = 42; Stdout = 'snf42'; Compiler = $compiler },
        @{ Name = 'string-literals'; Args = @('build', 'examples/native-checks/string-literals.cer'); Exit = 42; Stdout = ('Aÿ😀|C:\tmp\new\u{41}|row "1"' + "`r`n" + 'row 2: B λ'); Compiler = $compiler },
        @{ Name = 'queue'; Args = @('build', 'examples/data-structures/queue_demo.cer'); Exit = 42; Stdout = '' },
        @{ Name = 'project'; Args = @('build-project', 'examples/module-project', 'app.main'); Exit = 0; Stdout = '' },
        @{ Name = 'codecs'; Args = @('build', 'examples/native-codecs/main.cer'); Exit = 0; Stdout = 'native codecs ok' }
    )
    & $compiler run-native examples/native-checks/term-wire.cer
    if ($LASTEXITCODE -ne 0) { throw 'Native Term wire-format roundtrip failed' }
    & $compiler run-native examples/native-checks/term-wire-scalars.cer
    if ($LASTEXITCODE -ne 0) { throw 'Native extended Term scalar roundtrip failed' }
    foreach ($case in $deployCases) {
        $filename = $case.Name + '.exe'
        $built = Join-Path $output ('cel-build-' + $filename)
        $buildArgs = @($case.Args) + $built
        $builder = if ($case.Compiler) { $case.Compiler } else { $runtime }
        & $builder @buildArgs
        if ($LASTEXITCODE -ne 0) { throw "Native deployment build failed for $($case.Name)" }
        $deployed = Join-Path $deployment $filename
        Copy-Item -LiteralPath $built -Destination $deployed -Force
        $info = [Diagnostics.ProcessStartInfo]::new($deployed)
        $info.WorkingDirectory = $deployment
        $info.UseShellExecute = $false
        $info.CreateNoWindow = $true
        $info.RedirectStandardOutput = $true
        $info.RedirectStandardError = $true
        $info.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
        $info.Environment['PATH'] = "$env:SystemRoot\System32;$env:SystemRoot"
        $info.Environment['CEL_CLANG'] = Join-Path $deployment 'missing-clang.exe'
        $info.Environment['CEL_VALUE_RUNTIME_LIBRARY'] = Join-Path $deployment 'missing-runtime.lib'
        $process = [Diagnostics.Process]::Start($info)
        try {
            $stdout = $process.StandardOutput.ReadToEndAsync()
            $stderr = $process.StandardError.ReadToEndAsync()
            if (!$process.WaitForExit($TimeoutSeconds * 1000)) {
                $process.Kill()
                $process.WaitForExit()
                throw "Native deployment timed out for $($case.Name)"
            }
            $actual = $stdout.GetAwaiter().GetResult()
            $errors = $stderr.GetAwaiter().GetResult()
            if ($process.ExitCode -ne $case.Exit -or $actual -cne $case.Stdout -or $errors) {
                throw "Native deployment $($case.Name) exited $($process.ExitCode), stdout '$actual', stderr '$errors'"
            }
            Write-Output "PASS native deployment $($case.Name) (exit $($case.Exit))"
        }
        finally { $process.Dispose() }
    }
    foreach ($entry in @('composite_patterns', 'variant_patterns', 'literal_binary_patterns', 'sequence_patterns', 'case_guards')) {
        $exe = Join-Path $output "$entry.exe"
        & $compiler build-project examples/data-structures $entry $exe
        if ($LASTEXITCODE -ne 0) { throw "Native pattern build failed for $entry" }
        $info = [Diagnostics.ProcessStartInfo]::new($exe)
        $info.UseShellExecute = $false
        $info.CreateNoWindow = $true
        $info.RedirectStandardOutput = $true
        $process = [Diagnostics.Process]::Start($info)
        try {
            $stdout = $process.StandardOutput.ReadToEndAsync()
            if (!$process.WaitForExit($TimeoutSeconds * 1000)) {
                $process.Kill()
                $process.WaitForExit()
                throw "Native pattern execution timed out for $entry"
            }
            $printed = $stdout.GetAwaiter().GetResult()
            if ($process.ExitCode -ne 42 -or $printed -ne 'once') {
                throw "$entry returned $($process.ExitCode) and printed '$printed'"
            }
        }
        finally { $process.Dispose() }
    }
    $results | ConvertTo-Json | Set-Content (Join-Path $output 'native-results.json')
    Write-Output "Native compiler gate passed: $($cases.Count) cases, $($results.Count) executions at O0/O2"
}
finally {
    if ($null -ne $previousErrorMode) { [void][CelNativeGate.ErrorMode]::SetErrorMode($previousErrorMode) }
    $env:CEL_CLANG = $previousClang
    Pop-Location
}
