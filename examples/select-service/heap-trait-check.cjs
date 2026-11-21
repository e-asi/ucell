// Finite service/type checks only. No benchmarks and no full suite.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/heap-trait-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),scenarios=[];
function execute(label,args,input,status=0,tool=binary){const r=spawnSync(tool,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,status,r.stdout+r.stderr);return r.stdout;}
function nativeUsage(directory,label){const u=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(u.executions>0);assert.equal(u.fallback,false);fs.writeFileSync(path.join(work,label+'.usage.json'),JSON.stringify(u,null,2)+'\n');return u.executions;}
for(const native of [false,true])for(const [name,argument,want]of [['default',null,{variant:'Ok',value:'10'}],['arguments','[7,8]',{variant:'Ok',value:'15'}],['object','{}',{variant:'Err',value:'array required'}]]){
 const backend=native?'native':'managed',label='service-'+name+'-'+backend,directory=path.join(work,'service-native'),args=['run-project',__dirname,'heap_service','--json'];if(native)args.push('--native-segments',directory);if(argument!==null)args.push('--',argument);
 const r=JSON.parse(execute(label,args));assert(r.ok,JSON.stringify(r));assert.deepEqual(r.result.value,want);assert.equal(r.stdout,'');scenarios.push({case:name,backend,multiModule:true,traitBounds:true,recursiveHeap:true,result:want,executions:native?nativeUsage(directory,label):null});
}
const requests=['Load("[2,3,5]")','Score()','Load("[1,\\"bad\\"]")','Score()','Clear()','Score()','Load("[]")','Score()','Load("[18446744073709551615]")','Score()','Load("[18446744073709551615,1]")','Score()','Load("[4,6]")','Score()',':quit'].join('\n')+'\n';
fs.writeFileSync(path.join(work,'resident.input.txt'),requests);
for(const native of [false,true]){
 const backend=native?'native':'managed',label='resident-'+backend,directory=path.join(work,label),args=['serve',path.join(__dirname,'heap_resident.cer'),'--actor','Root'];if(native)args.push('--native-segments',directory);
 const lines=execute(label,args,requests).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);assert.equal(replies.length,14);for(const r of replies)assert(r.ok,JSON.stringify(r));assert.equal(lines.at(-1).reason,'quit');
 for(const [i,want]of [[1,{variant:'Ok',value:'10'}],[2,{variant:'Err',value:'unsigned numbers required'}],[3,{variant:'Ok',value:'10'}],[5,{variant:'Err',value:'empty report'}],[7,{variant:'Ok',value:'0'}],[9,{variant:'Ok',value:'18446744073709551615'}],[11,{variant:'Err',value:'metric overflow'}],[13,{variant:'Ok',value:'10'}]])assert.deepEqual(replies[i].result.value,want);
 scenarios.push({case:'resident',backend,requests:14,failedLoadKeepsState:true,emptyList:true,fullU64:true,overflowRecovery:true,executions:native?nativeUsage(directory,label):null});
}
for(const module of [false,true])for(const check of [false,true]){
 const label=(module?'module-':'')+'shell-'+(check?'check':'runtime'),input=fs.readFileSync(path.join(__dirname,module?'heap-trait-module-shell.input.txt':'heap-trait-shell.input.txt'),'utf8'),args=['shell','--module-root',__dirname,'--json'];if(check)args.push('--check');fs.writeFileSync(path.join(work,label+'.input.txt'),input);
 const lines=execute(label,args,input,check&&!module?1:0).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);assert.equal(replies.length,8);
 for(let i=0;i<replies.length;i++)assert.equal(replies[i].ok,module||i!==4,JSON.stringify(replies[i]));
 if(!check){for(const [i,want]of module?[[5,'10'],[7,'10']]:[[3,'9'],[5,'9'],[7,'10']])assert.deepEqual(replies[i].result.value,{variant:'Ok',value:want});}
 assert.deepEqual(lines.find(r=>r.event==='bindings').bindings,[]);assert.equal(lines.at(-1).detail,'quit');scenarios.push({case:module?'module-shell':'shell',checkOnly:check,requests:8,traitReloadKeepsHeap:true,liveSchemaGuard:!module});
}
const aot=path.join(work,'heap-tree.exe');execute('aot-tree-build',['build',path.join(__dirname,'heap_tree.cer'),aot],undefined,0,path.join(root,'target/debug/ucellc.exe'));execute('aot-tree-run',[],undefined,0,aot);scenarios.push({case:'tree',backend:'llvm-aot',ownedHeapSnapshots:true,recursiveTraitCalls:true,assertionsPassed:true});
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
