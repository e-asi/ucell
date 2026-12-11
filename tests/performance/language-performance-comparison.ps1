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
 if(!$OutputDirectory){$OutputDirectory=Join-Path $repo ('target/language-perf-'+[DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss-fff'))}
 if(Test-Path -LiteralPath $OutputDirectory){throw 'Choose a new output directory.'}
 $out=[IO.Directory]::CreateDirectory($OutputDirectory).FullName
 $erl=(Get-Command erl -ErrorAction Stop).Source
 $erlc=(Get-Command erlc -ErrorAction Stop).Source
 [IO.Directory]::CreateDirectory((Join-Path $repo 'target/language-compare-beam')) | Out-Null
 & $erlc -o target/language-compare-beam tests/performance/erlang/compare_erlang.erl tests/performance/erlang/compare_gen_server.erl
 if($LASTEXITCODE -ne 0){throw 'Erlang compilation failed'}
 & cargo build -p cel-distributed --example shared_tcp_bench --example rust_actor_bench --example rpc_bench -p cel-eval --example actor_bench --release --locked --offline
 if($LASTEXITCODE -ne 0){throw 'Rust benchmark build failed'}
 $hashes=@{}
 $hashes['Cargo.toml']=(Get-FileHash -LiteralPath 'Cargo.toml').Hash
 foreach($source in @('Cargo.lock','src/cel-cli/Cargo.toml','src/cel-cli/src/main.rs','src/cel-distributed/examples/support/mod.rs')){$hashes[$source]=(Get-FileHash -LiteralPath $source).Hash}
 @{cooperativeIo='one bounded pre-read before poll; empty retained readiness falls through to blocking poll';schema='allocation-free small-schema checks; checked defaults materialized by construction';allocator='hybrid-small-mimalloc-v2-large-System';smallAllocationLimitBytes=512;completionCache='disabled-after-serial-regression';replyEncoding='reuse-owned-body-buffer-with-admission-error-restoration';statePatch='owned-materialization-and-small-stack-staging';nativeAllocator='libmimalloc-sys-0.1.49-with-v2-feature';rustReferenceUsesSameAllocator=$true;libraryAllocator='chosen by embedding host';workloadAndProtocol='unchanged';spin=$false} | ConvertTo-Json | Set-Content (Join-Path $out 'io-configuration.json') -Encoding utf8
 @{lto='thin';codegenUnits=1;panic='unwind';appliesTo='all Rust release binaries including cel and Rust reference';vmOperands='borrow read-only scalar and aggregate operands; clone only produced values';vmReturn='transfer ordinary return value from retiring frame';frameLayouts='checked once for admitted closed-world function set';protocolAndWorkload='unchanged'} | ConvertTo-Json | Set-Content (Join-Path $out 'codegen-configuration.json') -Encoding utf8
 @{responseCustody='owned-by-single-completion-without-Arc-allocation';requestCustody='shared-for-retriable-replies-unchanged';referenceLookup='hash-map-entry-for-insert-and-response-retirement';creditRelease='completion-consumption-drop-or-rejected-delivery';protocol='unchanged-actor-tcp-v6';workload='unchanged'} | ConvertTo-Json | Set-Content (Join-Path $out 'custody-configuration.json') -Encoding utf8
 $hashes['src/cel-distributed/src/transport_receipt.rs']=(Get-FileHash -LiteralPath 'src/cel-distributed/src/transport_receipt.rs').Hash
 @{waitOwnership='counted-active-consumers-with-try-lock-and-background-yield';waitTimeout='absolute-budget-includes-owner-lock-delay';cooperativeRead='return-after-goal-and-current-buffer-consumption-retain-readiness';nextRead='bounded-retained-ready-turn-before-poll-no-spin';vmCodePin='one-per-slice-refreshed-on-function-change';wireEncode='single-output-allocation-with-in-place-payload-and-checksum';batchReceipt='one-reusable-cell-per-producer-still-waits-each-batch';writeNotify='release-custody-before-receipt-publication';batchParameters='unchanged-no-linger';spin=$false} | ConvertTo-Json | Set-Content (Join-Path $out 'tight-configuration.json') -Encoding utf8
 @{logicalValidation='check entire shape layout, then recursive logical tags and lengths without canonical-byte allocation';members='bounded duplicate scan through 16 members; HashSet for larger types';enumLayout='checked iterator without temporary payload Vec';wireCodec='unchanged canonical bytes, padding and checksums';publicMutableShapes='rechecked on every validate_value call';smallPacketCoalescing='experiment withdrawn';workload='unchanged'} | ConvertTo-Json | Set-Content (Join-Path $out 'logical-validation.json') -Encoding utf8
 foreach($source in @('src/cel-schema/src/lib.rs','src/cel-wire/src/lib.rs','src/cel-wire/src/response.rs','src/celc-mir/src/sum_layout.rs')){$hashes[$source]=(Get-FileHash -LiteralPath $source).Hash}
 @{formalClient='original-Pending.poll-plus-completion-waker';additionalClient='Pending.wait-measured-separately';schemaDecode='reader-enforces-recursive-canonical-order-without-reencoding';schemaEncode='exact-capacity-after-checked-sizing';scalarValidation='direct-logical-tag-check';checksums='unchanged-SHA256-validated-once';wireBytes='unchanged';waitTimeout='consumes-and-cancels-local-pending-never-replays';waitFallback='completion-condvar-for-multiple-pending-or-peers';spin=$false} | ConvertTo-Json | Set-Content (Join-Path $out 'result-configuration.json') -Encoding utf8
 foreach($source in @('src/cel-distributed/src/rpc_completion.rs','src/cel-distributed/src/rpc_health.rs','src/cel-distributed/src/rpc_inbox.rs','src/cel-distributed/src/rpc_driver.rs','src/cel-distributed/src/node.rs')){$hashes[$source]=(Get-FileHash -LiteralPath $source).Hash}
 foreach($source in @('src/cel-distributed/src/rpc_credit.rs','src/cel-distributed/src/manager.rs','src/cel-distributed/src/transport_batch.rs','src/cel-distributed/src/perf.rs','src/cel-distributed/Cargo.toml','src/cel-nested-vm/src/lib.rs','src/cel-nested-vm/Cargo.toml','src/cel-eval/Cargo.toml')){$hashes[$source]=(Get-FileHash -LiteralPath $source).Hash}
 @{handoffProfile=$false;receiveDispatch='validated-frame-immediately-before-next-socket-read';receiveValidation='lease-health-credit-under-one-peer-lock-with-dequeue-session-fence';businessInbox='bounded-single-consumer-with-registered-thread-wake-after-unlock-no-spin';completion='single-result-cell-with-atomic-empty-and-abandoned-hints';completionWake='publish-after-metadata-retirement-skip-abandoned-result';nodeNames='shared-immutable-text';singleWrite='inline-frame-and-receipt';frameEnvelope='inline-fixed-array';directSubmission='idle-serial-business-pipeline-with-credit';idleSocketWrite='one-nonblocking-syscall-if-no-pending-writes';idleSocketMaxBytes=4096;partialWrite='resume-on-reactor-or-fence-on-admission-failure-never-replay';producerFallback='bounded-ordered-queue';pipelineBatchProtectionMs=2;creditAnnouncement='cumulative-coalesced-with-frame-and-byte-low-water';wire='cel-actor-tcp-v6';frameAuthentication=$false} | ConvertTo-Json | Set-Content (Join-Path $out 'handoff-configuration.json') -Encoding utf8
 $hashes['src/cel-nested-vm/src/scheduled_actor.rs']=(Get-FileHash -LiteralPath 'src/cel-nested-vm/src/scheduled_actor.rs').Hash
 @{policy='serial-blocking-receive-drives-single-peer-protocol-io';idleGraceUs=1000;activeOwner='mutex-and-seqcst-claim-handshake-with-locked-inbox-recheck';background='resumes-after-idle-grace-never-runs-guest-handler';pipeline='yield-to-background-during-existing-batch-protection';multiplePeers='background-reactor';spin=$false;profileBackgroundOverride='instrumented-build-only';creditWake='announce-predicate-false-to-true'} | ConvertTo-Json | Set-Content (Join-Path $out 'cooperative-receive.json') -Encoding utf8
 foreach($source in @('src/cel-distributed/src/rpc_wire.rs','src/cel-distributed/src/transport.rs','src/cel-distributed/src/transport_support.rs','src/cel-nested-vm/src/async_actor.rs','src/cel-nested-vm/src/owned_async.rs','src/cel-nested-vm/src/owned_async_calls.rs','src/cel-nested-vm/src/call_stack.rs','src/cel-nested-vm/src/eval.rs','src/cel-nested-vm/src/perf.rs','target/release/examples/actor_bench.exe','target/release/examples/rpc_bench.exe')){$hashes[$source]=(Get-FileHash -LiteralPath $source).Hash}
 @{protocol='cel-actor-tcp-v6';hello=3;authentication='cookie-handshake-only';encrypted=$false;frameAuthentication=$false;actorProfile=$false;note='Same workload and timing as earlier comparison; cel now sends native Actor TCP frames without per-message HMAC. Rust/Erlang plain and HMAC variants remain available.'} | ConvertTo-Json | Set-Content (Join-Path $out 'cel-transport.json') -Encoding utf8
 foreach($source in @('src/cel-distributed/examples/shared_tcp_bench.rs','src/cel-distributed/examples/rust_actor_bench.rs','src/cel-distributed/examples/rpc_bench.rs','src/cel-eval/examples/actor_bench.rs','tests/performance/erlang/compare_erlang.erl','tests/performance/erlang/compare_gen_server.erl','target/language-compare-beam/compare_erlang.beam','target/language-compare-beam/compare_gen_server.beam','src/cel-distributed/src/rpc.rs','src/cel-distributed/src/rpc_io.rs','src/cel-distributed/src/transport_reactor.rs','src/cel-eval/src/resident.rs')){$hashes[$source]=(Get-FileHash -LiteralPath $source).Hash}
 $otpInfo=@(& $erl -noshell -eval 'io:put_chars(lists:join(10,[erlang:system_info(otp_release),erlang:system_info(version),atom_to_list(erlang:system_info(emu_flavor)),integer_to_list(erlang:system_info(schedulers_online))])),halt().')
 if($LASTEXITCODE -ne 0 -or $otpInfo.Count -ne 4){throw 'Could not read Erlang runtime version'}
 $otp=@{otp=$otpInfo[0];erts=$otpInfo[1];emu=$otpInfo[2];schedulers=[int]$otpInfo[3]}
 try {
  $cpu=Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors
  $os=Get-CimInstance Win32_OperatingSystem -ErrorAction SilentlyContinue | Select-Object Caption,Version
 } catch {
  $processor=Get-ItemProperty 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name ProcessorNameString -ErrorAction SilentlyContinue
  $cpu=@{Name=([string]$processor.ProcessorNameString).Trim();NumberOfCores=$null;NumberOfLogicalProcessors=[Environment]::ProcessorCount}
  $os=@{Caption='Windows';Version=[Environment]::OSVersion.Version.ToString()}
 }
 @{startedUtc=[DateTime]::UtcNow.ToString('o');profile='release';rustc=(& rustc --version | Out-String).Trim();erlang=$otp;durationMs=$DurationMs;warmupMs=$WarmupMs;trials=$Trials;cpu=$cpu;os=$os;sourceSha256=$hashes;timing='Rust Instant; Erlang os:perf_counter(nanosecond). Native Erlang monotonic_time cached resolution was unsuitable for microsecond latencies.'} |
  ConvertTo-Json -Depth 10 | Set-Content (Join-Path $out 'environment.json') -Encoding utf8
 & .\target\release\examples\rust_actor_bench.exe --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials > (Join-Path $out 'rust-actor.jsonl')
 if($LASTEXITCODE -ne 0){throw 'Rust counter failed'}
 & $erl -noshell -pa target/language-compare-beam -s compare_erlang local -extra --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials > (Join-Path $out 'erlang-local.jsonl')
 if($LASTEXITCODE -ne 0){throw 'Erlang local counter failed'}
 & "$PSScriptRoot/erlang-counter-comparison.ps1" -DurationMs $DurationMs -WarmupMs $WarmupMs -Trials $Trials -OutputFile (Join-Path $out 'erlang-remote.log')
 Get-Content (Join-Path $out 'erlang-remote.log') | Where-Object { $_.StartsWith('{"kind":') } | Set-Content (Join-Path $out 'erlang-remote.jsonl') -Encoding utf8
 & $erl -noshell -pa target/language-compare-beam -s compare_gen_server local -extra --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials > (Join-Path $out 'erlang-gen-local.jsonl')
 if($LASTEXITCODE -ne 0){throw 'Erlang gen_server local counter failed'}
 & "$PSScriptRoot/erlang-counter-comparison.ps1" -Module compare_gen_server -DurationMs $DurationMs -WarmupMs $WarmupMs -Trials $Trials -OutputFile (Join-Path $out 'erlang-gen-remote.log')
 Get-Content (Join-Path $out 'erlang-gen-remote.log') | Where-Object { $_.StartsWith('{"kind":') } | Set-Content (Join-Path $out 'erlang-gen-remote.jsonl') -Encoding utf8
 & .\target\release\examples\actor_bench.exe --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials > (Join-Path $out 'cel-actor.jsonl')
 if($LASTEXITCODE -ne 0){throw 'cel CER counter failed'}
 foreach($language in @('rust','erlang')){[IO.File]::WriteAllText((Join-Path $out "$language-tcp.jsonl"),'')}
 for($trial=1;$trial -le $Trials;$trial++){
  $languages=if($trial%2){@('rust','erlang')}else{@('erlang','rust')}
  foreach($language in $languages){
   & .\target\release\examples\shared_tcp_bench.exe --language $language --duration-ms $DurationMs --warmup-ms $WarmupMs --trials 1 --trial-base ($trial-1) --erl $erl >> (Join-Path $out "$language-tcp.jsonl")
   if($LASTEXITCODE -ne 0){throw "$language shared TCP benchmark failed"}
  }
 }
 [IO.File]::WriteAllText((Join-Path $out 'cel-rpc.jsonl'),'')
 foreach($case in @(4,9,10)){
  & .\target\release\examples\rpc_bench.exe --case $case --duration-ms $DurationMs --warmup-ms $WarmupMs --trials $Trials >> (Join-Path $out 'cel-rpc.jsonl')
  if($LASTEXITCODE -ne 0){throw 'cel RPC echo failed'}
 }
 $rows=@()
 foreach($file in @('rust-actor','erlang-local','erlang-remote','erlang-gen-local','erlang-gen-remote','cel-actor','rust-tcp','erlang-tcp','cel-rpc')){
  $data=@(Get-Content (Join-Path $out "$file.jsonl") | ForEach-Object {$_ | ConvertFrom-Json})
  foreach($row in $data){
   if(!$row.language){$row | Add-Member -NotePropertyName language -NotePropertyValue 'cel'}
   if(!$row.case){$row | Add-Member -NotePropertyName case -NotePropertyValue ("shared-tcp-"+$row.peers+"peers-hmac"+$row.hmac)}
   $rows+=$row
  }
 }
 if($rows.Count -ne 24*$Trials){throw "Incomplete results: $($rows.Count)"}
 function Median($values){$a=@($values | Sort-Object);if($a.Count%2){return $a[[int][Math]::Floor($a.Count/2)]};return ($a[$a.Count/2-1]+$a[$a.Count/2])/2}
 $summary=@($rows | Group-Object language,kind,case | ForEach-Object {
  $g=$_.Group
  [pscustomobject]@{Language=$g[0].language;Kind=$g[0].kind;Case=$g[0].case;Peers=$g[0].peers;Window=$g[0].window_per_peer;Hmac=$g[0].hmac;Trials=$g.Count;MedianRpcPerSecond=Median $g.rpc_per_second;MinRpcPerSecond=($g.rpc_per_second | Measure-Object -Minimum).Minimum;MaxRpcPerSecond=($g.rpc_per_second | Measure-Object -Maximum).Maximum;MedianP50Us=Median $g.p50_us;MedianP95Us=Median $g.p95_us;MedianP99Us=Median $g.p99_us;Completed=($g.completed | Measure-Object -Sum).Sum}
 })
 $summary | ConvertTo-Json -Depth 8 | Set-Content (Join-Path $out 'summary.json') -Encoding utf8
 $summary | Export-Csv (Join-Path $out 'summary.csv') -NoTypeInformation -Encoding utf8
 $summary | Format-Table Language,Case,MedianRpcPerSecond,MedianP99Us -AutoSize
 Write-Output "Saved comparison: $out"
} finally {Pop-Location}
