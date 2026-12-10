// Finite F5 live diagnostics check against the fixed HTTP service.
const fs=require('fs'),path=require('path'),assert=require('assert/strict'),{spawnSync}=require('child_process');
const {config,start,connect,exited,released,port,pause,active,work}=require('./freeze-check.cjs');
const root=path.resolve(__dirname,'../..'),native=process.argv.includes('--native'),name=native?'status-native':'status-managed';
const events=server=>server.stderr.split('\n').slice(0,-1).filter(line=>line.startsWith('{')).map(line=>JSON.parse(line));
async function until(server,predicate){const end=Date.now()+5000;for(;;){const event=events(server).find(predicate);if(event)return event;if(server.closed||Date.now()>end)throw Error(server.stdout+server.stderr);await pause(20);}}
async function main(){
 const p=await port(),server=start(name,config(name,p,5000),native,['--service-status-ms','100']);let normal,partial;
 try{
  normal=await connect(server,p);assert.equal((await normal.request('GET','/health')).status,200);
  const secret='private-business-payload-not-status';assert.equal((await normal.request('PUT','/record',JSON.stringify({secret}))).status,200);
  partial=await connect(server,p);partial.socket.write('POST /echo HTTP/1.1\r\nHost: local\r\nContent-Length: 100\r\n\r\nx');
  const live=await until(server,e=>e.event==='service_status'&&e.io?.sockets>=3&&e.actors.some(a=>a.actor==='Worker'&&a.status==='waiting'&&a.stack.length>=2&&a.stack.some(f=>f.waitingFor?.includes('tcp_read_exact'))));
  assert.equal(live.backend,native?'native':'managed');assert.equal(live.schemaVersion,1);assert.equal(live.version,'1');assert(live.waits.pending>0);assert(Number.isInteger(live.waits.deadlineEntries));assert(live.waits.replyBudget>=live.waits.replyBytes);assert(!server.stderr.includes(secret));assert.equal(server.stdout,'','final JSON must not be mixed with live diagnostics');
  partial.destroy();assert.equal((await normal.request('POST','/shutdown')).status,200);await exited(server);await released(p);
  const all=events(server);assert(all.some(e=>e.event==='service_started'));assert(all.some(e=>e.event==='service_stopping'));
  const stopped=all.find(e=>e.event==='service_stopped');assert(stopped);assert.equal(stopped.error,null);assert.deepEqual(stopped.actors,[]);assert.equal(stopped.waits.closed,true);assert.equal(stopped.waits.replyBytes,0);assert.equal(stopped.io,null);
  const binary=path.resolve(process.env.CEL_TEST_BINARY||path.join(root,'target/debug/cel.exe')),checked=spawnSync(binary,['run','examples/http-service/main.cer','--allow-io','--service','--service-status-ms','100','--check','--json'],{cwd:root,windowsHide:true,encoding:'utf8',timeout:15000});assert.equal(checked.status,0,checked.stdout+checked.stderr);assert.equal(checked.stderr,'');assert.equal(JSON.parse(checked.stdout).checkedOnly,true);
  if(native){const usage=JSON.parse(fs.readFileSync(path.join(work,name+'-native/usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
  const summary={backend:native?'native':'managed',liveStatus:true,logicalWaitStack:true,resourceCounts:true,codeVersion:true,lifecycleEvents:true,privatePayloadExcluded:true,separateFinalJson:true,checkOnlyQuiet:true,cleanExit:true,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,name+'-summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify({directory:work,...summary}));
 }finally{normal?.destroy();partial?.destroy();if(!server.closed)server.child.kill();}
}
main().catch(e=>{console.error(e.stack);process.exitCode=1;}).finally(()=>{for(const server of active)server.child.kill();});
