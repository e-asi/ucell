// F6 bounded, paced resource regression of the SAME service, not a benchmark.
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const {config,start,connect,exited,released,port,pause,active,work}=require('./freeze-check.cjs');
const native=process.argv.includes('--native'),name=native?'resources-native':'resources-managed';
const seconds=Number(process.env.UCELL_RESOURCE_SECONDS||60);
assert(Number.isInteger(seconds)&&seconds>=10&&seconds<=3600,'UCELL_RESOURCE_SECONDS must be 10..3600');
const events=s=>s.stderr.split('\n').filter(l=>l.startsWith('{')).map(l=>JSON.parse(l));
async function idle(server,after){
 after=Math.max(after,...events(server).filter(e=>e.event==='service_status').map(e=>e.elapsedMs));
 const end=Date.now()+6000;
 for(;;){const event=events(server).find(e=>e.event==='service_status'&&e.elapsedMs>after&&e.io?.sockets===1&&e.shared.live===0&&e.waits.ready===0&&e.waits.replyBytes===0);
  if(event)return event;if(server.closed||Date.now()>end)throw Error('idle resources did not settle: '+server.stderr.slice(-20000));await pause(40);}
}
async function main(){
 const original=fs.readFileSync(path.join(__dirname,'main.cer'),'utf8'),source=original.replace('state.requests+=1;','state.requests+=1;scratch:Shared<String>=shared_new(clone(method))?;snapshot:String=shared_get(scratch)?;assert(str_eq(snapshot,method));');
 assert.notEqual(source,original);const fixture=path.join(work,name+'.cer');fs.writeFileSync(fixture,source);
 const p=await port(),server=start(name,config(name,p,450),native,['--service-status-ms','100','--output-bytes','65536','--max-actors','16'],fixture);let client;const samples=[];let rounds=0;
 try{
  client=await connect(server,p);assert.equal((await client.request('GET','/health')).status,200);client.destroy();
  const baseline=await idle(server,0);samples.push(baseline);const since=Date.now();
  do{
   client=await connect(server,p);const body=JSON.stringify({round:rounds,text:'bounded-resource-fixture'});
   assert.equal((await client.request('PUT','/record',body)).status,200);assert.equal(JSON.parse((await client.request('GET','/record')).body).round,rounds);
   assert.equal((await client.request('POST','/echo',Buffer.from([0,255,13,10]))).status,200);
   if(rounds%10===0)assert.equal((await client.request('PUT','/record','{broken')).status,400);
   client.destroy();
   if(rounds%10===0){const partial=await connect(server,p);partial.socket.write('POST /echo HTTP/1.1\r\nHost: local\r\nContent-Length: 100\r\n\r\nx');partial.destroy();}
   rounds++;await pause(350);
   if(rounds%20===0){await pause(2300);const sample=await idle(server,samples.at(-1).elapsedMs+100);samples.push(sample);assert.equal(sample.lifecycle.actors,baseline.lifecycle.actors);assert.equal(sample.lifecycle.children,baseline.lifecycle.children);assert.equal(sample.waits.pending,baseline.waits.pending);assert.equal(sample.waits.registered,baseline.waits.registered);assert(sample.shared.roots<=baseline.shared.roots+4,'Shared root leases grew while idle');assert(sample.waits.deadlineEntries<=16*8,'deadline/timer tombstones exceeded both bounded heaps');}
  }while(Date.now()-since<seconds*1000);
  await pause(2300);const final=await idle(server,samples.at(-1).elapsedMs+100);samples.push(final);assert(final.shared.collected>=rounds*3,'per-request Shared cells were not collected');
  client=await connect(server,p);assert.equal((await client.request('POST','/shutdown')).status,200);client.destroy();await exited(server);await released(p);
  const stopped=events(server).find(e=>e.event==='service_stopped');assert(stopped);assert.deepEqual(stopped.actors,[]);assert.equal(stopped.shared.live,0);assert.equal(stopped.shared.roots,0);assert.equal(stopped.waits.closed,true);assert.equal(stopped.waits.replyBytes,0);assert.equal(stopped.waits.deadlineEntries,0);
  if(native){const usage=JSON.parse(fs.readFileSync(path.join(work,name+'-native/usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
  const summary={backend:native?'native':'managed',durationMs:Date.now()-since,rounds,sharedCollected:final.shared.collected,stableIdleResources:true,cleanShutdown:true,portReleased:true,samples,stopped,benchmarks:false,longDurationSoak:false};fs.writeFileSync(path.join(work,name+'-summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify({directory:work,backend:summary.backend,rounds,sharedCollected:final.shared.collected,durationMs:summary.durationMs,stableIdleResources:true}));
 }finally{client?.destroy();if(!server.closed)server.child.kill();}
}
main().catch(e=>{console.error(e.stack);process.exitCode=1;}).finally(()=>{for(const server of active)server.child.kill();});
