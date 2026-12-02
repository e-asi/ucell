// Finite FUNCTIONAL check. Starts only disposable, owned local processes.
const fs=require('fs'),path=require('path'),net=require('net'),assert=require('assert'),{spawn}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target','publish-command-smoke-'+Date.now()));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe'),registry=path.join(root,'target/debug/ucell-noded.exe');
const fixture=path.join(root,'target/debug/examples/publish_command_fixture.exe'),children=[];
let serial=0;
function start(name,exe,args,env={...process.env,UCELL_PUBLISH_FIXTURE_COOKIE:'publish-fixture-cookie-only-2026'}){
 const child=spawn(exe,args,{cwd:root,env,windowsHide:true,stdio:['ignore','pipe','pipe']});const item={child,name,stdout:'',stderr:'',done:false};children.push(item);
 child.stdout.on('data',bytes=>{item.stdout+=bytes.toString();});child.stderr.on('data',bytes=>{item.stderr+=bytes.toString();});
 item.exit=new Promise((resolve,reject)=>{child.on('error',reject);child.on('close',code=>{item.done=true;item.code=code;fs.writeFileSync(path.join(work,name+'.stdout.log'),item.stdout);fs.writeFileSync(path.join(work,name+'.stderr.log'),item.stderr);resolve(code);});});
 return item;
}
async function waitFor(item,fragment){const end=Date.now()+15000;while(!item.stdout.includes(fragment)){if(item.done)throw Error(item.name+' exited: '+item.stdout+item.stderr);if(Date.now()>end)throw Error(item.name+' waiting for '+fragment);await new Promise(resolve=>setTimeout(resolve,10));}}
async function run(name,args,expected=0,env){const item=start(String(++serial).padStart(2,'0')+'-'+name,binary,args,env);const timer=setTimeout(()=>item.child.kill(),20000);try{assert.equal(await item.exit,expected,item.name+': '+item.stdout+item.stderr);return item.stdout.trim().split(/\r?\n/).filter(Boolean).map(line=>JSON.parse(line));}finally{clearTimeout(timer);}}
async function port(){const server=net.createServer();await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));const port=server.address().port;await new Promise(resolve=>server.close(resolve));return port;}
const write=(name,text)=>fs.writeFileSync(path.join(work,name),text+'\n');
async function main(){
 const f=start('fixture',fixture,[work]);assert.equal(await f.exit,0);
 const address='127.0.0.1:'+await port();
 const common=`discovery=${address}\ncookie_env=UCELL_PUBLISH_FIXTURE_COOKIE\nsetup_ms=5000\ntrust=fixture-only|fixture.pub`;
 for(const name of ['beta','gamma'])write(name+'.conf',`UCELL-PUBLISH-NODE-1\n${common}\nnode=${name}@localhost\ncoordinator=deployer@localhost\nscope=services\nbundle=v1.arb\ncandidate=candidate.arb\nentry=counter|counter|2\nentry=ledger|ledger|1`);
 const batchText=version=>`UCELL-PUBLISH-BATCH-1\n${common}\nnode=deployer@localhost\nbundle=v${version}.arb\nparticipant=beta@localhost|services|${address}\nparticipant=gamma@localhost|services|${address}\ndrain_ms=2000\nrequest_ms=500\ntotal_ms=5000`;
 for(const version of [2,3])write('batch'+version+'.conf',batchText(version));
 fs.copyFileSync(path.join(work,'v2.arb'),path.join(work,'candidate.arb'));
 const noCookie={...process.env};delete noCookie.UCELL_PUBLISH_FIXTURE_COOKIE;
 for(const name of ['beta','gamma'])await run('check-'+name,['publish','serve',path.join(work,name+'.conf'),'--check'],0,noCookie);
 await run('check-batch',['publish','apply',path.join(work,'batch2.conf'),'--check'],0,noCookie);
 write('bad.conf',batchText(2)+'\nunknown_option=bad');await run('reject-unknown-config',['publish','apply',path.join(work,'bad.conf'),'--check'],1,noCookie);
 const discovery=start('registry',registry,['--listen',address]);await waitFor(discovery,'listening on');
 const nodeEnv=name=>({...process.env,UCELL_PUBLISH_FIXTURE_COOKIE:'publish-fixture-cookie-only-2026',UCELL_PUBLISH_STATE_DIR:path.join(work,name+'-state')});
 const servers=['beta','gamma'].map(name=>start('server-'+name,binary,['publish','serve',path.join(work,name+'.conf')],nodeEnv(name)));
 await Promise.all(servers.map(server=>waitFor(server,'"event":"listening"')));
 const observed=[];
 async function request(name,node,exportName,entry,source,version,expected){
  const lines=await run(name,['publish','request',path.join(work,'batch'+(version===1?2:version)+'.conf'),node+'@localhost',exportName,entry,source,'--bundle',path.join(work,'v'+version+'.arb'),'--schema-version',String(version)]);
  const report=lines.at(-1);assert(report.ok);assert.equal(report.result.value,String(expected));observed.push({name,value:expected});
 }
 await request('old-beta-first','beta','counter.1','counter','Add(5)',1,5);
 await request('old-beta-second','beta','counter.2','counter','Add(10)',1,10);
 await request('old-beta-ledger','beta','ledger','ledger','Add(3)',1,3);
 await request('old-gamma','gamma','counter.1','counter','Add(7)',1,7);
 write('wrong-scope.conf',batchText(2).replace('gamma@localhost|services|','gamma@localhost|missing|'));
 const failed=await run('abort-wrong-scope',['publish','apply',path.join(work,'wrong-scope.conf')],1);assert(failed.some(line=>line.phase==='Aborting'));assert(failed.some(line=>line.event==='abort_pending'));assert(!failed.some(line=>line.phase==='Committing'));
 await request('preserved-after-abort','beta','counter.1','counter','Total()',1,5);
 const first=await run('apply-v2',['publish','apply',path.join(work,'batch2.conf')]);assert(first.some(line=>line.event==='published'));
 await request('v2-beta-first','beta','counter.1','counter','Add(1)',2,106);
 await request('v2-beta-second','beta','counter.2','counter','Add(1)',2,111);
 await request('v2-beta-ledger','beta','ledger','ledger','Add(1)',2,204);
 await request('v2-gamma','gamma','counter.1','counter','Add(1)',2,108);
 fs.copyFileSync(path.join(work,'v3.arb'),path.join(work,'candidate.arb'));
 for(const name of ['beta','gamma']){
  const config=fs.readFileSync(path.join(work,name+'.conf'),'utf8');
  write(name+'-restart.conf',config.replace('bundle=v1.arb','bundle=v2.arb'));
  await run('restart-check-'+name,['publish','serve',path.join(work,name+'-restart.conf'),'--check'],0,nodeEnv(name));
  await run('reject-old-installed-'+name,['publish','serve',path.join(work,name+'.conf'),'--check'],1,nodeEnv(name));
 }
 const second=await run('apply-v3',['publish','apply',path.join(work,'batch3.conf')]);assert(second.some(line=>line.event==='published'));
 await request('v3-beta-first','beta','counter.1','counter','Add(1)',3,1107);
 await request('v3-beta-ledger','beta','ledger','ledger','Add(1)',3,2205);
 const stale=await run('reject-stale-release',['publish','apply',path.join(work,'batch2.conf')],1);assert(stale.some(line=>line.phase==='Aborted'));
 await request('preserved-after-rejection','beta','counter.1','counter','Total()',3,1107);
 const summary={applicationProcesses:2,entriesPerNode:2,instancesPerNode:3,successiveReleases:2,persistedRestartChecks:2,checksWithoutCredentials:3,unknownConfigRejected:true,wrongScopeNeverCommitted:true,reachableParticipantResumed:true,staleReleaseRejected:true,oldStatePreserved:true,cliChecks:serial,observed,benchmarks:false,fullTests:false};
 fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
}
main().catch(error=>{console.error(error.stack);process.exitCode=1;}).finally(async()=>{for(const item of children)if(!item.done)item.child.kill();await Promise.allSettled(children.map(item=>item.exit));});
