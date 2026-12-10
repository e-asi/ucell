// Finite same-source feature verification. No throughput or full-suite run.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/anonymous-shared-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/cel.exe'),scenarios=[];
function execute(label,args,input){const r=spawnSync(binary,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,0,r.stdout+r.stderr);return r.stdout;}
for(const native of [false,true])for(const snapshot of [false,true]){
 const backend=native?'native':'managed',label=backend+(snapshot?'-snapshots':'-actors'),directory=path.join(work,label);
 const args=['run-project',__dirname,snapshot?'shared_snapshots':'shared_callbacks','--json'];if(native)args.push('--native-segments',directory);
 const report=JSON.parse(execute(label,args));assert(report.ok,JSON.stringify(report));assert.deepEqual(report.result.value,{variant:'Ok',value:snapshot?'beforeafter':'7'});assert.equal(report.stdout,snapshot?'':'shared callbacks complete');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend,case:snapshot?'actor-snapshots':'cross-actor-atomic-counter',anonymousSyntax:true,implicitSuspension:true,closedAliasesFail:true,...(snapshot?{readIsolation:true,swap:true,checkedSignedUnsignedOverflow:true}:{creatorStoppedBeforeUse:true,twoConcurrentWorkers:true,atomicIncrements:7,requestReceive:true})});
}
const input=[
 'prefix:String="saved:", callback:Fn<u64,String>=fn[prefix:String=clone(prefix)](n:u64): String -> std::time::sleep_ms(0), str_concat(prefix,std::json::stringify(std::json::unsigned(n))) end.',
 'str_push(prefix," changed").','callback(1).','callback(2).',
 'make<T>(saved:T): Fn<T,T> -> fn[saved:T](value:T): T -> std::time::sleep_ms(0), saved end.',
 'generic:Fn<String,String>=make("kept").','generic("ignored").',
 'failed=fn(n:u64): u64 -> n+1 end, assert(false).','bindings().','definitions().','quit().',
].join('\n')+'\n';fs.writeFileSync(path.join(work,'shell.input.txt'),input);
const lines=execute('shell',['shell','--json'],input).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);assert.equal(replies.length,8);
for(let i=0;i<7;i++)assert(replies[i].ok,JSON.stringify(replies[i]));assert.equal(replies[2].result.value,'saved:1');assert.equal(replies[3].result.value,'saved:2');assert.equal(replies[6].result.value,'kept');assert.equal(replies[7].ok,false);
assert(replies[7].diagnostics.some(d=>d.code==='E_RUNTIME' && d.message.includes('ExplicitTrap')),JSON.stringify(replies[7]));
assert.deepEqual(lines.find(r=>r.event==='bindings').bindings.map(b=>b.name),['prefix','callback','generic']);assert(lines.find(r=>r.event==='definitions').definitions.every(n=>!n.includes('__cel_lambda_')));assert.equal(lines.at(-1).detail,'quit');
scenarios.push({backend:'shell',requests:8,byValueAnonymousCapturesRetained:true,genericAnonymousCapture:true,failedSubmissionPreservesState:true,privateHelpersHidden:true});
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
