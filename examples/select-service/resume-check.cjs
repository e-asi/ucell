// Finite service correctness checks, without performance measurements.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/native-resume-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),source=path.join(__dirname,'resident.cer');
const scenarios=[];
for(const native of [false,true]){
 const label=native?'native':'managed',directory=path.join(work,label),args=['serve',source,'--actor','Store','--fuel','2000000','--output-bytes','64'];if(native)args.push('--native-segments',directory);
 const input=['Add("{\\"text\\":\\"你好\\"}")','Fair(20000)','Snapshot()','Fair(10000000)','Snapshot()','Log("still usable")',':quit'].join('\n')+'\n';
 const result=spawnSync(binary,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});fs.writeFileSync(path.join(work,label+'.stdout.log'),result.stdout||'');fs.writeFileSync(path.join(work,label+'.stderr.log'),result.stderr||'');
 assert.ifError(result.error);assert.equal(result.status,0,result.stdout+result.stderr);const lines=result.stdout.trim().split(/\r?\n/).map(JSON.parse),replies=lines.filter(line=>line.requestId);assert.equal(replies.length,6);
 for(const i of [0,1,2,4,5])assert(replies[i].ok,JSON.stringify(replies[i]));assert.equal(replies[1].result.value,'199990000');assert.equal(replies[1].stdout,'start|done');
 assert(!replies[3].ok);assert(replies[3].diagnostics.some(d=>d.code==='E_FUEL'));assert.equal(replies[3].stdout,'start|');assert.deepEqual(replies[4].result,replies[2].result);assert.equal(replies[5].stdout,'still usable');assert.equal(lines.at(-1).reason,'quit');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.yields>0);assert(usage.executions>0);assert.equal(usage.fallback,false);assert.equal(usage.resumeState,'host-pc-logical-registers');}
 scenarios.push({backend:label,readyProbeSelected:true,longResultExact:true,outputNotReplayed:true,totalFuelNotReset:true,failedCandidateNotPublished:true,serviceRemainsUsable:true});
}
const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
