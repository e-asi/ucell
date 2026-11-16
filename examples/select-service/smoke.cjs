const fs=require('fs'),path=require('path'),net=require('net'),assert=require('assert'),{spawn}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/select-service-check'));
fs.mkdirSync(work,{recursive:true});const sockets=[],children=[];const nativeOnly=process.argv.includes('--native-only');
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
const watchdog=setTimeout(()=>{for(const s of sockets)s.destroy();for(const child of children)child.kill();},45000);
async function port(){const s=net.createServer();await new Promise(resolve=>s.listen(0,'127.0.0.1',resolve));const p=s.address().port;await new Promise(resolve=>s.close(resolve));return p;}
async function connect(p,closed){for(let i=0;i<1000;i++){const s=net.createConnection({host:'127.0.0.1',port:p});try{await new Promise((resolve,reject)=>{s.once('connect',resolve);s.once('error',reject);});s.removeAllListeners('error');s.on('error',()=>{});sockets.push(s);return s;}catch(e){s.destroy();if(closed())throw e;await delay(10);}}throw Error('server startup timeout');}
function frame(value){const bytes=Buffer.from(JSON.stringify(value)),head=Buffer.alloc(4);head.writeUInt32BE(bytes.length);return Buffer.concat([head,bytes]);}
async function scenario(native){
 const p=await port(),name=native?'native':'managed';let closed=false,stdout='',stderr='';
 const args=['run-project',__dirname,'app','--allow-io','--timeout-ms','12000','--json'];
 const directory=path.join(work,'native-artifacts');if(native)args.push('--native-segments',directory);
 args.push('--','127.0.0.1:'+p);
 const child=spawn(path.join(root,'target/debug/ucell.exe'),args,{cwd:root,windowsHide:true,stdio:['ignore','pipe','pipe']});children.push(child);
 child.stdout.on('data',b=>stdout+=b);child.stderr.on('data',b=>stderr+=b);
 const ended=new Promise((resolve,reject)=>{child.on('error',reject);child.on('close',code=>{closed=true;fs.writeFileSync(path.join(work,name+'.stdout.log'),stdout);fs.writeFileSync(path.join(work,name+'.stderr.log'),stderr);resolve(code);});});
 const socket=await connect(p,()=>closed);let bytes=Buffer.alloc(0);
 const response=new Promise((resolve,reject)=>{socket.on('data',data=>bytes=Buffer.concat([bytes,data]));socket.once('close',()=>{try{assert(bytes.length>=4);const n=bytes.readUInt32BE();assert.equal(bytes.length,n+4);resolve(JSON.parse(bytes.subarray(4).toString()));}catch(e){reject(e);}});});
 const packet=frame({text:'你好',exact:7});socket.write(packet.subarray(0,2));await delay(5);socket.write(packet.subarray(2));
 assert.deepEqual(await response,{count:1,echo:{exact:7,text:'你好'}});
 const idle=await connect(p,()=>closed);const idleEnd=new Promise(resolve=>idle.once('close',resolve));idle.write(Buffer.from([0,0]));await idleEnd;
 const status=await ended;fs.writeFileSync(path.join(work,name+'.stdout.log'),stdout);fs.writeFileSync(path.join(work,name+'.stderr.log'),stderr);
 assert.equal(status,0,stdout+stderr);const report=JSON.parse(stdout);assert(report.ok,stdout);assert.deepEqual(report.result.value,{variant:'Ok',value:'1'});assert.equal(report.stdout,'select service complete');
 if(native){const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 const binder=net.createServer();await new Promise((resolve,reject)=>binder.once('error',reject).listen(p,'127.0.0.1',resolve));await new Promise(resolve=>binder.close(resolve));
 return{backend:name,createdListenerAdopted:true,jsonState:true,dataWins:true,idleTimerWins:true,portReleased:true};
}
async function main(){const scenarios=[];if(!nativeOnly)scenarios.push(await scenario(false));scenarios.push(await scenario(true));const summary={scenarios,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));}
main().catch(e=>{console.error(e.stack);process.exitCode=1;}).finally(()=>{clearTimeout(watchdog);for(const s of sockets)s.destroy();for(const child of children)child.kill();});
