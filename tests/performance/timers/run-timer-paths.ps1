param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Output,
    [uint32]$Cpu = 16
)

$ErrorActionPreference = 'Stop'
$out = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $out) { throw 'Use a new result file' }
$exe = (Resolve-Path -LiteralPath $Executable).Path

$records = foreach ($trial in 1..3) {
    $paths = if ($trial % 2) { 'wait_registry','timer_service' } else { 'timer_service','wait_registry' }
    foreach ($path in $paths) {
        $line = & $exe $Cpu $path
        if ($LASTEXITCODE) { throw "Timer path failed for $path" }
        $sample = $line | ConvertFrom-Json
        if (!$sample.verified -or $sample.path -ne $path -or $sample.cpu -ne $Cpu -or
            $sample.requests -ne 2000 -or $sample.lower_ns.Count -ne 2000 -or $sample.upper_ns.Count -ne 2000 -or
            $sample.cancel_successes -ne 64 -or $sample.silent_discards -ne 1 -or $sample.race_probes -ne 32) {
            throw "Invalid round from $path"
        }
        $maxWidth = 0
        $indeterminate = 0
        for ($i = 0; $i -lt $sample.requests; $i++) {
            if ($sample.upper_ns[$i] -lt 0 -or $sample.lower_ns[$i] -gt $sample.upper_ns[$i]) {
                throw "Invalid lateness bounds at sample $i"
            }
            if ($sample.lower_ns[$i] -lt 0) { $indeterminate++ }
            $maxWidth = [Math]::Max($maxWidth, $sample.upper_ns[$i] - $sample.lower_ns[$i])
        }
        $rank = [int][Math]::Ceiling(0.99 * $sample.requests) - 1
        $sample | Add-Member -NotePropertyName p99_lower_ns -NotePropertyValue (@($sample.lower_ns | Sort-Object)[$rank])
        $sample | Add-Member -NotePropertyName p99_upper_ns -NotePropertyValue (@($sample.upper_ns | Sort-Object)[$rank])
        $sample | Add-Member -NotePropertyName indeterminate_early_count -NotePropertyValue $indeterminate
        $sample | Add-Member -NotePropertyName max_deadline_window_ns -NotePropertyValue $maxWidth
        $sample | Add-Member -NotePropertyName trial -NotePropertyValue $trial
        $sample
    }
}
$example = Join-Path $PSScriptRoot '../../../src/cel-nested-vm/examples/t26a_timer_paths.rs'
$record = [ordered]@{
    workload = 'Sequential real 2 ms timers, one pending long sentinel, one process per path and round'
    started_release_binary_sha256 = (Get-FileHash -LiteralPath $exe).Hash
    source_sha256 = (Get-FileHash -LiteralPath $example).Hash
    rustc = (& rustc -Vv) -join "`n"
    rounds = $records
}
[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($out)) | Out-Null
[IO.File]::WriteAllText($out, ($record | ConvertTo-Json -Depth 6) + "`n")
$records | Format-Table trial,path,requests,p99_lower_ns,p99_upper_ns,earlier_upper_ns,cancel_successes,race_cancelled,indeterminate_early_count
