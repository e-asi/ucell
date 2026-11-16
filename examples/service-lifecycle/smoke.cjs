// Finite functional checks against the real multi-file .cer service.
const fs=require('fs'),path=require('path'),net=require('net'),assert=require('assert');
const {spawn,spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..');
const work=path.resolve(process.argv[2]||path.join(root,'target/service-lifecycle-smoke'));
fs.mkdirSync(work,{recursive:true});
const binary=path.join(root,'target/debug/ucell'+(process.platform==='win32'?'.exe':''));
const children=[],sockets=[];
const watchdog=setTimeout(()=>{
 console.error('service lifecycle checks timed out');process.exitCode=1;
 for(const socket of sockets)socket.destroy();for(const item of children)if(!item.closed)item.child.kill();
},15000);
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
function start(name,args){
 const child=spawn(binary,args,{cwd:root,windowsHide:true,stdio:['ignore','pipe','pipe']});
 const item={child,name,stdout:'',stderr:'',closed:false};children.push(item);
 child.stdout.on('data',b=>item.stdout+=b);child.stderr.on('data',b=>item.stderr+=b);
 item.exit=new Promise((resolve,reject)=>{child.on('error',reject);child.on('close',code=>{
  item.closed=true;fs.writeFileSync(path.join(work,name+'.stdout.log'),item.stdout);
  fs.writeFileSync(path.join(work,name+'.stderr.log'),item.stderr);resolve(code);
 })});return item;
}
async function finish(item,expected=0){
 const timer=setTimeout(()=>item.child.kill(),8000);
 try{assert.equal(await item.exit,expected,item.stdout+item.stderr);return JSON.parse(item.stdout.trim());}
 finally{clearTimeout(timer);}
}
async function port(){
 const server=net.createServer();await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 const p=server.address().port;await new Promise(resolve=>server.close(resolve));return p;
}
async function connect(p,server){
 const until=Date.now()+4000;
 for(;;){
  const socket=net.createConnection({host:'127.0.0.1',port:p});
  try{
   await new Promise((resolve,reject)=>{socket.once('connect',resolve);socket.once('error',reject);});
   socket.removeAllListeners('error');socket.on('error',()=>{});sockets.push(socket);return socket;
  }catch(error){socket.destroy();if(error.code!=='ECONNREFUSED'||Date.now()>until||server.closed)throw Error(server.stdout+server.stderr+error);await delay(10);}
 }
}
function framed(socket,lines){
 let buffer=Buffer.alloc(0);const messages=[],waiters=[];
 socket.on('data',bytes=>{buffer=Buffer.concat([buffer,bytes]);for(;;){
  let size,offset;if(lines){size=buffer.indexOf(10);offset=0;if(size<0)return;}
  else{if(buffer.length<4)return;size=buffer.readUInt32BE();offset=4;if(buffer.length<size+offset)return;}
  const raw=buffer.subarray(offset,size+offset).toString();buffer=buffer.subarray(size+offset+(lines?1:0));
  if(waiters.length)waiters.shift()(raw);else messages.push(raw);
 }});
 return{
  write(value){const bytes=Buffer.from(JSON.stringify(value));if(lines)socket.write(Buffer.concat([bytes,Buffer.from('\n')]));else{const header=Buffer.alloc(4);header.writeUInt32BE(bytes.length);socket.write(Buffer.concat([header,bytes]));}},
  async read(){if(messages.length)return JSON.parse(messages.shift());return new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error('reply timeout')),4000);waiters.push(raw=>{clearTimeout(timer);resolve(JSON.parse(raw));});});},
 };
}
function ended(socket){return new Promise(resolve=>socket.once('close',resolve));}
async function reusable(p){
 const listener=net.createServer();await new Promise((resolve,reject)=>listener.once('error',reject).listen(p,'127.0.0.1',resolve));await new Promise(resolve=>listener.close(resolve));
}
async function scenario(lines,forced=false){
 const p=await port(),name=(lines?'line':'length')+(forced?'-forced':'-drain');
 const server=start(name,['run-project',__dirname,'app','--allow-io','--json','--timeout-ms','7000','--grace-ms',forced?'50':'3000','--','127.0.0.1:'+p,lines?'line':'length','650']);
 const active=await connect(p,server),reader=framed(active,lines),activeClosed=ended(active);
 reader.write({add:0});assert.equal((await reader.read()).total,0);
 const idle=await connect(p,server),idleClosed=ended(idle);
 // A partial packet must not keep graceful shutdown waiting for its peer.
 idle.write(lines?'{"add":':Buffer.from([0,0]));
 reader.write({add:3,delay_ms:forced?2000:1100,echo:['你好',true]});
 const reply=forced?null:reader.read();
 await idleClosed;
 if(!forced)assert.deepEqual(await reply,{echo:['你好',true],total:3});
 await activeClosed;
 const report=await finish(server,forced?1:0);
 if(forced){assert(report.diagnostics.some(d=>d.code==='E_SHUTDOWN_TIMEOUT'));}
 else{assert(report.ok);assert.equal(report.result.value.value,'3');}
 await reusable(p);
 return{protocol:lines?'line':'length',forced,partialReadClosed:true,portReleased:true,inflightReplyCompleted:!forced};
}
async function main(){
 const argsSource=path.join(work,'arguments.cer');
 fs.writeFileSync(argsSource,'async fn main()->Vec<String>{return await std::env::args();}');
 const argumentsResult=spawnSync(binary,['run',argsSource,'--json','--','hello world','你好','--json',''],{cwd:root,encoding:'utf8',windowsHide:true,timeout:5000});
 assert.equal(argumentsResult.status,0,argumentsResult.stdout+argumentsResult.stderr);
 assert.deepEqual(JSON.parse(argumentsResult.stdout).result.value,['hello world','你好','--json','']);
 fs.writeFileSync(path.join(work,'arguments.stdout.log'),argumentsResult.stdout);
 const checked=spawnSync(binary,['run-project',__dirname,'app','--allow-io','--io-root',path.join(work,'absent-io-root'),'--check','--json','--','127.0.0.1:0','length'],{cwd:root,encoding:'utf8',windowsHide:true,timeout:5000});
 assert.equal(checked.status,0,checked.stdout+checked.stderr);assert(JSON.parse(checked.stdout).checkedOnly);
 fs.writeFileSync(path.join(work,'check.stdout.log'),checked.stdout);
 for(const [name,args]of [
  ['bad-grace',['run',argsSource,'--json','--grace-ms','0']],
  ['too-many-arguments',['run',argsSource,'--json','--',...Array(129).fill('x')]],
 ]){
  const result=spawnSync(binary,args,{cwd:root,encoding:'utf8',windowsHide:true,timeout:5000});
  assert.equal(result.status,1,result.stdout+result.stderr);assert(JSON.parse(result.stdout).diagnostics.some(d=>d.code==='E_ARGUMENTS'));
  fs.writeFileSync(path.join(work,name+'.stdout.log'),result.stdout);
 }
 const scenarios=[await scenario(false),await scenario(true),await scenario(false,true)];
 const summary={startupArguments:true,checkWithoutIoStartup:true,invalidLimitsRejected:true,ownershipTransferInService:true,scenarios,fullTests:false,benchmarks:false};
 fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
}
main().catch(error=>{console.error(error.stack);process.exitCode=1;}).finally(async()=>{
 clearTimeout(watchdog);
 for(const socket of sockets)socket.destroy();for(const item of children)if(!item.closed)item.child.kill();
 await Promise.allSettled(children.map(item=>item.exit));
});
