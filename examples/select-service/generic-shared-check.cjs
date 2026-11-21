// Bounded feature checks only; no throughput measurements or full suite.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/generic-shared-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),scenarios=[];
function execute(label,args,input){
 const r=spawnSync(binary,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');
 assert.ifError(r.error);assert.equal(r.status,0,r.stdout+r.stderr);return r.stdout;
}
for(const [entry,want]of [['generic_shared','retained'],['generic_shared_values','final']])for(const native of [false,true]){
 const backend=native?'native':'managed',label=entry+'-'+backend,directory=path.join(work,label),args=['run-project',__dirname,entry,'--json'];
 if(native)args.push('--native-segments',directory);
 const report=JSON.parse(execute(label,args));assert(report.ok,JSON.stringify(report));assert.equal(report.stdout,'');assert.deepEqual(report.result.value,{variant:'Ok',value:want});
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({entry,backend,exactResult:want,multiModule:true,requestReceive:true,implicitSuspension:true});
}
const input=fs.readFileSync(path.join(__dirname,'generic-shared-shell.input.txt'),'utf8');fs.writeFileSync(path.join(work,'shell.input.txt'),input);
for(const check of [false,true]){
 const label=check?'shell-check':'shell-runtime',args=['shell','--module-root',__dirname,'--json'];if(check)args.push('--check');
 const lines=execute(label,args,input).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);
 assert.equal(replies.length,8);for(let i=0;i<replies.length;i++)assert.equal(replies[i].ok,check||i!==6,JSON.stringify(replies[i]));
 if(!check)for(const i of [3,5,7])assert.deepEqual(replies[i].result.value,{variant:'Ok',value:'kept'});
 assert.deepEqual(lines.find(r=>r.event==='bindings').bindings.map(b=>b.name),check?['lost']:[]);assert.equal(lines.at(-1).detail,'quit');
 scenarios.push({backend:'shell',checkOnly:check,requests:8,genericModule:true,reloadKeepsCell:true,lastAliasDropped:true,failedSubmissionKeptOldState:!check});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
