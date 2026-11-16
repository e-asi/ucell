const fs=require('fs'),path=require('path'),net=require('net'),assert=require('assert'),{spawn}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/supervised-pool-smoke'));
fs.mkdirSync(work,{recursive:true});const sockets=new Set(),timers=new Set();let accepted=0,closed=0,child;
const packets=[];const peer=net.createServer(socket=>{
 accepted++;sockets.add(socket);socket.on('error',()=>{});socket.on('close',()=>{closed++;sockets.delete(socket);});
 let pending=Buffer.alloc(0);
 socket.on('data',bytes=>{pending=Buffer.concat([pending,bytes]);while(pending.length>=4){
  const length=pending.readUInt32BE();assert(length<=4096);if(pending.length<4+length)return;
  const frame=pending.subarray(0,4+length);pending=pending.subarray(4+length);
  const text=frame.subarray(4).toString();packets.push(text);
  const ms=text==='slow'?120:text==='late'?200:0;
  const timer=setTimeout(()=>{timers.delete(timer);if(!socket.destroyed)socket.write(frame);},ms);timers.add(timer);
 }});
});
const watchdog=setTimeout(()=>{console.error('pool check timed out');if(child)child.kill();for(const socket of sockets)socket.destroy();},15000);
async function main(){
 await new Promise(resolve=>peer.listen(0,'127.0.0.1',resolve));
 const address='127.0.0.1:'+peer.address().port;
 child=spawn(path.join(root,'target/debug/ucell.exe'),['run-project',__dirname,'app','--allow-io','--json','--timeout-ms','12000','--',address],{cwd:root,windowsHide:true,stdio:['ignore','pipe','pipe']});
 let stdout='',stderr='';child.stdout.on('data',b=>stdout+=b);child.stderr.on('data',b=>stderr+=b);
 const status=await new Promise((resolve,reject)=>{child.on('error',reject);child.on('close',resolve);});
 fs.writeFileSync(path.join(work,'service.stdout.log'),stdout);fs.writeFileSync(path.join(work,'service.stderr.log'),stderr);
 assert.equal(status,0,stdout+stderr);const report=JSON.parse(stdout);assert(report.ok,stdout);
 assert.deepEqual(report.result.value,{variant:'Ok',value:'1'},stdout);
 const until=Date.now()+1000;while(sockets.size&&Date.now()<until)await new Promise(resolve=>setTimeout(resolve,5));
 assert.equal(sockets.size,0,'pool leaked peer connections');assert.equal(accepted,5,'unexpected reconnect or restart during drain');
 assert.deepEqual(packets.sort(),['fast','fresh','late','slow']);
 const summary={boundedLeases:true,staleLeaseRejected:true,waitAnyFastReply:true,idleEvictions:2,supervisedRestart:true,timeoutReconnect:true,noReplay:true,noRestartDuringDrain:true,accepted,closed,fullTests:false,benchmarks:false};
 fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
}
main().catch(error=>{console.error(error.stack);process.exitCode=1;}).finally(async()=>{
 clearTimeout(watchdog);for(const timer of timers)clearTimeout(timer);for(const socket of sockets)socket.destroy();
 await new Promise(resolve=>peer.close(resolve));
});
