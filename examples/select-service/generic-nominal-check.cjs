// Bounded generic type/Actor checks; no benchmark or full suite.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/generic-nominal-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/cel.exe'),scenarios=[];
function execute(label,args,input,status=0){const r=spawnSync(binary,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,status,r.stdout+r.stderr);return r.stdout;}
function usage(directory){const r=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(r.executions>0);assert.equal(r.fallback,false);return r.executions;}
for(const [entry,want]of [['generic_repository',{title:'kept',tags:['cer','actor']}],['generic_values','job']])for(const native of [false,true]){
 const backend=native?'native':'managed',label=entry+'-'+backend,directory=path.join(work,label),args=['run-project',__dirname,entry,'--json'];if(native)args.push('--native-segments',directory);
 const r=JSON.parse(execute(label,args));assert(r.ok,JSON.stringify(r));assert.equal(r.stdout,'');assert.equal(r.result.value.variant,'Ok');
 const value=r.result.value.value;assert.deepStrictEqual(entry==='generic_repository'?JSON.parse(value):value,want);
 scenarios.push({entry,backend,exactResult:want,executions:native?usage(directory):null,multiModule:true,implicitSuspension:true});
}
const requests=['Init("kept")','Read()','Clear()','Read()','Init("again")','Read()','Clear()',':quit'].join('\n')+'\n';fs.writeFileSync(path.join(work,'resident.input.txt'),requests);
for(const native of [false,true]){
 const backend=native?'native':'managed',label='resident-'+backend,directory=path.join(work,label),args=['serve',path.join(__dirname,'generic_resident.cer'),'--actor','Root'];if(native)args.push('--native-segments',directory);
 const lines=execute(label,args,requests).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);assert.equal(replies.length,7);assert.equal(lines.at(-1).reason,'quit');
 for(const r of replies)assert(r.ok,JSON.stringify(r));assert.deepEqual(replies[1].result.value,{variant:'Ok',value:'kept'});assert.deepEqual(replies[3].result.value,{variant:'Err',value:'missing'});assert.deepEqual(replies[5].result.value,{variant:'Ok',value:'again'});
 scenarios.push({entry:'generic_resident',backend,requests:7,actorOwnedState:true,reinitializeAfterHolderExit:true,executions:native?usage(directory):null});
}
const input=fs.readFileSync(path.join(__dirname,'generic-nominal-shell.input.txt'),'utf8');fs.writeFileSync(path.join(work,'shell.input.txt'),input);
const direct=['Put("direct")','Read()','Put("replaced")','Read()',':quit'].join('\n')+'\n';
for(const native of [false,true]){
 const backend=native?'native':'managed',label='direct-'+backend,directory=path.join(work,label),args=['serve',path.join(__dirname,'generic_resident.cer'),'--actor','Holder<String>'];if(native)args.push('--native-segments',directory);
 const lines=execute(label,args,direct).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);assert.equal(replies.length,4);assert.equal(lines[0].actor,'Holder<String>');for(const r of replies)assert(r.ok,JSON.stringify(r));
 assert.deepEqual(replies[1].result.value,{variant:'Ok',value:'direct'});assert.deepEqual(replies[3].result.value,{variant:'Ok',value:'replaced'});
 scenarios.push({entry:'Holder<String>',backend,requests:4,directGenericRoot:true,executions:native?usage(directory):null});
}
const once=JSON.parse(execute('direct-once',['run',path.join(__dirname,'generic_resident.cer'),'--actor','Holder<String>','--handler','Put','--arg','"one"','--json']));assert(once.ok,JSON.stringify(once));assert.deepEqual(once.result.value,{variant:'Ok',value:true});
scenarios.push({entry:'Holder<String>',backend:'managed',oneShotActorSelection:true});
for(const check of [false,true]){
 const label=check?'shell-check':'shell-runtime',args=['shell','--json'];if(check)args.push('--check');const lines=execute(label,args,input,check?1:0).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);
 assert.equal(replies.length,8);for(let i=0;i<replies.length;i++)assert.equal(replies[i].ok,i!==5,JSON.stringify(replies[i]));
 assert(replies[5].diagnostics.some(d=>d.code==='E_SHELL_TYPE_CHANGE'));if(!check)for(const i of [3,4,6])assert.equal(replies[i].result.value,'saved');
 assert.deepEqual(lines.find(r=>r.event==='bindings').bindings,[]);assert.equal(lines.at(-1).detail,'quit');
 scenarios.push({backend:'shell',checkOnly:check,requests:8,genericCaptureRetained:true,liveSchemaChangeRejected:true,lastAliasDropped:true});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
