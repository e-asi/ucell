param(
    [string]$Clang = $env:UCELL_CLANG,
    [ValidateRange(1, 300)][int]$TimeoutSeconds = 10
)
$ErrorActionPreference = 'Stop'
$previousClang = $env:UCELL_CLANG
$previousErrorMode = $null
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    # Expected llvm.trap cases must terminate without Windows crash dialogs
    # or WER interaction. The child inherits this process error mode.
    if (-not ('UcellNativeGate.ErrorMode' -as [type])) {
        Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
namespace UcellNativeGate {
    public static class ErrorMode {
        [DllImport("kernel32.dll")]
        public static extern uint SetErrorMode(uint mode);
    }
}
'@
    }
    $previousErrorMode = [UcellNativeGate.ErrorMode]::SetErrorMode(2)
    [void][UcellNativeGate.ErrorMode]::SetErrorMode($previousErrorMode -bor 2)
    if ([string]::IsNullOrWhiteSpace($Clang)) { $Clang = 'clang' }
    $clangPath = (Get-Command $Clang -CommandType Application -ErrorAction Stop).Source
    $env:UCELL_CLANG = $clangPath
    & $clangPath --version
    if ($LASTEXITCODE -ne 0) { throw 'Cannot run Clang' }
    & ./scripts/compiler-smoke-windows.ps1

    $metadataJson = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate build artifacts' }
    $metadata = $metadataJson | ConvertFrom-Json
    $compiler = Join-Path $metadata.target_directory 'debug/ucellc.exe'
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
        & $compiler emit-llvm (Join-Path examples/native-checks $case.source) (Join-Path $output "$name.ll")
        if ($LASTEXITCODE -ne 0) { throw "Native fixture emission failed: $name" }
        $cases += @{ Name = $name; Exit = [int]$case.exit }
    }
    $results = @()
    foreach ($case in $cases) {
        foreach ($level in @(0, 2)) {
            $exe = Join-Path $output ($case.Name + "-O$level.exe")
            & $clangPath -x ir "-O$level" (Join-Path $output ($case.Name + '.ll')) -o $exe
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
    # Exercise the public build command and explicit UCELL_CLANG path too.
    $hello = Join-Path $output 'hello-cli.exe'
    & $compiler build examples/hello/main.cer $hello
    if ($LASTEXITCODE -ne 0) { throw 'ucellc build failed with UCELL_CLANG' }
    $results | ConvertTo-Json | Set-Content (Join-Path $output 'native-results.json')
    Write-Output "Native compiler gate passed: $($cases.Count) cases, $($results.Count) executions at O0/O2"
}
finally {
    if ($null -ne $previousErrorMode) { [void][UcellNativeGate.ErrorMode]::SetErrorMode($previousErrorMode) }
    $env:UCELL_CLANG = $previousClang
    Pop-Location
}
