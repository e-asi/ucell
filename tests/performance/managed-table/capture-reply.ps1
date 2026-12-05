param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Prefix
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
$output = [IO.Path]::GetFullPath($Prefix)
$trace = "$output.etl"
$sample = "$output.json"
if ((Test-Path -LiteralPath $trace) -or (Test-Path -LiteralPath $sample)) {
    throw 'Use a new output prefix'
}
$directory = [IO.Path]::GetDirectoryName($output)
[IO.Directory]::CreateDirectory($directory) | Out-Null
$instance = 'UCellReply' + $PID
$profile = Join-Path $PSScriptRoot 'reply-scheduler.wprp'
$previous = $env:CEL_EXPERIMENTAL_ACTOR_NATIVE_JIT
$env:CEL_EXPERIMENTAL_ACTOR_NATIVE_JIT = '0'
try {
    wpr -start "$profile!Reply" -filemode -recordtempto $directory -instancename $instance
    if ($LASTEXITCODE) { throw "WPR start failed ($LASTEXITCODE)" }
    try {
        $json = & $exe '16,18' uniform 10 quick duplicate_bag --scheduler-trace
        if ($LASTEXITCODE) { throw "Benchmark failed ($LASTEXITCODE)" }
    } finally {
        wpr -stop $trace -instancename $instance
        if ($LASTEXITCODE) { throw "WPR stop failed ($LASTEXITCODE)" }
    }
    [IO.File]::WriteAllText($sample, $json)
} finally {
    $env:CEL_EXPERIMENTAL_ACTOR_NATIVE_JIT = $previous
}
