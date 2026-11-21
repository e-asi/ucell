param(
 [int]$DurationMs=2000,[int]$WarmupMs=300,[int]$Trials=3,
 [ValidateSet('compare_erlang','compare_gen_server')][string]$Module='compare_erlang',
 [string]$OutputFile='target/erlang-remote-counter.jsonl'
)
$ErrorActionPreference='Stop'
$erl=(Get-Command erl -ErrorAction Stop).Source
$root=Split-Path -Parent (Split-Path -Parent $erl)
$epmd=@(Get-ChildItem -LiteralPath $root -Filter epmd.exe -Recurse -File)[0].FullName
$oldPort=$env:ERL_EPMD_PORT;$oldAddress=$env:ERL_EPMD_ADDRESS;$oldDump=$env:ERL_CRASH_DUMP
$listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$listener.Start()
$port=$listener.LocalEndpoint.Port;$listener.Stop()
$env:ERL_EPMD_PORT=$port.ToString();$env:ERL_EPMD_ADDRESS='127.0.0.1'
$env:ERL_CRASH_DUMP=(Join-Path (Resolve-Path target) 'erlang-comparison-crash.dump')
try {
 & $epmd -port $port -address 127.0.0.1 -daemon
 if($LASTEXITCODE -ne 0){throw 'Private epmd startup failed'}
 $name='ucell_compare_'+[guid]::NewGuid().ToString('N')+'@127.0.0.1'
 & $erl -noshell -name $name -setcookie ucell_comparison_only -pa target/language-compare-beam -s $Module remote -extra --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials > $OutputFile
 if($LASTEXITCODE -ne 0){throw 'Native Erlang distribution benchmark failed'}
} finally {
 for($attempt=0;$attempt -lt 10;$attempt++){
  & $epmd -port $port -kill 2>&1 | Out-Null
  if($LASTEXITCODE -eq 0){break}
  Start-Sleep -Milliseconds 100
 }
 $env:ERL_EPMD_PORT=$oldPort;$env:ERL_EPMD_ADDRESS=$oldAddress;$env:ERL_CRASH_DUMP=$oldDump
}
