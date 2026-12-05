param(
    [Parameter(Mandatory)][string]$BeforeBinary,
    [Parameter(Mandatory)][string]$BeforeWheel,
    [Parameter(Mandatory)][string]$AfterBinary,
    [Parameter(Mandatory)][string]$Output,
    [uint32]$Cpu = 16
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$out = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $out) { throw 'Use a new result file' }
$build = Join-Path $root ('target/t25-memory-layout-' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($build) | Out-Null
$sources = @{
    before = (Resolve-Path -LiteralPath $BeforeWheel).Path
    after = Join-Path $root 'src/cel-timer/src/wheel.rs'
}
$binaries = @{
    before = (Resolve-Path -LiteralPath $BeforeBinary).Path
    after = (Resolve-Path -LiteralPath $AfterBinary).Path
}
$info = [ordered]@{}
foreach ($variant in 'before','after') {
    $layoutSource = Join-Path $build "$variant.rs"
    $layoutBinary = Join-Path $build "$variant.exe"
    $text = [IO.File]::ReadAllText($sources[$variant]) + @'

fn main() {
    use std::mem::size_of;
    type Action = Box<dyn FnOnce() + Send + 'static>;
    let mut wheel = HierarchicalWheel::<Action>::new();
    let due = Instant::now();
    for _ in 0..1_000_000 {
        wheel.insert(due, Box::new(|| {}));
    }
    let slab = &wheel.nodes;
    let slots: usize = slab.chunks.iter().map(Vec::capacity).sum();
    let table_bytes = slab.chunks.capacity() * size_of::<Vec<Node<Action>>>();
    assert_eq!(wheel.len(), 1_000_000);
    println!(
        r#"{{"node_bytes":{},"wheel_bytes":{},"chunks":{},"slots":{},"chunk_table_bytes":{}}}"#,
        size_of::<Node<Action>>(), size_of::<HierarchicalWheel<Action>>(),
        slab.chunks.len(), slots, table_bytes
    );
}
'@
    [IO.File]::WriteAllText($layoutSource, $text)
    rustc --edition=2021 -C opt-level=3 $layoutSource -o $layoutBinary
    if ($LASTEXITCODE) { throw "Layout probe compilation failed for $variant" }
    $layout = & $layoutBinary | ConvertFrom-Json
    if ($LASTEXITCODE) { throw "Layout probe failed for $variant" }
    $info[$variant] = [ordered]@{
        wheel_sha256 = (Get-FileHash -LiteralPath $sources[$variant]).Hash
        binary_sha256 = (Get-FileHash -LiteralPath $binaries[$variant]).Hash
        layout = $layout
    }
}
if ($info.before.binary_sha256 -eq $info.after.binary_sha256) {
    throw 'Baseline and candidate must be distinct'
}

$rows = foreach ($trial in 1..3) {
    $sequence = if ($trial % 2) { 'before','after' } else { 'after','before' }
    foreach ($variant in $sequence) {
        $json = & $binaries[$variant] $Cpu
        if ($LASTEXITCODE) { throw "Memory measurement failed for $variant" }
        $sample = $json | ConvertFrom-Json
        if (!$sample.verified -or $sample.cpu -ne $Cpu -or $sample.batch -ne 2000 -or
            $sample.active -ne 1000000 -or $sample.callback_capture_bytes -ne 0) {
            throw "Bad memory sample from $variant"
        }
        $sample | Add-Member -NotePropertyName variant -NotePropertyValue $variant
        $sample | Add-Member -NotePropertyName trial -NotePropertyValue $trial
        $sample
    }
}
$record = [ordered]@{
    budget_bytes = 64000000
    workload = 'One TimerService with one million live zero-capture timers. Snapshot before teardown.'
    rustc = (& rustc -Vv) -join "`n"
    driver_sha256 = (Get-FileHash -LiteralPath (Join-Path $root 'src/cel-timer/examples/t25_timer_memory.rs')).Hash
    variants = $info
    samples = $rows
}
[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($out)) | Out-Null
[IO.File]::WriteAllText($out, ($record | ConvertTo-Json -Depth 8) + "`n")
$rows | Format-Table trial,variant,active,peak_commit_delta,peak_working_set_delta
