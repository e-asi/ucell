param(
    [ValidateRange(1, 32768)][int]$Items = 8192,
    [ValidateRange(100, 10000)][int]$Calls = 1024,
    [ValidateRange(1, 16384)][int[]]$SchedulerBudgets = @(16),
    [string]$BeforeStackless = '',
    [string]$OutputDirectory = '',
    [ValidateRange(0, 16384)][int[]]$NativeSliceBudgets = @()
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
Push-Location $root
try {
    if (!$OutputDirectory) { $OutputDirectory = "target/hosted-bench-$([guid]::NewGuid().ToString('N'))" }
    if (Test-Path -LiteralPath $OutputDirectory) { throw "Output directory already exists: $OutputDirectory" }
    $out = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
    cargo build --release --locked -p ucellc --bin ucellc
    if ($LASTEXITCODE) { throw 'Build ucellc failed' }
    cargo build --release --locked -p ucell-vm-actor-bridge-demo --example actor-host-bench
    if ($LASTEXITCODE) { throw 'Build hosted benchmark failed' }
    cargo build --release --locked -p cer-native-upgrade --example actor-sync-host-bench
    if ($LASTEXITCODE) { throw 'Build synchronous hosted benchmark failed' }
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cargo metadata failed' }
    $compiler = Join-Path $metadata.target_directory 'release/ucellc.exe'
    $worker = Join-Path $metadata.target_directory 'release/examples/actor-host-bench.exe'
    $syncWorker = Join-Path $metadata.target_directory 'release/examples/actor-sync-host-bench.exe'
    # Fixed signing seed used only for these local benchmark packages.
    $key = Join-Path $out 'benchmark.key'
    [IO.File]::WriteAllBytes($key, [byte[]](@(83) * 32))
    $source = Join-Path $PSScriptRoot 'worker.cer'
    foreach ($version in 1,2) {
        $build = Join-Path $out "v$version"
        & $compiler actor-stackless-llvm-build $source Worker $version $build
        if ($LASTEXITCODE) { throw "Build Actor v$version failed" }
        $sign = @('actor-arb-sign', $source, 'Worker', $version, 'stackless', $build,
            (Join-Path $build 'actor-stackless.dll'), 'x86_64-pc-windows-msvc', 'LOCAL-HOSTED-BENCHMARK',
            $key, $version, (Join-Path $out "worker-v$version.arb"))
        & $compiler @sign
        if ($LASTEXITCODE) { throw "Sign Actor v$version failed" }

        $sync = Join-Path $out "sync-v$version"
        & $compiler actor-llvm-generate $source Worker $version $sync
        if ($LASTEXITCODE) { throw "Generate synchronous Actor v$version failed" }
        $syncTarget = Join-Path $out 'sync-build'
        cargo build --release --manifest-path (Join-Path $sync 'Cargo.toml') --target-dir $syncTarget
        if ($LASTEXITCODE) { throw "Build synchronous Actor v$version failed" }
        $manifest = Get-Content (Join-Path $sync 'Cargo.toml') -Raw
        $library = [regex]::Match($manifest, '(?m)^name\s*=\s*"([^"]+)"').Groups[1].Value
        $dll = Join-Path $sync 'actor.dll'
        Copy-Item -LiteralPath (Join-Path $syncTarget "release/$library.dll") -Destination $dll
        $signSync = @('actor-arb-sign', $source, 'Worker', $version, 'sync', $sync,
            $dll, 'x86_64-pc-windows-msvc', 'LOCAL-HOSTED-BENCHMARK',
            $key, $version, (Join-Path $out "sync-v$version.arb"))
        & $compiler @signSync
        if ($LASTEXITCODE) { throw "Sign synchronous Actor v$version failed" }
    }
    & erlc -o $out (Join-Path $PSScriptRoot 'hosted_bench.erl')
    if ($LASTEXITCODE) { throw 'Compile Erlang benchmark failed' }
    $before = if ($BeforeStackless) { (Resolve-Path -LiteralPath $BeforeStackless).Path }
    $rows = foreach ($budget in $SchedulerBudgets) {
        if ($before) {
            $beforeArgs = @((Join-Path $before 'worker-v1.arb'), (Join-Path $before 'worker-v2.arb'),
                (Join-Path $out "cache-before-$budget"), $Items, $Calls, $budget)
            $oldRows = & $worker @beforeArgs
            if ($LASTEXITCODE) { throw "Baseline stackless benchmark failed at budget $budget" }
            $oldRows | Where-Object { $_ -like 'ucell_actor_stackless_*' } | ForEach-Object {
                "$budget," + ($_ -replace '^ucell_actor_stackless_', 'ucell_actor_stackless_before_')
            }
        }
        $arguments = @((Join-Path $out 'worker-v1.arb'), (Join-Path $out 'worker-v2.arb'),
            (Join-Path $out "cache-$budget"), $Items, $Calls, $budget)
        $newRows = & $worker @arguments
        if ($LASTEXITCODE) { throw "Hosted ucell benchmark failed at budget $budget" }
        $newRows | Select-Object -Skip 1 | ForEach-Object { "$budget,$_" }
    }
    if ($NativeSliceBudgets.Count) {
        foreach ($mode in 'native', 'mixed') {
            $tuningRows = foreach ($budget in $SchedulerBudgets) {
                foreach ($steps in $NativeSliceBudgets) {
                    $arguments = @((Join-Path $out 'worker-v1.arb'), (Join-Path $out 'worker-v2.arb'),
                        (Join-Path $out "cache-$budget"), $Items, $Calls, $budget, $mode, $steps)
                    $sample = & $worker @arguments
                    if ($LASTEXITCODE) { throw "Hosted $mode benchmark failed at $budget/$steps" }
                    "$budget,$steps,$($sample[1])"
                }
            }
            @("scheduler_budget,native_steps,$($sample[0])"; $tuningRows) |
                Set-Content -LiteralPath (Join-Path $out "$mode-slices.csv")
        }
    }
    $syncArgs = @((Join-Path $out 'sync-v1.arb'), (Join-Path $out 'sync-v2.arb'),
        (Join-Path $out 'sync-cache'), $Items, $Calls)
    $syncRows = & $syncWorker @syncArgs
    if ($LASTEXITCODE) { throw 'Hosted synchronous ucell benchmark failed' }
    $erlang = & erl -noshell +S 2:2 -pa $out -s hosted_bench main -extra $Items $Calls
    if ($LASTEXITCODE) { throw 'Hosted Erlang benchmark failed' }
    & erl -noshell +S 2:2 -eval 'io:format("~s~p~n",[erlang:system_info(system_version),erlang:system_info(os_monotonic_time_source)]), halt().' |
        Set-Content -LiteralPath (Join-Path $out 'erlang-clock.txt')
    if ($LASTEXITCODE) { throw 'Record Erlang clock failed' }
    @('scheduler_budget,backend,items,calls,requests_per_second,p50_us,p95_us,p99_us';
        $rows; ($syncRows + $erlang | ForEach-Object { ",$_" })) |
        Set-Content -LiteralPath (Join-Path $out 'comparison.csv')
    Get-Content -LiteralPath (Join-Path $out 'comparison.csv')
}
finally {
    Pop-Location
}
