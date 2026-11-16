// Finite functional checks for captured callbacks, generic Fn and Shell state.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/closure-session-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),scenarios=[];
function execute(label,args,input){const r=spawnSync(binary,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});fs.writeFileSync(path.join(work,label+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),r.stderr||'');assert.ifError(r.error);assert.equal(r.status,0,r.stdout+r.stderr);return r.stdout;}
for(const native of [false,true]){
 const backend=native?'native':'managed',directory=path.join(work,backend),args=['run-project',__dirname,'closures','--json'];if(native)args.push('--native-segments',directory);
 const report=JSON.parse(execute(backend,args));assert(report.ok,JSON.stringify(report));assert.deepEqual(report.result.value,{variant:'Ok',value:'item:7item:{"ok":true}'});assert.equal(report.stdout,'');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend,actorCapturedConfiguration:true,genericBatchParser:true,genericFunctionReference:true,requestReceive:true,exactOutput:true});
}
const transcript=[
 'fn id<T>(value:T)->T{std::time::sleep_ms(0);return value;}fn capture()->String{print("created");std::time::sleep_ms(0);return "saved:";}fn render(prefix:String,n:u64)->String{std::time::sleep_ms(0);return str_concat(prefix,std::json::stringify(std::json::unsigned(n)));}',
 'let callback:Fn<u64,String>=fn_ref(render,capture());','callback(1)',
 'let identity:Fn<u64,u64>=fn_ref(id);','identity(7)',
 'fn render(prefix:String,n:u64)->String{std::time::sleep_ms(0);return str_concat(prefix,str_concat("v2:",std::json::stringify(std::json::unsigned(n))));}',
 'callback(2)','fn render(prefix:u64,n:u64)->String{return "invalid";}','callback(3)',
 'let lost:Fn<u64,String>=fn_ref(render,"discarded:");assert(false);',':bindings',':quit',
].join('\n')+'\n';fs.writeFileSync(path.join(work,'shell.input.txt'),transcript);
const lines=execute('shell',['shell','--json'],transcript).trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(r=>r.requestId);
assert.equal(replies.length,10);for(const i of [0,1,2,3,4,5,6,8])assert(replies[i].ok,JSON.stringify(replies[i]));
assert.equal(replies[1].stdout,'created');assert.equal(replies[2].result.value,'saved:1');assert.equal(replies[2].stdout,'');assert.equal(replies[4].result.value,'7');
assert.equal(replies[6].result.value,'saved:v2:2');assert.equal(replies[7].ok,false);assert.equal(replies[8].result.value,'saved:v2:3');assert.equal(replies[9].ok,false);
const bindings=lines.find(r=>r.event==='bindings');assert.deepEqual(bindings.bindings.map(b=>[b.name,b.type]),[['callback','Fn<u64,String>'],['identity','Fn<u64,u64>']]);assert.equal(lines.at(-1).detail,'quit');
scenarios.push({backend:'shell',requests:10,captureCreatedOnce:true,repeatedImplicitSuspension:true,genericReferenceRetained:true,compatibleRedefinition:true,incompatibleRedefinitionRejected:true,failedSubmissionKeepsState:true});
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
