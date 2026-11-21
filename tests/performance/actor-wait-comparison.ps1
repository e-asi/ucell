param(
 [string]$Executable='target/release/examples/actor_bench.exe',
 [ValidateRange(200,60000)][int]$DurationMs=2000,
 [ValidateRange(50,10000)][int]$WarmupMs=300,
 [ValidateRange(1,9)][int]$Trials=3,
 [Parameter(Mandatory=$true)][string]$OutputDirectory
)
$ErrorActionPreference='Stop'
Push-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
try {
 if(Test-Path -LiteralPath $OutputDirectory){throw 'Choose a new output directory'}
 $out=[IO.Directory]::CreateDirectory($OutputDirectory).FullName
 $exe=(Resolve-Path -LiteralPath $Executable).Path
 @{startedUtc=[DateTime]::UtcNow.ToString('o');executableSha256=(Get-FileHash -LiteralPath $exe).Hash;durationMs=$DurationMs;warmupMs=$WarmupMs;trials=$Trials;workload='same typed remote Counter; only client waiting API differs';method='alternating fresh processes; original poll+waker versus consuming Pending.wait';formalMatrixMember=$false} | ConvertTo-Json | Set-Content (Join-Path $out 'environment.json') -Encoding utf8
 $rows=@()
 for($round=1;$round -le $Trials;$round++){
  $modes=if($round%2){@('poll','blocking')}else{@('blocking','poll')}
  foreach($mode in $modes){
   $benchArgs=@('--remote-only',1,'--duration-ms',$DurationMs,'--warmup-ms',$WarmupMs,'--trials',1)
   if($mode -eq 'blocking'){$benchArgs+=@('--blocking-only',1)}
   $output=@(& $exe @benchArgs)
   if($LASTEXITCODE -ne 0 -or $output.Count -ne 1){throw "Incomplete $mode result"}
   $row=$output[0]|ConvertFrom-Json
   $expected=if($mode -eq 'blocking'){'remote-resident-blocking'}else{'remote-resident'}
   if($row.case -ne $expected -or $row.actor_profile -or $row.handoff_profile){throw 'Unexpected benchmark mode/build'}
   $row|Add-Member -NotePropertyName mode -NotePropertyValue $mode
   $row|Add-Member -NotePropertyName round -NotePropertyValue $round
   $rows+=$row
  }
 }
 $rows|ForEach-Object{$_|ConvertTo-Json -Compress}|Set-Content (Join-Path $out 'actor.jsonl') -Encoding utf8
 function Median($values){$a=@($values|Sort-Object);if($a.Count%2){return $a[[int][Math]::Floor($a.Count/2)]};return ($a[$a.Count/2-1]+$a[$a.Count/2])/2}
 $summary=@($rows|Group-Object mode|ForEach-Object{
  $g=$_.Group
  [pscustomobject]@{Mode=$g[0].mode;Trials=$g.Count;MedianRpcPerSecond=Median $g.rpc_per_second;MinRpcPerSecond=($g.rpc_per_second|Measure-Object -Minimum).Minimum;MaxRpcPerSecond=($g.rpc_per_second|Measure-Object -Maximum).Maximum;MedianP99Us=Median $g.p99_us;Completed=($g.completed|Measure-Object -Sum).Sum}
 })
 $summary|ConvertTo-Json|Set-Content (Join-Path $out 'summary.json') -Encoding utf8
 $summary|Export-Csv (Join-Path $out 'summary.csv') -NoTypeInformation -Encoding utf8
 $summary|Format-Table -AutoSize
}finally{Pop-Location}
