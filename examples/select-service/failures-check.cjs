// Malformed frames take ? early returns and close resources on both backends.
const fs=require('fs'),path=require('path'),net=require('net'),assert=require('assert'),{spawn}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/propagation-frame-errors'));
fs.mkdirSync(work,{recursive:true});const children=[],sockets=[];const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
const watchdog=setTimeout(()=>{for(const socket of sockets)socket.destroy();for(const child of children)child.kill();},55000);
async function freePort(){const server=net.createServer();await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));const p=server.address().port;await new Promise(resolve=>server.close(resolve));return p;}
async function scenario(native,invalidUtf8){
 const p=await freePort(),name=(native?'native':'managed')+'-'+(invalidUtf8?'utf8':'json'),directory=path.join(work,name),args=['run-project',__dirname,'app','--allow-io','--json'];if(native)args.push('--native-segments',directory);args.push('--','127.0.0.1:'+p);
 let stdout='',stderr='',closed=false;const child=spawn(path.join(root,'target/debug/ucell.exe'),args,{cwd:root,windowsHide:true,stdio:['ignore','pipe','pipe']});children.push(child);child.stdout.on('data',b=>stdout+=b);child.stderr.on('data',b=>stderr+=b);
 const ended=new Promise((resolve,reject)=>{child.on('error',reject);child.on('close',status=>{closed=true;fs.writeFileSync(path.join(work,name+'.stdout.log'),stdout);fs.writeFileSync(path.join(work,name+'.stderr.log'),stderr);resolve(status);});});
 let socket;for(let i=0;i<1500;i++){const attempt=net.createConnection({host:'127.0.0.1',port:p});try{await new Promise((resolve,reject)=>{attempt.once('connect',resolve);attempt.once('error',reject);});socket=attempt;break;}catch(error){attempt.destroy();if(closed)throw Error(stdout+stderr);await delay(10);}}
 assert(socket,'listener not ready');sockets.push(socket);socket.on('error',()=>{});let received=0;socket.on('data',data=>received+=data.length);const socketClosed=new Promise(resolve=>socket.once('close',resolve));
 const bytes=invalidUtf8?Buffer.from([255]):Buffer.from('{'),header=Buffer.alloc(4);header.writeUInt32BE(bytes.length);socket.write(Buffer.concat([header,bytes]));await socketClosed;
 const status=await ended,report=JSON.parse(stdout);assert.equal(status,report.exitCode);assert(report.ok,stdout);assert.equal(report.result.value.variant,'Err');assert.equal(received,0,'response sent after failed conversion');
 const listener=net.createServer();await new Promise((resolve,reject)=>listener.once('error',reject).listen(p,'127.0.0.1',resolve));await new Promise(resolve=>listener.close(resolve));
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 return{backend:native?'native':'managed',failure:invalidUtf8?'invalid-utf8':'invalid-json',propagated:true,noWriteAfterError:true,streamAndListenerClosed:true};
}
async function main(){const scenarios=[];for(const native of [false,true])for(const utf8 of [true,false])scenarios.push(await scenario(native,utf8));const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));}
main().catch(error=>{console.error(error.stack);process.exitCode=1;}).finally(()=>{clearTimeout(watchdog);for(const socket of sockets)socket.destroy();for(const child of children)child.kill();});
