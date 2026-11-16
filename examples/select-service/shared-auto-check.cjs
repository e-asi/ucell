// Bounded feature verification; no throughput or full-suite measurements.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/shared-auto-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),source=path.join(__dirname,'shared_auto.cer');
const requests=['Init()','ClearFirst()','ReadSecond()','StopSecond()','Orphan()','Fail()','Orphan()','Sweep(140)',':quit'].join('\n')+'\n';
fs.writeFileSync(path.join(work,'requests.txt'),requests);const scenarios=[];
for(const native of [false,true]){
 const label=native?'native':'managed',directory=path.join(work,label),args=['serve',source,'--actor','Root'];if(native)args.push('--native-segments',directory);
 const r=spawnSync(binary,args,{cwd:root,input:requests,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,0,r.stdout+r.stderr);
 const lines=r.stdout.trim().split(/\r?\n/).map(JSON.parse);assert.equal(lines[0].event,'ready');assert.equal(lines.at(-1).reason,'quit');const replies=lines.filter(r=>r.requestId);assert.equal(replies.length,8);
 for(let i=0;i<replies.length;i++)assert.equal(replies[i].ok,i!==5,JSON.stringify(replies[i]));
 for(const i of [0,2])assert.deepEqual(replies[i].result.value,{variant:'Ok',value:'7'});
 assert.deepEqual(replies[7].result.value,{variant:'Ok',value:'140'});assert(replies[5].diagnostics.some(d=>d.code==='E_RUNTIME'));
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend:label,requests:8,creatorExit:true,twoStateAliases:true,lastOwnerStopped:true,failedTurnRecovery:true,automaticSweepPastActorCapacity:140,requestReceive:true,implicitSuspension:true});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
