// Bounded feature verification. No benchmarks and no full suite.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/super-trait-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),scenarios=[];
function execute(label,args,input,status=0,tool=binary){const r=spawnSync(tool,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,status,r.stdout+r.stderr);return r.stdout;}
function usage(directory,label){const u=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(u.executions>0);assert.equal(u.fallback,false);fs.writeFileSync(path.join(work,label+'.usage.json'),JSON.stringify(u,null,2)+'\n');return u.executions;}
function record(value,name,count){assert.equal(value.variant,'Ok');assert.deepEqual(JSON.parse(value.value),{name,count});}
for(const native of [false,true])for(const [name,input,want]of [
 ['default',null,{name:'demo',count:3}],['arguments','{"name":"next","count":9}',{name:'next',count:9}],
 ['empty-name','{"name":"","count":1}','name required'],['limit','{"name":"large","count":101}','count limit exceeded']]){
 const backend=native?'native':'managed',label='service-'+name+'-'+backend,directory=path.join(work,label),args=['run-project',__dirname,'inherited_record_service','--json'];if(native)args.push('--native-segments',directory);if(input!==null)args.push('--',input);
 const r=JSON.parse(execute(label,args));assert(r.ok,JSON.stringify(r));assert.equal(r.stdout,'');
 if(typeof want==='string')assert.deepEqual(r.result.value,{variant:'Err',value:want});else record(r.result.value,want.name,want.count);
 scenarios.push({case:name,backend,multiModule:true,associatedItem:true,supertraits:true,traitWhere:true,diamond:true,executions:native?usage(directory,label):null});
}
// Resident admission currently accepts one source. Compose the same reusable
// declarations without linker renaming; no separately maintained copies.
const resident=path.join(work,'inherited_record_resident.cer');
fs.writeFileSync(resident,['protocol/typed_codec.cer','protocol/json_record.cer','protocol/service_codec.cer','service/inherited_gateway.cer'].map(p=>fs.readFileSync(path.join(__dirname,p),'utf8').split(/\r?\n/).filter(l=>!/^\s*(module|import)\s/.test(l)).join('\n')).join('\n'));
const call=(name,...args)=>name+'('+args.map(JSON.stringify).join(',')+')';
const requests=[call('Handle','{"name":"before","count":1}'),'Configure(JsonRecordCodec{limit:100})',call('Handle','{"name":"kept","count":3}'),'Snapshot()',call('Handle','{"name":"","count":1}'),'Count()',call('Handle','{"name":"large","count":101}'),'Count()',call('Handle','{'),'Snapshot()','Clear()','Count()',call('Handle','{"name":"after","count":4}'),'Snapshot()',':quit'].join('\n')+'\n';
fs.writeFileSync(path.join(work,'resident.input.txt'),requests);
for(const native of [false,true]){
 const backend=native?'native':'managed',label='resident-'+backend,directory=path.join(work,label),args=['serve',resident,'--actor','InheritedGateway<JsonRecordCodec>'];if(native)args.push('--native-segments',directory);
 const lines=execute(label,args,requests).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);assert.equal(replies.length,14);for(const r of replies)assert(r.ok,JSON.stringify(r));assert.equal(lines.at(-1).reason,'quit');
 for(const [i,msg]of [[0,'codec not configured'],[4,'name required'],[6,'count limit exceeded'],[11,'no record']])assert.deepEqual(replies[i].result.value,{variant:'Err',value:msg});
 record(replies[2].result.value,'kept',3);for(const i of [5,7])assert.deepEqual(replies[i].result.value,{variant:'Ok',value:'3'});record(replies[12].result.value,'after',4);assert.equal(replies[8].result.value.variant,'Err');
 for(const i of [3,9,13]){const v=replies[i].result.value;assert.equal(v.variant,'Some');assert.deepEqual(v.value,i===13?{name:'after',count:'4'}:{name:'kept',count:'3'});}
 scenarios.push({case:'resident',backend,genericRoot:true,typedSnapshot:true,requests:14,invalidRequestKeepsState:true,clearAndRecover:true,executions:native?usage(directory,label):null});
}
for(const check of [false,true]){
 const label='shell-'+(check?'check':'runtime'),input=fs.readFileSync(path.join(__dirname,'super-trait-shell.input.txt'),'utf8'),args=['shell','--module-root',__dirname,'--json'];if(check)args.push('--check');
 const lines=execute(label,args,input).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);assert.equal(replies.length,11);for(const r of replies)assert(r.ok,JSON.stringify(r));
 if(!check)for(const i of [7,9,10])record(replies[i].result.value,'shell',7);
 assert.deepEqual(lines.find(r=>r.event==='bindings').bindings,[]);scenarios.push({case:'shell',checkOnly:check,requests:11,moduleReloadKeepsInheritedCallbacks:true,capturesSurviveDrop:true});
}
const aot=path.join(work,'super-values.exe');execute('aot-build',['build',path.join(__dirname,'super_values.cer'),aot],undefined,0,path.join(root,'target/debug/ucellc.exe'));execute('aot-run',[],undefined,0,aot);scenarios.push({case:'super-values',backend:'llvm-aot',assertionsPassed:true});
const wrong=path.join(work,'wrong-payload.cer');fs.writeFileSync(wrong,fs.readFileSync(resident,'utf8')+'\nstruct OtherRecord{name:String,count:u64}struct Wrong{limit:u64}\nimpl Validate for OtherRecord{fn validate(value:Self)->Result<bool,String>{return Ok(true);}}impl Encode for OtherRecord{fn encode(value:Self)->String{return "wrong";}}impl Decode for Wrong{type Item=OtherRecord;fn decode(codec:Self,text:String)->Result<Self::Item,String>{return Ok(OtherRecord{name:text,count:codec.limit});}}impl CodecInfo for Wrong{fn name(codec:Self)->String{return "wrong";}}impl RecordSource for Wrong{}impl AuditedSource for Wrong{}impl ServiceCodec for Wrong{}');
const rejected=JSON.parse(execute('wrong-payload',['serve',wrong,'--actor','InheritedGateway<Wrong>','--check'],undefined,1).trim());assert.equal(rejected.ok,false);assert(rejected.diagnostics.some(d=>/mismatch|associated/.test(d.message)),JSON.stringify(rejected));scenarios.push({case:'same-fields-wrong-nominal-payload',rejectedBeforeExecution:true});
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
