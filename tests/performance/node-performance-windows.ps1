param(
    [ValidateRange(200,60000)][int]$DurationMs=2000,
    [ValidateRange(50,10000)][int]$WarmupMs=300,
    [ValidateRange(1,9)][int]$Trials=3,
    [string]$OutputDirectory=''
)
$ErrorActionPreference='Stop'
$repo=Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Push-Location $repo
try {
    if (!$OutputDirectory) {
        $OutputDirectory=Join-Path $repo ('target/node-perf-'+[DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss-fff'))
    }
    if (Test-Path -LiteralPath $OutputDirectory) { throw 'Choose a new output directory to preserve previous measurements.' }
    $output=[IO.Directory]::CreateDirectory($OutputDirectory).FullName
    & cargo build -p cel-distributed --example rpc_bench -p cel-eval --example actor_bench --release --locked --offline
    if ($LASTEXITCODE -ne 0) { throw 'Release benchmark build failed.' }
    $sources=@('Cargo.lock','src/cel-distributed/src/lib.rs','src/cel-distributed/src/rpc.rs','src/cel-distributed/src/rpc_io.rs','src/cel-distributed/src/rpc_health.rs','src/cel-distributed/src/rpc_credit.rs','src/cel-distributed/src/rpc_wire.rs','src/cel-distributed/src/transport_reactor.rs','src/cel-eval/src/resident.rs','src/cel-distributed/examples/rpc_bench.rs','src/cel-distributed/examples/support/mod.rs','src/cel-eval/examples/actor_bench.rs')
    $hashes=@{}
    foreach ($source in $sources) { $hashes[$source]=(Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash }
    $metadata=@{
        startedUtc=[DateTime]::UtcNow.ToString('o')
        cpu=(Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors)
        os=(Get-CimInstance Win32_OperatingSystem -ErrorAction SilentlyContinue | Select-Object Caption,Version,TotalVisibleMemorySize)
        rustc=(& rustc --version | Out-String).Trim()
        profile='release'; protocol='cel-actor-tcp-v6'; authentication='cookie-handshake-only'
        topology='same-process loopback; both endpoints and benchmark threads'
        durationMs=$DurationMs; warmupMs=$WarmupMs; trials=$Trials; sourceSha256=$hashes
        cpuAccounting='Win32 process time can under-account very short waits; use cycle counts as an auxiliary measure, not CPU percentage.'
    }
    $metadata | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $output 'environment.json') -Encoding utf8
    # Deliberately sequential: the two workloads must not compete for the CPU.
    & .\target\release\examples\rpc_bench.exe --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials > (Join-Path $output 'rpc.jsonl')
    if ($LASTEXITCODE -ne 0) { throw 'RPC benchmark failed.' }
    & .\target\release\examples\actor_bench.exe --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials > (Join-Path $output 'actor.jsonl')
    if ($LASTEXITCODE -ne 0) { throw 'CER Actor benchmark failed.' }
    $rows=@(Get-Content -LiteralPath (Join-Path $output 'rpc.jsonl') | ForEach-Object { $_ | ConvertFrom-Json })
    $rows+=@(Get-Content -LiteralPath (Join-Path $output 'actor.jsonl') | ForEach-Object { $_ | ConvertFrom-Json })
    if ($rows.Count -ne 12*$Trials) { throw 'Incomplete benchmark results.' }
    if (@($rows | Where-Object { $_.completed -le 0 }).Count) { throw 'A workload completed no requests.' }
    function Median($values) {
        $sorted=@($values | Where-Object { $null -ne $_ } | Sort-Object)
        if (!$sorted.Count) { return $null }
        if ($sorted.Count%2) { return $sorted[[int][Math]::Floor($sorted.Count/2)] }
        return ($sorted[$sorted.Count/2-1]+$sorted[$sorted.Count/2])/2
    }
    $summary=@($rows | Group-Object kind,case | ForEach-Object {
        $group=$_.Group
        [pscustomobject]@{
            Kind=$group[0].kind;Case=$group[0].case;Trials=$group.Count
            MedianRpcPerSecond=[Math]::Round((Median $group.rpc_per_second),3)
            MinRpcPerSecond=($group.rpc_per_second | Measure-Object -Minimum).Minimum
            MaxRpcPerSecond=($group.rpc_per_second | Measure-Object -Maximum).Maximum
            MedianP50Us=Median $group.p50_us
            MedianP95Us=Median $group.p95_us
            MedianP99Us=Median $group.p99_us
            WorstTrialP99Us=($group.p99_us | Measure-Object -Maximum).Maximum
            MedianPayloadMiBPerSecond=Median $group.payload_mib_per_second
            MedianWriteCallsPerRpc=Median $group.write_calls_per_rpc
            MedianCpuCyclesPerRpc=Median $group.cpu_cycles_per_rpc
            MinWorkingSetBytes=($group.rss_bytes | Measure-Object -Minimum).Minimum
            MaxWorkingSetBytes=($group.rss_bytes | Measure-Object -Maximum).Maximum
            AdmissionFull=($group.admission_full | Measure-Object -Sum).Sum
            Completed=($group.completed | Measure-Object -Sum).Sum
        }
    })
    $summary | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $output 'summary.json') -Encoding utf8
    $summary | Export-Csv -LiteralPath (Join-Path $output 'summary.csv') -NoTypeInformation -Encoding utf8
    $summary | Format-Table Case,MedianRpcPerSecond,MedianP50Us,MedianP99Us,WorstTrialP99Us -AutoSize
    Write-Output "Saved benchmark results: $output"
} finally {
    Pop-Location
}
