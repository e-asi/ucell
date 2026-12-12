/** Run in series on one machine. Rotate layer, reference and worker order between rounds.
 * --quick checks the protocol and result invariants, using the original request sizes. */
import fs from 'node:fs';
import crypto from 'node:crypto';
import path from 'node:path';
import readline from 'node:readline';
import {spawn,execFileSync} from 'node:child_process';
import {parseArgs} from 'node:util';
import {fileURLToPath} from 'node:url';
import {median,p99,appendCSV} from './data.mjs';

const {values:o}=parseArgs({options:{bin:{type:'string'},out:{type:'string'},suite:{type:'string',default:'all'},
  quick:{type:'boolean'},help:{type:'boolean'}}});
if(o.help||!o.bin||!o.out){
  console.log('node run.mjs --bin BUILD_DIR --out NEW_RESULTS [--suite all|layers|prepare|mixed|single] [--quick]');
  process.exit(o.help?0:2);
}
const suite=o.suite;
if(!['all','layers','prepare','mixed','single'].includes(suite)) throw Error('Unknown suite');
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'../../..');
const bin=path.resolve(o.bin),out=path.resolve(o.out),ext=process.platform==='win32'?'.exe':'';
const build=JSON.parse(fs.readFileSync(path.join(bin,'build.json')));
fs.mkdirSync(out,{recursive:true});
if(fs.readdirSync(out).length)throw Error('Choose an empty results directory');
const source = path.join(bin,'source-current');
const workload=crypto.createHash('sha256')
  .update(fs.readFileSync(path.join(source,'tests/performance/hosted/worker.cer'),'utf8').replaceAll('\r\n','\n')).digest('hex');
// The benchmark asserts that the resumable frame is actually used.
const guestEnv={...process.env,CEL_EXPERIMENTAL_ACTOR_NATIVE_JIT:'0'};
const metadata={suite,workload,quick:!!o.quick,started:new Date(),build,actorNativeJit:false};
function recordStatus(status){
  fs.writeFileSync(path.join(out,'run.json'),JSON.stringify({...metadata,status},null,2)+'\n');
}
recordStatus('running');
const exe=n=>path.join(bin,n+ext);
const invoke=(name,args,cwd=root)=>execFileSync(exe(name),args,{cwd,env:guestEnv,encoding:'utf8',timeout:60000,maxBuffer:8*1024*1024});
const counters=new Map();
function layers(){
  const modes=['ordinary','one','cap','frame','actor','rust'];
  const repeats=o.quick?1:8;
  for(let rep=0;rep<repeats;rep++)for(let k=0;k<modes.length;k++){
    const mode=modes[(rep+k)%modes.length];
    const rows=invoke('current',['layer',mode],source).trim().split(/\r?\n/).map((line,n)=>{
        const [m,i,ns,steps,fuel,polls]=line.split(',');
        if(m!==mode||+i!==60+n||![ns,steps,fuel,polls].every(v=>v!==undefined&&Number.isSafeInteger(+v)&&+v>=0)||+ns===0)throw Error(line);
        const frame=['one','cap','frame'].includes(mode);
        if(mode==='one'&&+polls!==1)throw Error('Expected one poll');
        // Use the request index to compare identical seeds across all frame budgets.
        for(const [key,value] of [[mode+'/'+i,[steps,fuel,frame?polls:''].join('/')],
          ...(['one','cap','frame','actor'].includes(mode)?[['frame-cost/'+i,steps+'/'+fuel]]:[])]){
          if(counters.has(key)&&counters.get(key)!==value)throw Error('Step/fuel/poll mismatch '+key);
          counters.set(key,value);
        }
        return {rep,ver:'current',mode,i:+i,ns:+ns,steps:+steps,fuel:+fuel,polls:frame?+polls:''};
    });
    if(rows.length!==300)throw Error('Expected 300 measured requests');
    appendCSV(out,'layer-samples',rows);
    appendCSV(out,'layer-runs',[{rep,ver:'current',mode,us:median(rows.map(r=>r.ns))/1000,
      steps:median(rows.map(x=>x.steps)),fuel:median(rows.map(x=>x.fuel)),polls:rows[0].polls===''?'':median(rows.map(x=>x.polls))}]);
  }
}
function prepare(){
  // Each subprocess starts with a parsed/lowered handler and a cold JIT. Each row
  // measures the creation of a fresh executable, even within the same process.
  for(let rep=0;rep<(o.quick?1:8);rep++){
    const rows=invoke('prepare-current',[],source).trim().split(/\r?\n/).map((line,i)=>{
      const [mode,index,ns]=line.split(',');
      if(mode!=='compile'||+index!==i||!(+ns>0))throw Error(line);
      return {rep,version:'current',i,ns:+ns};
    });
    if(rows.length!==22)throw Error('Expected 22 fresh JIT executables');
    appendCSV(out,'prepare',rows);
  }
}

async function mixedRound(repeat,w,engine,single){
  const guest=engine==='current',beam=engine.startsWith('erlang'),bg=4*w;
  const prog=beam?'erl':exe(guest?engine:'tokio');
  // Slice budget handed to the runtime: VM steps for cel, business iterations for Tokio.
  const quantum=guest?4096:engine==='tokio8'?8:256;
  const args=beam?['-noshell','+S',w+':'+w,'-pa',path.join(bin,engine),'-s','handler_bench','main','-extra',bg]:
    [w,quantum,bg,engine];
  const child=spawn(prog,args.map(String),{cwd:guest?source:root,env:guest?guestEnv:process.env,windowsHide:true,stdio:['ignore','pipe','pipe']});
  let stderr='';child.stderr.on('data',chunk=>stderr+=chunk);
  const closed=new Promise(resolve=>{child.once('error',e=>{stderr+=e.message;resolve(-1)});child.once('close',resolve)});
  const timeout=setTimeout(()=>child.kill(),35000);
  try {
    let port;
    const handshake=[];
    for await(const line of readline.createInterface({input:child.stdout})){
      if(/^\d+$/.test(line.trim())){port=Number(line);break}
      handshake.push(line);
    }
    if(!Number.isInteger(port)||port<=0||port>65535)throw Error('Server failed to start: '+stderr);
    // The guest server echoes the budget it received and the budget it will run.
    // Any silent clamp would make every label in the results wrong.
    if(guest){
      const found=/budget,(\d+),(\d+)/.exec(handshake.join('\n'));
      if(!found)throw Error('Server did not report its slice budget: '+stderr);
      const[requested,effective]=[+found[1],+found[2]];
      if(requested!==quantum)throw Error(`Server received budget ${requested}, driver sent ${quantum}`);
      if(effective!==requested)throw Error(`Requested slice budget ${requested} but the runtime executes ${effective}`);
    }
    const lines=invoke('client',[String(port)]).trim().split(/\r?\n/);
    if(await closed!==0)throw Error(stderr);
    const samples=[],counts=[],prefix=single?'single-check':'ref-mixed';
    const id={repeat,workers:w,load:'busy',engine};
    for(const line of lines){
      const [kind,...fields]=line.split(',');
      const a=fields.map(Number);
      if(!a.every(n=>Number.isSafeInteger(n)&&n>=0))throw Error(line);
      if(kind==='C'&&a.length===2){
        counts.push({...id,actor:a[0],completed:a[1]});
      }else if(kind==='S'&&a.length===7&&a[0]===samples.length&&a[1]<=a[6]&&a[6]<=a[2]&&a[3]+a[5]===a[4]){
        samples.push({...id,i:a[0],cel_mailbox_or_reference_dispatch_ns:a[1],reply_ns:a[2],rtt_ns:a[3],
          due_to_response_ns:a[4],producer_late_ns:a[5],submit_to_start_ns:a[6]});
      }else throw Error(line);
    }
    if(samples.length!==850||counts.length!==bg||new Set(counts.map(c=>c.actor)).size!==bg||
       counts.some(c=>c.actor>=bg||!c.completed))throw Error('Incomplete or stalled mixed workload');
    appendCSV(out,prefix+'-samples',samples);appendCSV(out,prefix+'-counts',counts);
    // The server counts long completions by reply timestamp. The client keeps its
    // independently scheduled sends, including late arrivals, in the raw data.
    const timed=samples.slice(150);
    const tail=key=>p99(timed.map(r=>r[key]))/1000;
    const rps=counts.reduce((n,c)=>n+c.completed,0)/1.4;
    const row={repeat,w,load:'busy',engine,rps,q99:tail('cel_mailbox_or_reference_dispatch_ns'),
      dispatch99:tail('submit_to_start_ns'),due99:tail('due_to_response_ns')};
    appendCSV(out,single?'single-check-runs':'mixed-runs',[row]);
    console.log(repeat,w,engine,Math.round(rps)+' req/s',row.dispatch99+' us dispatch P99');
  }finally{clearTimeout(timeout);child.kill();}
}
async function mixed(single){
  // Keep the historical thread order and the frequency of each reference run.
  // In full mode each reference appears 6 times per worker count and cel 12.
  const refs=['erlang','tokio256','tokio8','erlang8'];
  for(let r=0;r<(o.quick?1:single?16:12);r++)for(const w of single?[1]:r%2?[4,1]:[1,4]){
    const group=single?['current']:o.quick?['current',...refs]:
      r%2?[refs[r%4],'current',refs[(r+1)%4]]:['current',refs[r%4],refs[(r+1)%4]];
    for(const engine of group)await mixedRound(r,w,engine,single);
  }
}
if(suite==='all'||suite==='layers')layers();
if(suite==='all'||suite==='prepare')prepare();
if(suite==='all'||suite==='mixed')await mixed(false);
if(suite==='all'||suite==='single')await mixed(true);
recordStatus('complete');
console.log('Results: '+out);
