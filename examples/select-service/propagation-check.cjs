// Request/receive and propagation in an actual long-lived service, no benchmark.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/propagation-service-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),source=path.join(__dirname,'resident.cer');
const input=['Add("{\\"text\\":\\"你好\\"}")','Add("{")','Lookup(0)','Lookup(9)','Snapshot()','Add("7")','Snapshot()',':info',':quit'].join('\n')+'\n';
const scenarios=[];
for(const native of [false,true]){
 const label=native?'native':'managed',directory=path.join(work,label),args=['serve',source,'--actor','Store'];if(native)args.push('--native-segments',directory);
 const result=spawnSync(binary,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});fs.writeFileSync(path.join(work,label+'.stdout.log'),result.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),result.stderr||'');
 assert.ifError(result.error);assert.equal(result.status,0,result.stdout+result.stderr);const lines=result.stdout.trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(line=>line.requestId);assert.equal(replies.length,7);for(const reply of replies)assert(reply.ok,JSON.stringify(reply));
 assert.equal(replies[1].result.value.variant,'Err');assert.equal(replies[1].stdout,'');assert.equal(replies[2].result.value.variant,'Some');assert.deepEqual(JSON.parse(replies[2].result.value.value),{text:'你好'});assert.equal(replies[3].result.value.variant,'None');
 assert.equal(replies[0].stdout,'stored');assert.equal(replies[5].stdout,'stored');assert.deepEqual(replies[4].result.value,[{text:'你好'}]);assert.deepEqual(replies[6].result.value,[{text:'你好'},7]);
 const info=lines.find(line=>line.event==='info');assert.equal(info.lifecycle.actors,1,'decoder leaked after ? return');assert.equal(lines.at(-1).reason,'quit');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend:label,requests:7,resultAndOptionPropagation:true,malformedJsonKeepsServing:true,ownedRecordWithSuspension:true,decoderCleanup:true});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
