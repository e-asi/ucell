#Requires -Version 7.0
param([string]$OutputDirectory, [string]$BeforeExecutable, [string]$BeforeNativeExecutable)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if ($BeforeExecutable) { $BeforeExecutable = (Resolve-Path -LiteralPath $BeforeExecutable).Path }
if ($BeforeNativeExecutable) { $BeforeNativeExecutable = (Resolve-Path -LiteralPath $BeforeNativeExecutable).Path }
if ($OutputDirectory) { $OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory) }
Push-Location $repo
try {
    if (!$OutputDirectory) {
        $OutputDirectory = Join-Path $repo ('target/collection-comparison-' + [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss-fff'))
    }
    if (Test-Path -LiteralPath $OutputDirectory) { throw 'Choose a new output directory.' }
    $output = [IO.Directory]::CreateDirectory($OutputDirectory).FullName
    $erl = (Get-Command erl -CommandType Application).Source
    $erlc = (Get-Command erlc -CommandType Application).Source
    $clang = (Get-Command clang -CommandType Application).Source
    $events = cargo build --locked --release -p ucell --message-format=json
    if ($LASTEXITCODE -ne 0) { throw 'Release VM build failed' }
    $events = $events | ConvertFrom-Json
    $crates = @('ucell_nested_vm', 'ucellc_mir', 'ucellc_parser', 'ucell_allocator', 'ucellc_llvm')
    $libraryFlags = foreach ($crate in $crates) {
        $files = @($events | Where-Object {
            $_.reason -eq 'compiler-artifact' -and $_.target.name.Replace('-', '_') -eq $crate
        } | ForEach-Object { $_.filenames } | Where-Object { $_.EndsWith('.rlib') })
        if ($files.Count -ne 1) { throw "Expected one Release library for $crate" }
        '--extern'
        "$crate=$($files[0])"
    }
    $vmLibrary = $libraryFlags[1].Split('=', 2)[1]
    $dependencyDir = Split-Path -Parent $vmLibrary
    $vmBench = Join-Path $output 'ucell-bench.exe'
    $nativeBench = Join-Path $output 'ucell-native-bench.exe'
    $nativeIr = Join-Path $output 'ucell-native.ll'
    $rustBench = Join-Path $output 'rust-bench.exe'
    $sources = Join-Path $PSScriptRoot 'collections'
    rustc --edition=2021 -O -C lto=thin -C codegen-units=1 -L "dependency=$dependencyDir" @libraryFlags (Join-Path $sources 'ucell_bench.rs') -o $vmBench
    if ($LASTEXITCODE -ne 0) { throw 'VM benchmark build failed' }
    & $vmBench $nativeIr
    if ($LASTEXITCODE -ne 0) { throw 'Native benchmark IR generation failed' }
    & $clang -O2 $nativeIr (Join-Path $sources 'native_bench.c') -o $nativeBench
    if ($LASTEXITCODE -ne 0) { throw 'Native benchmark build failed' }
    rustc --edition=2021 -O -C lto=thin -C codegen-units=1 (Join-Path $sources 'rust_bench.rs') -o $rustBench
    if ($LASTEXITCODE -ne 0) { throw 'Rust benchmark build failed' }
    & $erlc -o $output (Join-Path $PSScriptRoot 'erlang/collection_compare.erl')
    if ($LASTEXITCODE -ne 0) { throw 'Erlang benchmark build failed' }

    if ($BeforeExecutable) {
        & $BeforeExecutable > (Join-Path $output 'ucell-before.csv')
        if ($LASTEXITCODE -ne 0) { throw 'Baseline VM benchmark failed' }
    }
    & $vmBench > (Join-Path $output 'ucell.csv')
    if ($LASTEXITCODE -ne 0) { throw 'VM benchmark failed' }
    if ($BeforeNativeExecutable) {
        & $BeforeNativeExecutable > (Join-Path $output 'native-before.csv')
        if ($LASTEXITCODE -ne 0) { throw 'Baseline native benchmark failed' }
    }
    & $nativeBench > (Join-Path $output 'native.csv')
    if ($LASTEXITCODE -ne 0) { throw 'Native benchmark failed' }
    & $rustBench > (Join-Path $output 'rust.csv')
    if ($LASTEXITCODE -ne 0) { throw 'Rust benchmark failed' }
    & $erl -noshell +S 1:1 -pa $output -s collection_compare main -s init stop > (Join-Path $output 'erlang.csv')
    if ($LASTEXITCODE -ne 0) { throw 'Erlang benchmark failed' }

    $implementations = @('ucell', 'native', 'rust', 'erlang')
    if ($BeforeExecutable) { $implementations += 'ucell-before' }
    if ($BeforeNativeExecutable) { $implementations += 'native-before' }
    $rows = @{}
    foreach ($implementation in $implementations) {
        $table = @{}
        foreach ($row in (Import-Csv (Join-Path $output "$implementation.csv"))) {
            $table["$($row.case)/$($row.units)"] = $row
        }
        $rows[$implementation] = $table
    }
    $summary = foreach ($size in @(512, 2048, 8192)) {
        foreach ($kernel in @('comprehend', 'manual_for', 'fold')) {
            $key = "$kernel/$size"
            foreach ($implementation in $implementations) {
                if (!$rows[$implementation].ContainsKey($key)) { throw "Missing $implementation result for $key" }
            }
            $vm = [double]$rows['ucell'][$key].median_ns
            $before = if ($BeforeExecutable) { [double]$rows['ucell-before'][$key].median_ns }
            $native = [double]$rows['native'][$key].median_ns
            $nativeBefore = if ($BeforeNativeExecutable) { [double]$rows['native-before'][$key].median_ns }
            [pscustomobject]@{
                Workload = $kernel
                Input = $size
                UcellUs = [Math]::Round($vm / 1000, 2)
                UcellBeforeUs = if ($BeforeExecutable) { [Math]::Round($before / 1000, 2) }
                UcellSpeedup = if ($BeforeExecutable) { [Math]::Round($before / $vm, 2) }
                NativeUs = [Math]::Round($native / 1000, 2)
                NativeBeforeUs = if ($BeforeNativeExecutable) { [Math]::Round($nativeBefore / 1000, 2) }
                NativeSpeedup = if ($BeforeNativeExecutable) { [Math]::Round($nativeBefore / $native, 2) }
                RustUs = [Math]::Round([double]$rows['rust'][$key].median_ns / 1000, 2)
                ErlangUs = [Math]::Round([double]$rows['erlang'][$key].median_ns / 1000, 2)
                UcellFuel = [long]$rows['ucell'][$key].fuel
            }
        }
    }
    $summary | Export-Csv -NoTypeInformation (Join-Path $output 'summary.csv')
    @{
        timestampUtc = [DateTime]::UtcNow.ToString('o')
        cpu = (Get-CimInstance Win32_Processor).Name
        os = (Get-CimInstance Win32_OperatingSystem).Caption
        rustc = (rustc --version | Out-String).Trim()
        clang = (& $clang --version | Select-Object -First 1)
        erlang = (& $erl -noshell +S 1:1 -eval 'io:format("OTP ~s, ~s, ~p", [erlang:system_info(otp_release),erlang:system_info(version),erlang:system_info(emu_flavor)]),halt().' | Out-String).Trim()
        workloadSha256 = (Get-FileHash (Join-Path $sources 'workload.cer')).Hash
        beforeSha256 = if ($BeforeExecutable) { (Get-FileHash -LiteralPath $BeforeExecutable).Hash }
        nativeBeforeSha256 = if ($BeforeNativeExecutable) { (Get-FileHash -LiteralPath $BeforeNativeExecutable).Hash }
        vmBenchSha256 = (Get-FileHash -LiteralPath $vmBench).Hash
        nativeBenchSha256 = (Get-FileHash -LiteralPath $nativeBench).Hash
    } | ConvertTo-Json | Set-Content (Join-Path $output 'environment.json')
    $summary | Format-Table -AutoSize
    Write-Output "Saved results to $output"
}
finally { Pop-Location }
