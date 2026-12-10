// Frozen reference service checks: bounded functional I/O, never benchmarks.
const fs=require('fs'),path=require('path'),net=require('net'),tls=require('tls'),assert=require('assert'),{spawn,spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/frozen-http-check')),binary=path.resolve(process.env.CEL_TEST_BINARY||path.join(root,'target/debug/cel.exe'));
fs.mkdirSync(work,{recursive:true});const pause=ms=>new Promise(r=>setTimeout(r,ms));const active=new Set();
const relative=p=>path.relative(root,p).split(path.sep).join('/');
async function port(){const s=net.createServer();await new Promise((r,j)=>{s.once('error',j);s.listen(0,'127.0.0.1',r);});const p=s.address().port;await new Promise(r=>s.close(r));return p;}
function config(name,p,requestMs,secure=false){const file=path.join(work,name+'.conf');fs.writeFileSync(file,`[server]\nhost=127.0.0.1\nport=${p}\ntls=${secure}\ncert=examples/http-service/tls/cert.pem\nkey=examples/http-service/tls/key.pem\n[service]\nworkers=2\nrequest_ms=${requestMs}\nwrite_ms=1000\n`);return file;}
function start(name,file,native,extra=[],source='examples/http-service/main.cer'){const item={stdout:'',stderr:'',closed:false};const args=['run',source,'--allow-io','--json','--service','--control-handler','Server::Run','--control-handler','Worker::Run','--request-timeout-ms','2000',...extra];if(native)args.push('--native-segments',path.join(work,name+'-native'));args.push('--',relative(file));
 const child=spawn(binary,args,{cwd:root,windowsHide:true,stdio:['ignore','pipe','pipe']});item.child=child;active.add(item);child.stdout.on('data',b=>item.stdout+=b);child.stderr.on('data',b=>item.stderr+=b);
 item.exit=new Promise((r,j)=>{child.once('error',j);child.once('close',code=>{item.closed=true;item.code=code;active.delete(item);fs.writeFileSync(path.join(work,name+'.stdout.log'),item.stdout);fs.writeFileSync(path.join(work,name+'.stderr.log'),item.stderr);r(code);});});return item;}
class Client{
 constructor(socket){this.socket=socket;this.buffer=Buffer.alloc(0);this.queue=[];this.wait=[];this.closed=false;socket.on('error',e=>this.error=e);socket.on('data',b=>{this.buffer=Buffer.concat([this.buffer,b]);this.parse();});socket.on('close',()=>{this.closed=true;for(const w of this.wait.splice(0)){clearTimeout(w.timer);w.reject(Error('EOF before response'));}});}
 parse(){for(;;){const at=this.buffer.indexOf('\r\n\r\n');if(at<0)return;const head=this.buffer.subarray(0,at).toString(),m=head.match(/^content-length:\s*(\d+)\s*$/im);assert(m,head);const size=+m[1];if(this.buffer.length<at+4+size)return;
  const reply={status:+head.split(' ')[1],head,body:this.buffer.subarray(at+4,at+4+size)};this.buffer=this.buffer.subarray(at+4+size);const w=this.wait.shift();if(w){clearTimeout(w.timer);w.resolve(reply);}else this.queue.push(reply);}}
 next(){if(this.queue.length)return Promise.resolve(this.queue.shift());if(this.closed)return Promise.reject(Error('EOF before response'));return new Promise((resolve,reject)=>{const w={resolve,reject};w.timer=setTimeout(()=>{this.wait=this.wait.filter(x=>x!==w);reject(Error('HTTP response deadline'));},3500);this.wait.push(w);});}
 raw(data){this.socket.write(data);return this.next();}
 request(method,target,body=Buffer.alloc(0),headers=''){body=Buffer.from(body);return this.raw(Buffer.concat([Buffer.from(`${method} ${target} HTTP/1.1\r\nHost: frozen\r\nContent-Length: ${body.length}\r\n${headers}\r\n`),body]));}
 async eof(){if(this.closed)return;await new Promise((r,j)=>{const timer=setTimeout(()=>j(Error('connection was not closed')),3000);this.socket.once('close',()=>{clearTimeout(timer);r();});});}
 destroy(){this.socket.destroy();}
}
async function connect(server,p,secure=false){const until=Date.now()+30000;for(;;){let socket;try{socket=secure?tls.connect({host:'127.0.0.1',port:p,servername:'localhost',ca:fs.readFileSync(path.join(__dirname,'tls/ca.pem'))}):net.createConnection({host:'127.0.0.1',port:p});await new Promise((r,j)=>{socket.once(secure?'secureConnect':'connect',r);socket.once('error',j);});socket.removeAllListeners('error');return new Client(socket);}catch(e){socket?.destroy();if(server.closed||Date.now()>until)throw Error('service did not start: '+server.stdout+server.stderr);await pause(20);}}}
async function exited(server){const code=await Promise.race([server.exit,pause(5000).then(()=>{throw Error('service did not drain');})]);assert.equal(code,0,server.stdout+server.stderr);const report=JSON.parse(server.stdout.trim());assert(report.ok,server.stdout);assert.equal(report.result.value,'0');}
async function released(p){const s=net.createServer();await new Promise((r,j)=>{s.once('error',j);s.listen(p,'127.0.0.1',r);});await new Promise(r=>s.close(r));}
async function backend(name,native){const p=await port(),server=start(name,config(name,p,450),native),clients=[];const open=async()=>{const c=await connect(server,p);clients.push(c);return c;};try{
 let c=await open();assert.equal((await c.request('GET','/health')).status,200);assert.equal((await c.request('GET','/record')).status,404);
 const saved={name:'kept',count:7};assert.deepEqual(JSON.parse((await c.request('PUT','/record',JSON.stringify(saved))).body),saved);
 assert.equal((await c.request('PUT','/record','{broken')).status,400);assert.deepEqual(JSON.parse((await c.request('GET','/record')).body),saved);
 assert.equal((await c.request('PUT','/record',Buffer.from([255]))).status,400);assert.deepEqual(JSON.parse((await c.request('GET','/record')).body),saved);
 assert.equal((await c.request('POST','/record','{}')).status,405);assert.equal((await c.request('GET','/shutdown')).status,405);
 c.socket.write('POST /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\nX-Sum: 1\r\n\r\nGET /health HTTP/1.1\r\nHost: x\r\n\r\n');
 assert.equal((await c.next()).body.toString(),'abcde');assert.equal((await c.next()).status,200);c.destroy();
 for(const [label,raw,status]of [
  ['tail','POST /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n1\r\naXX0\r\n\r\n',400],
  ['trailer','POST /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nContent-Length: 9\r\n\r\n',400],
  ['head','GET / HTTP/1.1\r\nBad Header: x\r\n\r\n',400],
  ['large','POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 1048577\r\n\r\n',413],
  ['expect','POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nExpect: 100-continue\r\n\r\n',417]]){
   const bad=await open();const r=await bad.raw(raw);assert.equal(r.status,status,label);assert(/connection: close/i.test(r.head),r.head);await bad.eof();}
 const old=await open();const closed=await old.raw('GET /health HTTP/1.0\r\nHost: x\r\n\r\n');assert.equal(closed.status,200);assert(/connection: close/i.test(closed.head));await old.eof();
 const mixed=await open();assert.equal((await mixed.request('GET','/health','', 'Connection: keep-alive, CloSE\r\n')).status,200);await mixed.eof();
 const idle1=await open(),idle2=await open(),health=await open();assert.equal((await health.request('GET','/health')).status,200);await idle1.eof();await idle2.eof();health.destroy();
 const drip=await open();drip.socket.write('POST /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n');const timer=setInterval(()=>{if(!drip.closed)drip.socket.write('1\r\na\r\n');},80);try{await drip.eof();}finally{clearInterval(timer);}
 c=await open();assert.deepEqual(JSON.parse((await c.request('GET','/record')).body),saved);assert.equal((await c.request('DELETE','/record')).status,200);assert.equal((await c.request('GET','/record')).status,404);
 const stats=JSON.parse((await c.request('GET','/stats')).body);assert.equal(stats.record,false);assert(stats.requests>0);c.destroy();
 const partial=await open();partial.socket.write('POST /record HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\nx');const stop=await open();assert.equal((await stop.request('POST','/shutdown')).status,200);await exited(server);await partial.eof();await released(p);
 let usage=null;if(native){usage=JSON.parse(fs.readFileSync(path.join(work,name+'-native/usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 return {backend:name,recordState:true,badJsonKeepsState:true,invalidUtf8KeepsState:true,methodChecks:true,strictChunks:true,pipelinedAfterChunk:true,connectionClose:true,idleSlotsRecover:true,totalDeadlineNotReset:true,bodyShutdown:true,portReleased:true,nativeExecutions:usage?.executions||null};
 }finally{for(const c of clients)c.destroy();if(!server.closed)server.child.kill();}}
async function secureShutdown(native){const name=native?'native-tls':'managed-tls',p=await port(),server=start(name,config(name,p,5000,true),native);let partial,stop;try{partial=await connect(server,p,true);partial.socket.write('POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\nx');stop=await connect(server,p,true);assert.equal((await stop.request('POST','/shutdown')).status,200);await exited(server);await partial.eof();await released(p);let executions=null;if(native){const usage=JSON.parse(fs.readFileSync(path.join(work,name+'-native/usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);executions=usage.executions;}return {backend:name,verifiedCA:true,partialBodyShutdown:true,portReleased:true,nativeExecutions:executions};}finally{partial?.destroy();stop?.destroy();if(!server.closed)server.child.kill();}}
async function main(){const scenarios=[await backend('managed',false),await backend('native',true),await secureShutdown(false),await secureShutdown(true)];
 const file=config('invalid',await port(),5000);fs.writeFileSync(file,fs.readFileSync(file,'utf8').replace('workers=2','workers=0'));const r=spawnSync(binary,['run','examples/http-service/main.cer','--allow-io','--json','--',relative(file)],{cwd:root,encoding:'utf8',windowsHide:true,timeout:15000});
 fs.writeFileSync(path.join(work,'invalid.stdout.log'),r.stdout||'');assert.equal(r.status,1,r.stdout+r.stderr);const report=JSON.parse(r.stdout);assert(!report.ok);assert(report.stdout.includes('invalid service setting: service.workers'),r.stdout);scenarios.push({case:'invalid-config',exitCode:1,diagnostic:true});
 const directory=fs.mkdtempSync(path.join(work,'check-only-')),output=path.join(directory,'no-output');const checked=spawnSync(binary,['run','examples/http-service/main.cer','--allow-io','--json','--check','--native-segments',output,'--',relative(path.join(directory,'missing.conf'))],{cwd:root,encoding:'utf8',windowsHide:true,timeout:15000});
 fs.writeFileSync(path.join(work,'check.stdout.log'),checked.stdout||'');assert.equal(checked.status,0,checked.stdout+checked.stderr);const check=JSON.parse(checked.stdout);assert(check.ok&&check.checkedOnly);assert.equal(check.stdout,'');assert(!fs.existsSync(output));scenarios.push({case:'native-check-only',noConfigRead:true,noCompilationOutput:true});
 const summary={scope:'frozen-1.0-F1-F2',serviceMode:true,requestTimeoutMs:2000,scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));}
module.exports={config,start,connect,exited,released,port,pause,active,work};
if(require.main===module)main().catch(e=>{console.error(e.stack);process.exitCode=1;}).finally(()=>{for(const s of active)s.child.kill();});
