// Finite feature check. No performance measurements or full suite.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/shared-shell-check'));
fs.mkdirSync(work,{recursive:true});const input=fs.readFileSync(path.join(__dirname,'shared-shell.input.txt'),'utf8'),scenarios=[];
for(const native of [false,true]){
 const label=native?'native-service':'managed-service',directory=path.join(work,label),args=['run-project',__dirname,'shared_counter_lifecycle','--json'];if(native)args.push('--native-segments',directory);
 const r=spawnSync(path.join(root,'target/debug/cel.exe'),args,{cwd:root,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,0,r.stdout+r.stderr);
 const report=JSON.parse(r.stdout);assert(report.ok,JSON.stringify(report));assert.deepEqual(report.result.value,{variant:'Ok',value:'12'});
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend:native?'native':'managed',case:'atomic-counter-lifecycle',closedAliasesFail:true,implicitSuspension:true});
}
// Exercise a rejected binding while the read callback still owns a handle.
const rollbackInput=input.replace('drop("add").','discarded = read(), assert(false).\ndrop("add").');
assert.notEqual(rollbackInput,input);
fs.writeFileSync(path.join(work,'shell.input.txt'),rollbackInput);
for(const check of [false,true]){
 const label=check?'check':'runtime',args=['shell','--module-root',__dirname,'--json'];if(check)args.push('--check');
 const r=spawnSync(path.join(root,'target/debug/cel.exe'),args,{cwd:root,input:rollbackInput,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,0,r.stdout+r.stderr);
 const lines=r.stdout.trim().split(/\r?\n/).map(JSON.parse),requests=lines.filter(r=>r.requestId);assert.equal(requests.length,11);
 for(let i=0;i<requests.length;i++)assert.equal(requests[i].ok,check||i!==8,JSON.stringify(requests[i]));
 if(!check){
  assert.match(requests[8].diagnostics[0].message,/ExplicitTrap/);
  for(const [i,value]of [[5,'12'],[6,'15'],[7,'15'],[9,'15'],[10,true]])assert.deepEqual(requests[i].result.value,{variant:'Ok',value});
 }
 assert.deepEqual(lines.find(r=>r.event==='bindings').bindings.map(b=>b.name),check?['discarded']:[]);
 assert.equal(lines.at(-1).detail,'quit');scenarios.push({backend:'shell',mode:label,requests:requests.length,atomicCounter:true,callbacksRetainHandle:true,explicitClose:true,failedBindingDiscarded:!check});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
