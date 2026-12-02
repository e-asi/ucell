// node tests/performance/observer-browser.mjs <ucell executable> <Chrome/Edge executable>
import {spawn,execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync} from 'node:fs';
import {join,resolve,dirname} from 'node:path';
import {rm} from 'node:fs/promises';
import {fileURLToPath} from 'node:url';
import {setTimeout as sleep} from 'node:timers/promises';
import assert from 'node:assert/strict';

const [binary,browser]=process.argv.slice(2,4).map(p=>resolve(p));
const rowCount=Number(process.argv[4]??111);
const startMode=process.argv[5]??'runtime';
if(!['runtime','cli'].includes(startMode))throw Error('Expected runtime or cli for Observer startup');
if(!Number.isSafeInteger(rowCount)||rowCount<97||rowCount>4294967295)throw Error('Expected 97 to 4294967295 rows');
if (!binary||!browser) throw Error('Pass paths to UCell and Chrome or Edge');
const scratch=resolve(dirname(fileURLToPath(import.meta.url)),'../../target/tmp');
mkdirSync(scratch,{recursive:true});
const workspace=mkdtempSync(join(scratch,'ucell-observer-'));
const env={...process.env,TMP:workspace,TEMP:workspace,TMPDIR:workspace};
const children=[];
let closeBrowser;
const start=(exe,args,stdio)=>{
  const proc=spawn(exe,args,{cwd:workspace,env,stdio,windowsHide:true});children.push(proc);
  return proc;
};
try {
  const project=join(workspace,'app'),bundle=join(workspace,'sample.ucp');
  mkdirSync(join(project,'src'),{recursive:true});
  writeFileSync(join(project,'ucell.config'),'{app,sample}.\n{entry,main}.\n{src_dirs,["src"]}.\n');
  writeFileSync(join(project,'src','main.cer'),`module main;
async fn main()->Result<u64,String>{
    t=std::table::new(${rowCount},${rowCount*16})?;n:u64=0;
    while n<${rowCount}{
        key=<<n%256,(n/256)%256,(n/65536)%256,(n/16777216)%256>>;
        std::table::put(t,key,<<1,2,3,4>>)?;n+=1;
    }
    ${startMode==='runtime'?'observer:start(0)?;':''}
    await std::time::sleep_ms(60000);return std::table::len(t);
}`);
  execFileSync(binary,['pack',project,'--out',bundle],{cwd:workspace,env,windowsHide:true});
  assert(readFileSync(bundle).includes(Buffer.from('std.observer_assets')));
  const vm=start(binary,['run',bundle,...(startMode==='cli'?['--observer','127.0.0.1:0']:[]),'--timeout-ms','180000','--fuel','2000000000'],['ignore','ignore','pipe']);
  let logs='';vm.stderr.on('data',b=>{logs+=b.toString();});
  async function until(check,label,timeout=15000){
    const deadline=Date.now()+timeout;
    do{const value=await check();if(value)return value;if(vm.exitCode!==null)throw Error('UCell exited '+logs.replace(/#[0-9a-f]+/g,'#…'));await sleep(35);}while(Date.now()<deadline);
    throw Error('timed out: '+label);
  }
  const url=await until(()=>logs.match(/http:\/\/127\.0\.0\.1:\d+\/#[0-9a-f]+/)?.[0],'Observer startup',90000);
  const chrome=start(browser,['--headless=new','--no-first-run','--disable-background-networking','--disable-breakpad','--disable-crash-reporter','--disable-extensions','--disable-gpu','--disable-sync','--remote-debugging-pipe','--user-data-dir='+join(workspace,'profile'),'about:blank'],['ignore','ignore','ignore','pipe','pipe']);
  const requests=[];let handshakes=0,maxRowsFrame=0;
  const pending=new Map();let sequence=0,buffer='';
  const fail=()=>{for(const p of pending.values()){clearTimeout(p.timer);p.reject(Error('Browser exited'));}pending.clear();};
  chrome.once('exit',fail);chrome.stdio[4].setEncoding('utf8');
  chrome.stdio[4].on('data',part=>{
    buffer+=part;let end;
    while((end=buffer.indexOf('\0'))>=0){
      const response=JSON.parse(buffer.slice(0,end));buffer=buffer.slice(end+1);
      if(response.method==='Network.webSocketHandshakeResponseReceived' && response.params.response.status===101)handshakes++;
      if(response.method==='Network.webSocketFrameSent' && response.params.response.opcode===1){
        const q=JSON.parse(response.params.response.payloadData);if(q.view)requests.push(q.view);
      }
      if(response.method==='Network.webSocketFrameReceived' && response.params.response.opcode===1 && requests.at(-1)==='rows'){
        const payload=response.params.response.payloadData;
        const sample=JSON.parse(payload);if(Array.isArray(sample.rows)){
          assert(sample.rows.length<=48);maxRowsFrame=Math.max(maxRowsFrame,Buffer.byteLength(payload));
        }
      }
      const p=pending.get(response.id);if(!p)continue;
      pending.delete(response.id);clearTimeout(p.timer);
      if(response.error)p.reject(Error(response.error.message));else p.resolve(response.result);
    }
  });
  function command(method,params={},sessionId){
    const id=++sequence;return new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{pending.delete(id);reject(Error(method+' timed out'));},7000);
      pending.set(id,{resolve,reject,timer});chrome.stdio[3].write(JSON.stringify({id,method,params,sessionId})+'\0');
    });
  }
  closeBrowser=async()=>{
    if(chrome.exitCode!==null||chrome.signalCode!==null)return;
    const closed=once(chrome,'close').catch(()=>{});
    await command('Browser.close').catch(()=>{});
    await Promise.race([closed,sleep(2000,undefined,{ref:false})]);
  };
  const {targetId}=await command('Target.createTarget',{url:'about:blank'});
  const {sessionId}=await command('Target.attachToTarget',{targetId,flatten:true});
  await command('Network.enable',{},sessionId);
  if(process.env.UCELL_OBSERVER_SCREENSHOT)await command('Emulation.setDeviceMetricsOverride',{width:1280,height:900,deviceScaleFactor:1,mobile:false},sessionId);
  await command('Page.navigate',{url},sessionId);
  async function evaluate(expression){
    const r=await command('Runtime.evaluate',{expression,returnByValue:true},sessionId);
    if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text);
    return r.result.value;
  }
  await until(()=>evaluate("document.querySelector('#state')?.textContent==='已连接' && document.querySelectorAll('#groups fieldset').length===5"),'authenticated System view');
  assert.equal(handshakes,1);
  if(process.env.UCELL_OBSERVER_SCREENSHOT){
    const screenshot=await command('Page.captureScreenshot',{format:'png',captureBeyondViewport:true},sessionId);
    writeFileSync(process.env.UCELL_OBSERVER_SCREENSHOT,Buffer.from(screenshot.data,'base64'));
  }
  assert.equal(await evaluate("document.querySelectorAll('[role=tab]').length"),9);
  const click=id=>evaluate("document.getElementById("+JSON.stringify(id)+").click()");
  for(const [id,condition] of [
    ['load',"document.querySelectorAll('#charts canvas').length>=6 && document.querySelectorAll('#body tr').length>0"],
    ['memory',"document.querySelector('#groups')?.textContent.includes('内存归属') && document.querySelectorAll('#body tr').length>0"],
    ['applications',"document.querySelector('#groups')?.textContent.includes('累计重启')"],
    ['ports',"document.querySelector('#groups')?.textContent.includes('WebSocket')"],
    ['sockets',"document.querySelector('#head')?.textContent.includes('远端地址')"],
    ['trace',"document.querySelector('#groups')?.textContent.includes('已停止')"],
    ['actors',"document.querySelectorAll('#body tr').length>0 && !!document.querySelector('#body button')"]]){
    await click(id);await until(()=>evaluate(condition),id+' live data');
    assert.equal(requests.at(-1),id);
    if(id==='memory'){
      await evaluate("document.querySelector('#actions button').click()");
      await until(()=>evaluate("!document.querySelector('#report').hidden && document.querySelector('#report').textContent.length>0"),'allocator report');
    }
    if(id==='applications'){
      await evaluate("document.querySelectorAll('#actions button')[1].click()");
      await until(()=>evaluate("document.querySelector('#body')?.textContent.includes('main')"),'packaged entry module');
    }
  }
  await evaluate("document.querySelector('#body button').click()");
  await until(()=>evaluate("document.querySelector('#groups')?.textContent.includes('Actor ID')"),'Actor detail');
  await click('load');
  await until(()=>evaluate("document.querySelectorAll('#charts canvas').length>=6"),'load charts');
  const mark=requests.length;await sleep(2300);
  assert(requests.length>mark && requests.slice(mark).every(v=>v==='load'),'only the visible tab may poll');
  if(process.platform==='win32'||process.platform==='linux'){
    assert(await evaluate("Array.from(document.querySelectorAll('#body tr')).some(tr=>tr.cells[3]?.textContent.includes('%'))"),'live worker CPU from two samples');
  }
  await evaluate("document.querySelector('#tables').click()");
  await until(()=>evaluate("Number(document.querySelector('#body tr')?.cells[3]?.textContent.replaceAll(',',''))==="+rowCount+" && !!document.querySelector('#body button')"),'populated shared table',90000);
  await evaluate("document.querySelector('#body button').click()");
  await until(()=>evaluate("document.querySelectorAll('#body tr').length===48 && !document.querySelector('#next').disabled"),'first row page');
  const started=performance.now();
  await evaluate("document.querySelector('#next').click()");
  await until(()=>evaluate("document.querySelector('#page').textContent.includes('第 2 页')"),'next page');
  const latency=performance.now()-started;
  await evaluate("document.querySelector('#prev').click()");
  await until(()=>evaluate("document.querySelector('#page').textContent.includes('第 1 页')"),'previous page');
  await evaluate("document.querySelector('#pause').click()");
  assert.equal(await evaluate("document.querySelector('#pause').textContent"),'继续');
  await sleep(400);const markPause=requests.length;await sleep(1250);assert.equal(requests.length,markPause,'pause suppresses samples');
  assert.equal(await evaluate('location.hash'),'');
  // Simulate the browser visibility transition and exercise the real socket close/reconnect.
  await evaluate("Object.defineProperty(document,'hidden',{configurable:true,value:true});document.dispatchEvent(new Event('visibilitychange'))");
  await until(()=>evaluate("document.querySelector('#state').textContent==='后台暂停'"),'background disconnect');
  const hiddenMark=requests.length;await sleep(1100);assert.equal(requests.length,hiddenMark);
  await evaluate("delete document.hidden;document.dispatchEvent(new Event('visibilitychange'))");
  await until(()=>evaluate("document.querySelector('#state').textContent==='已连接'"),'foreground reconnect');
  assert.equal(requests.length,hiddenMark,'paused tab stays paused after reconnect');
  assert(maxRowsFrame>0 && maxRowsFrame<32768,'bounded table row response for fixed-size fixture');
  console.log(`Packaged Observer: HTTP 101, nine live views, active-tab polling, Actor detail; table rows=${rowCount}, DOM rows=48; largest table page frame=${maxRowsFrame} bytes; next page observed in ${Math.round(latency)} ms; back and pause passed.`);
} finally {
  if(closeBrowser)await closeBrowser();
  for(const proc of children.reverse()){
    if(proc.exitCode===null&&proc.signalCode===null){
      const closed=once(proc,'close').catch(()=>{});proc.kill();await closed;
    }
  }
  if(dirname(workspace)===scratch)await rm(workspace,{recursive:true,force:true,maxRetries:12,retryDelay:200});
}
