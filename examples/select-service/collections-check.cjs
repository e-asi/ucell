// Finite service verification, managed/LLVM native parity; no benchmark.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/suspending-collections-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),scenarios=[];
for(const native of [false,true]){
 const backend=native?'native':'managed',directory=path.join(work,backend),args=['run-project',__dirname,'batch','--json'];
 if(native)args.push('--native-segments',directory);
 const r=spawnSync(binary,args,{cwd:root,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,backend+'.stdout.log'),r.stdout||'');fs.writeFileSync(path.join(work,backend+'.stderr.log'),r.stderr||'');
 assert.ifError(r.error);assert.equal(r.status,0,r.stdout+r.stderr);const report=JSON.parse(r.stdout);assert(report.ok,JSON.stringify(report));
 assert.deepEqual(report.result.value,{variant:'Ok',value:'{"name":"你好"}7'});assert.equal(report.stdout,'rejected|[{"name":"你好"},7]');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend,multiFileActor:true,requestReceive:true,suspendingComprehensions:true,indirectCallbacks:true,badBatchPreservesState:true,exactOutput:true});
 const expressionDirectory=path.join(work,backend+'-expressions'),expressionArgs=['run',path.join(__dirname,'collections.cer'),'--json'];
 if(native)expressionArgs.push('--native-segments',expressionDirectory);
 const expression=spawnSync(binary,expressionArgs,{cwd:root,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,backend+'-expressions.stdout.log'),expression.stdout||'');fs.writeFileSync(path.join(work,backend+'-expressions.stderr.log'),expression.stderr||'');
 assert.ifError(expression.error);assert.equal(expression.status,0,expression.stdout+expression.stderr);const values=JSON.parse(expression.stdout);
 assert.deepEqual(values.result.value,{variant:'Ok',value:'141'});assert.equal(values.stdout,'llllmmbbccc');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(expressionDirectory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 scenarios.push({backend,nestedListMapBinary:true,questionPropagation:true,loopConditionRecomputed:true,emptyFilterSkipsHead:true,exactOutput:true});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
