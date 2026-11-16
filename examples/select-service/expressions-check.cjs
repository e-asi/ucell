// Managed/native parity for ordered suspending expressions; no benchmark.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/suspending-expression-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),source=path.join(__dirname,'expressions.cer'),scenarios=[];
for(const native of [false,true]){
 const label=native?'native':'managed',directory=path.join(work,label),args=['run',source,'--json'];if(native)args.push('--native-segments',directory);
 const result=spawnSync(binary,args,{cwd:root,encoding:'utf8',windowsHide:true,timeout:60000});fs.writeFileSync(path.join(work,label+'.stdout.log'),result.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),result.stderr||'');assert.ifError(result.error);assert.equal(result.status,0,result.stdout+result.stderr);
 const report=JSON.parse(result.stdout);assert(report.ok);assert.deepEqual(report.result.value,{variant:'Ok',value:'21'});assert.equal(report.stdout,'abcdefaghi');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend:label,nestedWrites:true,orderedAggregateAndAccess:true,resultPropagation:true,exactOutput:true});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
