// Finite state/budget checks for local resident Actors, with no timing claims.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/select-resident-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),source=path.join(__dirname,'resident.cer');
function run(name,args,input){const result=spawnSync(binary,args,{cwd:root,input,encoding:'utf8',windowsHide:true,timeout:60000});fs.writeFileSync(path.join(work,name+'.stdout.log'),result.stdout||'');fs.writeFileSync(path.join(work,name+'.stderr.log'),result.stderr||'');assert.ifError(result.error);assert.equal(result.status,0,result.stdout+result.stderr);return result.stdout.trim().split(/\r?\n/).map(line=>JSON.parse(line));}
const checkDirectory=path.join(work,'check-only');const checked=run('check',['serve',source,'--actor','Store','--native-segments',checkDirectory,'--check','--request','Add("null")']);assert.equal(checked[0].event,'checked');assert(!fs.existsSync(checkDirectory));
const requests=['Add("{\\"text\\":\\"你好\\"}")','Add("7")','Snapshot()','Log("123456789")','Snapshot()','Log("ok")',':quit'].join('\n')+'\n';
const scenarios=[];
for(const native of [false,true]){
 const label=native?'native':'managed',directory=path.join(work,label),args=['serve',source,'--actor','Store','--output-bytes','8'];if(native)args.push('--native-segments',directory);
 const lines=run(label,args,requests);assert.equal(lines[0].event,'ready');assert.equal(lines.at(-1).reason,'quit');
 const replies=lines.filter(line=>line.requestId);assert.equal(replies.length,6);for(const i of [0,1,2,4,5])assert(replies[i].ok,JSON.stringify(replies[i]));
 assert.equal(replies[0].stdout,'stored');assert.equal(replies[1].stdout,'stored');assert.deepEqual(replies[2].result,replies[4].result);
 assert(!replies[3].ok);assert(replies[3].diagnostics.some(d=>d.code==='E_OUTPUT'));assert.equal(replies[3].stdout,'');assert.equal(replies[5].stdout,'ok');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);assert.equal(fs.readdirSync(directory).filter(name=>name.endsWith('.dll')).length,1);}
 scenarios.push({backend:label,requests:6,ownedStatePreserved:true,requestReceive:true,outputQuotaRecovery:true,compiledOnce:native});
}
const summary={scenarios,checkOnlyNoOutput:true,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
