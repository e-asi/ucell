#Requires -Version 7.0
param([ValidateRange(1, 120)][int]$TimeoutSeconds = 10)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    & cargo build --locked -q -p ucell
    if ($LASTEXITCODE -ne 0) { throw 'Dynamic CLI build failed' }
    $metadataJson = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate dynamic CLI' }
    $metadata = $metadataJson | ConvertFrom-Json
    $script:runtimeCli = Join-Path $metadata.target_directory 'debug/ucell.exe'
    $script:checks = 0
    function Assert-Equal($actual, $expected, [string]$label) {
        if ($actual -cne $expected) { throw "${label}: expected [$expected], got [$actual]" }
    }
    function Invoke-Dynamic([string[]]$Arguments, [string]$InputText = '') {
        $info = [Diagnostics.ProcessStartInfo]::new($script:runtimeCli)
        $info.UseShellExecute = $false
        $info.CreateNoWindow = $true
        $info.RedirectStandardInput = $true
        $info.RedirectStandardOutput = $true
        $info.RedirectStandardError = $true
        $info.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
        $info.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
        foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
        $process = [Diagnostics.Process]::Start($info)
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        try {
            $process.StandardInput.Write($InputText)
            $process.StandardInput.Close()
            if (!$process.WaitForExit($TimeoutSeconds * 1000)) {
                $process.Kill($true)
                $process.WaitForExit()
                throw "Dynamic CLI timed out: $Arguments"
            }
            $text = $stdout.GetAwaiter().GetResult()
            $errors = $stderr.GetAwaiter().GetResult()
            if ($process.ExitCode -ne 0 -or $errors.Length -ne 0) {
                throw "Dynamic CLI failed ($($process.ExitCode)): $Arguments`n$text`n$errors"
            }
            $records = @($text -split '\r?\n' | Where-Object { $_.Length -gt 0 } | ConvertFrom-Json)
            foreach ($record in $records) {
                if ($record.PSObject.Properties['ok']) {
                    Assert-Equal $record.ok $true 'Execution succeeded'
                    Assert-Equal $record.checkedOnly $false 'Executed rather than checked only'
                }
            }
            $script:checks++
            return $records
        }
        finally { $process.Dispose() }
    }
    function Invoke-Source([string]$Source) {
        $records = @(Invoke-Dynamic @('run', $Source, '--json', '--timeout-ms', '3000'))
        Assert-Equal $records.Count 1 "Single result for $Source"
        return $records[0]
    }
    $cases = @(
        @{ Source = 'examples/async-control/main.cer'; Type = 'String'; Value = 'branch!'; Stdout = '' },
        @{ Source = 'examples/async-calls/main.cer'; Type = 'String'; Value = 'hello!done'; Stdout = '-3relay=hello;leaf;17unit;sync;' },
        @{ Source = 'examples/local-actors/main.cer'; Type = 'u64'; Value = '7'; Stdout = 'add;7' },
        @{ Source = 'examples/generic-owned/main.cer'; Type = 'u64'; Value = '10'; Stdout = "owned generics`n1" },
        @{ Source = 'examples/collections/evaluation-order.cer'; Type = 'i64'; Value = '0'; Stdout = "12i:11`n" },
        @{ Source = 'examples/collections/embedded-nul.cer'; Type = 'i64'; Value = '0'; Stdout = "A`0B" },
        @{ Source = 'examples/user-types/main.cer'; Type = 'i64'; Value = '0'; Stdout = '42' },
        @{ Source = 'examples/user-types/field-order.cer'; Type = 'i64'; Value = '0'; Stdout = '21' }
    )
    foreach ($case in $cases) {
        $record = Invoke-Source $case.Source
        Assert-Equal $record.result.type $case.Type $case.Source
        Assert-Equal $record.result.value $case.Value $case.Source
        Assert-Equal $record.stdout $case.Stdout "Output for $($case.Source)"
    }
    foreach ($case in @(@{ File = 'main'; Value = '40' }, @{ File = 'post'; Value = '78' })) {
        $record = Invoke-Source "examples/receive-ref/$($case.File).cer"
        Assert-Equal $record.result.value.variant 'Ok' 'Ref response'
        Assert-Equal $record.result.value.value.variant 'Some' 'Ref delivery'
        Assert-Equal $record.result.value.value.value $case.Value 'Ref payload/FIFO'
    }
    $record = Invoke-Source 'examples/receive-ref/timeout.cer'
    Assert-Equal $record.result.value.poll.value.variant 'None' 'Immediate receive timeout'
    Assert-Equal $record.result.value.reply.value.value '9' 'Late reply remains receivable'
    $record = Invoke-Source 'examples/async-inference/main.cer'
    Assert-Equal $record.result.value.variant 'Ok' 'Inferred async result'
    Assert-Equal $record.result.value.value.text 'inferred' 'Owned async payload'
    Assert-Equal $record.stdout '5' 'Nested async output'

    foreach ($case in @(@{ Handler = 'Normal'; Variant = 'Stopped' }, @{ Handler = 'Fault'; Variant = 'Failed' })) {
        $record = @(Invoke-Dynamic @('run', 'examples/actor-lifecycle/monitor.cer', '--actor', 'Observer', '--handler', $case.Handler, '--json', '--timeout-ms', '3000'))[0]
        Assert-Equal $record.result.value.variant $case.Variant 'Actor monitor/down'
    }
    foreach ($case in @(@{ Handler = 'Normal'; Variant = 'Stopped' }, @{ Handler = 'Abnormal'; Variant = 'Failed' })) {
        $record = @(Invoke-Dynamic @('run', 'examples/actor-lifecycle/trap-exit.cer', '--actor', 'Observer', '--handler', $case.Handler, '--json', '--timeout-ms', '3000'))[0]
        Assert-Equal $record.result.value.reason.variant $case.Variant 'Trapped Actor exit'
    }
    $record = @(Invoke-Dynamic @('run-project', 'examples/async-control/project', 'app.main', '--json'))[0]
    Assert-Equal $record.result.value '9' 'Imported async loop'
    $records = @(Invoke-Dynamic @('shell', '--json', '--timeout-ms', '3000') (Get-Content examples/shell/async-control.txt -Raw -Encoding utf8))
    $submissions = @($records | Where-Object { $_.PSObject.Properties['requestId'] })
    Assert-Equal $submissions[-1].result.value '12' 'Shell loop state'
    Assert-Equal $submissions[-2].result.value 'kept!branch' 'Shell state across awaits'
    $inputText = "Add(5)`nGet()`nDelayed(2)`nGet()`nQuit()`n"
    $records = @(Invoke-Dynamic @('serve', 'examples/resident-service/main.cer', '--actor', 'Counter', '--json', '--timeout-ms', '3000') $inputText)
    $replies = @($records | Where-Object { $_.PSObject.Properties['requestId'] })
    Assert-Equal $replies.Count 5 'Resident replies'
    Assert-Equal ($replies[0..3].result.value -join ',') '5,5,7,7' 'Resident state and timer'
    Assert-Equal $records[-1].reason 'actor_stopped' 'Explicit Actor shutdown'
    $global:LASTEXITCODE = 0
    Write-Output "Dynamic gate passed: $script:checks processes; values, output, Ref FIFO, timers, lifecycle, Shell and resident state"
}
finally { Pop-Location }
