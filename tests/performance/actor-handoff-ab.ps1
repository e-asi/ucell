param(
 [Parameter(Mandatory=$true)][string]$BeforeExecutable,
 [string]$AfterExecutable='target/release/examples/actor_bench.exe',
 [ValidateRange(200,60000)][int]$DurationMs=2000,
 [ValidateRange(50,10000)][int]$WarmupMs=300,
 [ValidateRange(1,9)][int]$Trials=3,
 [ValidateRange(0,10)][int]$BenchmarkCase=0,
 [switch]$BlockingOnly,
 [string]$OutputDirectory=''
)
$ErrorActionPreference='Stop'
$repo=Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Push-Location $repo
try {
 if($BlockingOnly -and $BenchmarkCase){throw 'BlockingOnly and BenchmarkCase select different workloads'}
 $before=(Resolve-Path -LiteralPath $BeforeExecutable).Path
 $after=(Resolve-Path -LiteralPath $AfterExecutable).Path
 if(!$OutputDirectory){$OutputDirectory=Join-Path $repo ('target/actor-handoff-ab-'+[DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss-fff'))}
 if(Test-Path -LiteralPath $OutputDirectory){throw 'Choose a new output directory.'}
 $out=[IO.Directory]::CreateDirectory($OutputDirectory).FullName
 @{startedUtc=[DateTime]::UtcNow.ToString('o');durationMs=$DurationMs;warmupMs=$WarmupMs;trials=$Trials;beforeSha256=(Get-FileHash -LiteralPath $before).Hash;afterSha256=(Get-FileHash -LiteralPath $after).Hash;protocol='ucell-actor-tcp-v6';authentication='cookie-handshake-only';method='Alternate before/after ordering by round; fresh process per version per round.';benchmarkCase=$BenchmarkCase;blockingOnly=$BlockingOnly.IsPresent;workload=$(if($BlockingOnly){'same typed remote Counter using Pending.wait'}elseif($BenchmarkCase){'selected Actor TCP echo case'}else{'original local and remote Counter'})} |
  ConvertTo-Json | Set-Content (Join-Path $out 'environment.json') -Encoding utf8
 $rows=@()
 for($round=1;$round -le $Trials;$round++){
  $versions=if($round%2){@('before','after')}else{@('after','before')}
  foreach($version in $versions){
   $exe=if($version -eq 'before'){$before}else{$after}
   $benchArgs=@('--duration-ms',$DurationMs,'--warmup-ms',$WarmupMs,'--trials',1)
   if($BenchmarkCase){$benchArgs+=@('--case',$BenchmarkCase)}
   if($BlockingOnly){$benchArgs+=@('--blocking-only',1)}
   $output=& $exe @benchArgs
   if($LASTEXITCODE -ne 0){throw "$version benchmark failed"}
   foreach($line in $output){
    $row=$line | ConvertFrom-Json
    if($version -eq 'after' -and ($row.actor_profile -or $row.handoff_profile)){throw 'Instrumented build cannot be a formal A/B result.'}
    $row | Add-Member -NotePropertyName version -NotePropertyValue $version
    $row | Add-Member -NotePropertyName round -NotePropertyValue $round
    $rows+=$row
   }
  }
 }
 $rowsPerRun=if($BenchmarkCase -or $BlockingOnly){1}else{2}
 if($rows.Count -ne $Trials*2*$rowsPerRun){throw 'Incomplete paired results'}
 $rows | ForEach-Object {$_ | ConvertTo-Json -Depth 5 -Compress} | Set-Content (Join-Path $out 'actor.jsonl') -Encoding utf8
 function Median($values){$a=@($values | Sort-Object);if($a.Count%2){return $a[[int][Math]::Floor($a.Count/2)]};return ($a[$a.Count/2-1]+$a[$a.Count/2])/2}
 $summary=@($rows | Group-Object version,case | ForEach-Object {
  $g=$_.Group
  [pscustomobject]@{Version=$g[0].version;Case=$g[0].case;Trials=$g.Count;MedianRpcPerSecond=Median $g.rpc_per_second;MinRpcPerSecond=($g.rpc_per_second | Measure-Object -Minimum).Minimum;MaxRpcPerSecond=($g.rpc_per_second | Measure-Object -Maximum).Maximum;MedianP99Us=Median $g.p99_us;Completed=($g.completed | Measure-Object -Sum).Sum}
 })
 $summary | ConvertTo-Json | Set-Content (Join-Path $out 'summary.json') -Encoding utf8
 $summary | Export-Csv (Join-Path $out 'summary.csv') -NoTypeInformation -Encoding utf8
 $summary | Format-Table -AutoSize
} finally {Pop-Location}
