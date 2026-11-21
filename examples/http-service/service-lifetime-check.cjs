// Two bounded lifetime checks, not a throughput benchmark or soak test.
const fs=require('fs'),path=require('path'),assert=require('assert');
const {config,start,connect,exited,released,port,pause,active,work}=require('./freeze-check.cjs');
async function backend(native){
 const name=native?'lifetime-native':'lifetime-managed',p=await port(),server=start(name,config(name,p,450),native);let client;
 try{
  client=await connect(server,p);assert.equal((await client.request('GET','/health')).status,200);client.destroy();
  const since=Date.now();await Promise.race([pause(31500),server.exit.then(()=>{throw Error('service exited while idle: '+server.stdout+server.stderr);})]);
  client=await connect(server,p);assert.equal((await client.request('GET','/health')).status,200);assert.equal((await client.request('POST','/shutdown')).status,200);
  await exited(server);await released(p);
  const report=JSON.parse(server.stdout),result={backend:name,idleMs:Date.now()-since,survivesDefault30s:true,acceptAfterIdle:true,cleanShutdown:true,portReleased:true,fuelUsed:report.stats.fuelUsed};
  if(native){const usage=JSON.parse(fs.readFileSync(path.join(work,name+'-native/usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);result.nativeWithoutFallback=true;}
  return result;
 }finally{client?.destroy();if(!server.closed)server.child.kill();}
}
Promise.all([backend(false),backend(true)]).then(scenarios=>{
 const summary={scope:'frozen-1.0-F2-lifetime',scenarios,fullTests:false,benchmarks:false,soakTest:false};fs.writeFileSync(path.join(work,'lifetime-summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
}).catch(e=>{console.error(e.stack);process.exitCode=1;}).finally(()=>{for(const server of active)server.child.kill();});
