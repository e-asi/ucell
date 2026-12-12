param(
    [string]$Before,
    [Parameter(Mandatory)][string]$Output,
    [ValidateSet('admit','insert','cancel','cancel-query','query','expire')][string]$Operation = 'admit',
    [switch]$ReuseSlots,
    [uint32]$Cpu = 16
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$out = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $out) { throw 'Use a new result file' }
if ($ReuseSlots -and $Operation -ne 'insert') { throw 'Slot reuse probe only measures insert' }
$build = Join-Path $root ('target/t25-single-wheel-' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($build) | Out-Null
$driver = Join-Path $PSScriptRoot 'single_wheel.rs'
$sources = [ordered]@{}
if ($Before) { $sources.before = (Resolve-Path -LiteralPath $Before).Path }
$sources.after = Join-Path $root 'src/cel-timer/src/wheel.rs'
$flags = @('--edition=2021','-C','opt-level=3','-C','codegen-units=1','-C','lto=thin')
$hashes = [ordered]@{}
foreach ($variant in $sources.Keys) {
    $wheel = $sources[$variant]
    $source = Join-Path $build "$variant.rs"
    $binary = Join-Path $build "$variant.exe"
    [IO.File]::WriteAllText($source, @"
#[path = r"$wheel"]
mod wheel;
#[path = r"$driver"]
mod driver;
fn main() { driver::run(); }
"@)
    & rustc --crate-name t25_single_wheel @flags -A dead_code $source -o $binary
    if ($LASTEXITCODE) { throw "rustc failed for $variant" }
    $hashes[$variant] = [ordered]@{
        source_sha256 = (Get-FileHash -LiteralPath $wheel).Hash
        exe_sha256 = (Get-FileHash -LiteralPath $binary).Hash
    }
}
if ($Before -and $hashes.before.exe_sha256 -eq $hashes.after.exe_sha256) {
    throw 'Baseline and candidate must be distinct'
}

$rows = foreach ($trial in 1..4) {
    $sequence = if (!$Before) { 'after' } elseif ($trial % 2) { 'before','after' } else { 'after','before' }
    foreach ($variant in $sequence) {
        $runArgs = @($Cpu, $Operation)
        if ($ReuseSlots) { $runArgs += '--reuse-slots' }
        $line = & (Join-Path $build "$variant.exe") @runArgs
        if ($LASTEXITCODE) { throw "Sample failed for $variant" }
        $sample = $line | ConvertFrom-Json
        if ($sample.requests -ne 2000 -or $sample.cpu -ne $Cpu -or $sample.operation -ne $Operation -or
            $sample.reuse_slots -ne [bool]$ReuseSlots -or -not $sample.verified) {
            throw "Bad sample from $variant"
        }
        $sample | Add-Member -NotePropertyName variant -NotePropertyValue $variant
        $sample | Add-Member -NotePropertyName trial -NotePropertyValue $trial
        $sample
    }
}
$record = [ordered]@{
    workload = 'Descending insertion deadlines in one L1 bucket. Cancels traverse handles in reverse. Expiry advances simulated time and delivers one timer per call.'
    operation = $Operation
    reuse_slots = [bool]$ReuseSlots
    rustc = (& rustc -Vv) -join "`n"
    flags = $flags
    driver_sha256 = (Get-FileHash -LiteralPath $driver).Hash
    binaries = $hashes
    samples = $rows
}
[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($out)) | Out-Null
[IO.File]::WriteAllText($out, ($record | ConvertTo-Json -Depth 6) + "`n")
$rows | Format-Table trial,variant,cpu,requests,ns_per_request,verified
