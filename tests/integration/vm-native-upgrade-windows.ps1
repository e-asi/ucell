param([string]$Clang = $env:UCELL_CLANG)
$ErrorActionPreference = 'Stop'
$previousClang = $env:UCELL_CLANG
Push-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
try {
    if ([string]::IsNullOrWhiteSpace($Clang)) { $Clang = 'clang' }
    $env:UCELL_CLANG = (Get-Command $Clang -CommandType Application -ErrorAction Stop).Source
    & cargo build --locked -p ucellc -p ucell-vm-actor-bridge-demo --bins
    if ($LASTEXITCODE -ne 0) { throw 'Compiler/native VM demo build failed' }
    $metadataJson = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate native artifacts' }
    $metadata = $metadataJson | ConvertFrom-Json
    $compiler = Join-Path $metadata.target_directory 'debug/ucellc.exe'
    $demo = Join-Path $metadata.target_directory 'debug/native_hot_upgrade.exe'
    # Deliberately exercise spaces in the Windows DEF/linker paths.
    $root = Join-Path $metadata.target_directory ('native actor smoke/' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $root -Force | Out-Null
    $v1 = Join-Path $root 'v1'
    $v2 = Join-Path $root 'v2'
    $migration = Join-Path $root 'code-change'
    & $compiler actor-stackless-llvm-build examples/vm-actor-bridge/program.cer Counter 1 $v1
    if ($LASTEXITCODE -ne 0) { throw 'Native Counter v1 build failed' }
    & $compiler actor-stackless-llvm-build examples/vm-actor-bridge/program-v2.cer Counter 2 $v2
    if ($LASTEXITCODE -ne 0) { throw 'Native Counter v2 build failed' }
    & $compiler actor-stackless-llvm-build examples/vm-actor-bridge/program-code-change.cer Counter 2 $migration
    if ($LASTEXITCODE -ne 0) { throw 'Native Counter code_change build failed' }

    $info = [Diagnostics.ProcessStartInfo]::new($demo)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    # ProcessStartInfo.ArgumentList only exists on .NET Core / PowerShell 7.
    # Build a quoted command line so this gate also runs on Windows
    # PowerShell 5.1, while still exercising paths that contain spaces.
    $arguments = @($compiler, $v1, $v2, (Join-Path $root 'run'), $migration)
    $info.Arguments = ($arguments | ForEach-Object {
        '"' + ($_ -replace '"', '\"') + '"'
    }) -join ' '
    $process = [Diagnostics.Process]::Start($info)
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    try {
        if (!$process.WaitForExit(30000)) {
            $process.Kill($true)
            $process.WaitForExit()
            throw 'Native Actor hot-upgrade timed out'
        }
        $outputText = $stdout.GetAwaiter().GetResult()
        $errorText = $stderr.GetAwaiter().GetResult()
        $outputText | Set-Content (Join-Path $root 'demo.stdout.log')
        $errorText | Set-Content (Join-Path $root 'demo.stderr.log')
        Write-Output $outputText
        if ($process.ExitCode -ne 0) {
            throw "Native Actor hot-upgrade failed: $($process.ExitCode): $errorText (logs in $root)"
        }
    }
    finally { $process.Dispose() }
    Write-Output "Native VM upgrade passed; development-key artifacts: $root"
}
finally {
    $env:UCELL_CLANG = $previousClang
    Pop-Location
}
