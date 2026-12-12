/** Recalculate from individual observations. Round medians and round P99s have equal
 * weight. Pair confidence intervals resample entire old/new rounds, never requests. */
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import assert from 'node:assert/strict';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';
import {history,median,p99,readCSV} from './data.mjs';

const {values,positionals}=parseArgs({allowPositionals:true,options:{json:{type:'boolean'},help:{type:'boolean'}}});
if(values.help){console.log('node analyze.mjs [RESULTS_DIR] [--json]');process.exit(0)}
if(positionals.length>1)throw Error('Expected one results directory');
const dir=positionals.length?path.resolve(positionals[0]):fileURLToPath(history);
const archive=fs.existsSync(path.join(dir,'sha256.json'));
const run=archive?null:JSON.parse(fs.readFileSync(path.join(dir,'run.json')));
if(run && run.status!=='complete')throw Error('Measurement did not finish: '+dir);
const read=n=>readCSV(dir,n);
const exists=n=>fs.existsSync(path.join(dir,n+'.csv'))||fs.existsSync(path.join(dir,n+'.csv.gz'));
const groups=(rows,key)=>{const m=new Map();for(const r of rows){const k=key(r);let g=m.get(k);if(!g){g=[];m.set(k,g);}g.push(r);}return m;};
const summary={layers:{},ablation:{},prepare:{},mixed:{},single:{},pairs:{},work:{},samples:{}};
function same(actual,expected,label){
  if(typeof expected!=='number'||!Number.isFinite(actual)||Math.abs(actual-expected)>1e-7)throw Error(label+': '+actual+' vs '+expected);
}
if(archive)for(const [file,hash] of Object.entries(JSON.parse(fs.readFileSync(path.join(dir,'sha256.json'))))){
  assert.equal(crypto.createHash('sha256').update(fs.readFileSync(path.join(dir,file))).digest('hex'),hash,file);
}
const counts=new Map();
function invariant(k,v){if(counts.has(k))assert.equal(counts.get(k),v,k);else counts.set(k,v)}
for(const ablate of [false,true]){
  const name=ablate?'ablation':'layer-runs';
  if(!exists(name))continue;
  const samples=read(ablate?'ablation-samples':'layer-samples');
  const rounds=read(name);
  const version=r=>ablate?r.variant:r.ver, mode=r=>ablate?'one':r.mode;
  const key=r=>[r.rep,version(r),mode(r)].join('/');
  const data=groups(samples,key);
  assert.equal(rounds.length,data.size);
  summary.samples[name]=samples.length;
  for(const round of rounds){
    const set=data.get(key(round));assert.equal(set?.length,300,key(round));
    same(median(set.map(r=>r.ns))/1000,round.us,key(round));
    if(!ablate){
      for(const field of ['steps','fuel','polls']){
        if(set[0][field]==='')assert.equal(round[field],'');
        else same(median(set.map(r=>r[field])),round[field],key(round)+'/'+field);
      }
    }
    for(const [idx,r] of set.entries()){
      assert.equal(r.i,60+idx);
      invariant(mode(r)+'/'+r.i,[r.steps,r.fuel,r.polls].join('/'));
      if(['one','cap','frame','actor'].includes(mode(r)))invariant('cost/'+r.i,[r.steps,r.fuel].join('/'));
      if(mode(r)==='one')assert.equal(r.polls,1);
    }
  }
  for(const [,rows] of groups(rounds,r=>version(r)+'/'+mode(r))){
    const v=version(rows[0]),us=median(rows.map(r=>r.us));
    if(ablate)summary.ablation[v]=us;else(summary.layers[mode(rows[0])]??={})[v]=us;
  }
  if(!ablate)for(const name of ['ordinary','frame']){
    const rows=samples.filter(r=>r.mode===name);
    summary.work[name]={};
    for(const field of name==='frame'?['steps','fuel','polls']:['steps','fuel']){
      const values=rows.map(r=>r[field]);
      summary.work[name][field]=[Math.min(...values),Math.max(...values)];
    }
  }
}
if(exists('prepare')){
  const data=read('prepare');summary.samples.prepare=data.length;
  for(const [version,rows] of groups(data,r=>r.version)){
    const first=[],warm=[];
    for(const [,round] of groups(rows,r=>r.rep)){
      assert.equal(round.length,22);round.forEach((r,i)=>assert.equal(r.i,i));
      first.push(round[0].ns/1e6);warm.push(median(round.slice(2).map(r=>r.ns/1e6)));
    }
    summary.prepare[version]={processFirst:median(first),warmCompilerFreshCode:median(warm)};
  }
}
let seed=512530;
function interval(pairs){
  if(pairs.length<2)return [median(pairs)];
  const resamples=[];
  for(let i=0;i<20000;i++){
    const draw=Array.from({length:pairs.length},()=>{
      seed=(Math.imul(seed,1664525)+1013904223)>>>0;
      return pairs[Math.floor(seed/4294967296*pairs.length)];
    });resamples.push(median(draw));
  }
  resamples.sort((a,b)=>a-b);
  return [median(pairs),resamples[499],resamples[19499]];
}
for(const single of [false,true]){
  const name=single?'single-check-runs':'mixed-runs',prefix=single?'single-check':'ref-mixed';
  if(!exists(name))continue;
  const rounds=read(name),samples=read(prefix+'-samples');
  summary.samples[name]=samples.length;
  const key=r=>[r.repeat,r.workers??r.w,r.engine].join('/');
  const shorts=groups(samples,key),longs=groups(read(prefix+'-counts'),key);
  assert.equal(shorts.size,rounds.length);assert.equal(longs.size,rounds.length);
  for(const round of rounds){
    const id=key(round),all=shorts.get(id),rates=longs.get(id);
    assert.equal(all.length,850,id);
    all.forEach((r,i)=>{assert.equal(r.i,i);assert.equal(r.producer_late_ns+r.rtt_ns,r.due_to_response_ns);});
    assert.equal(rates.length,4*round.w,id);assert.equal(new Set(rates.map(r=>r.actor)).size,rates.length,id);
    assert(rates.every(r=>r.completed>0),id);
    same(rates.reduce((sum,r)=>sum+r.completed,0)/1.4,round.rps,id);
    const timed=all.slice(150);
    for(const [k,raw] of Object.entries({q99:'cel_mailbox_or_reference_dispatch_ns',dispatch99:'submit_to_start_ns',due99:'due_to_response_ns'}))
      same(p99(timed.map(r=>r[raw]))/1000,round[k],id+'/'+k);
  }
  const dest=single?summary.single:summary.mixed;
  for(const [w,rows] of groups(rounds,r=>r.w)){
    dest[w]={};
    for(const [engine,runs] of groups(rows,r=>r.engine)){
      dest[w][engine]=Object.fromEntries(['rps','q99','dispatch99','due99'].map(k=>[k,median(runs.map(r=>r[k]))]));
    }
    if(dest[w].before&&dest[w].after){
      const delays=[],rates=[];
      for(const [,runs] of groups(rows,r=>r.repeat)){
        const a=runs.find(r=>r.engine==='after'),b=runs.find(r=>r.engine==='before');
        delays.push(a.q99-b.q99);rates.push(a.rps/b.rps);
      }
      const pair=summary.pairs[(single?'single':'mixed')+'/'+w]={queueDiff:interval(delays),higher:delays.filter(x=>x>0).length};
      if(!single)pair.rateRatio=interval(rates);
    }
  }
}
if(!Object.keys(summary.samples).length)throw Error('No completed measurements in '+dir);
if(run){
  const quick=run.quick,expected={};
  const includes=name=>run.suite==='all'||run.suite===name;
  if(includes('layers'))expected['layer-runs']=300*6*(quick?1:8);
  if(includes('prepare'))expected.prepare=22*(quick?1:8);
  // Quick mode runs all four references once per worker count. Full mode interleaves two per round.
  if(includes('mixed'))expected['mixed-runs']=850*2*(quick?5:12*3);
  if(includes('single'))expected['single-check-runs']=850*(quick?1:16);
  assert.deepEqual(summary.samples,expected);
}
if(archive){
  const expected=JSON.parse(fs.readFileSync(path.join(dir,'results.json')));
  assert.deepEqual(summary.samples,{'layer-runs':28800,ablation:33000,prepare:352,'mixed-runs':81600,'single-check-runs':27200});
  for(const [mode,vs] of Object.entries(expected.layers))for(const [i,v] of ['before','after'].entries())same(summary.layers[mode][v],vs[i],mode);
  assert.deepEqual(summary.ablation,expected.ablation);assert.deepEqual(summary.mixed,expected.mixed);
  assert.deepEqual(summary.prepare,expected.prepare);
  assert.deepEqual(summary.work,expected.work);
  for(const w of [1,4]){assert.deepEqual(summary.pairs['mixed/'+w].queueDiff,expected.queueDiff[w]);assert.deepEqual(summary.pairs['mixed/'+w].rateRatio,expected.rateRatio[w]);}
  assert.deepEqual(summary.pairs['single/1'].queueDiff,expected.singleCheck.paired);
  for(const v of ['before','after'])for(const [k,x] of Object.entries(expected.singleCheck[v]))same(summary.single[1][v][k],x,'single/'+v+'/'+k);
}
if(values.json)console.log(JSON.stringify(summary,null,2));
else{
  console.log(archive?'Archived samples and published results verified.':'Recalculated measurements (us, except prepare in ms and rps).');
  for(const [k,v] of Object.entries(summary)){
    if(!Object.keys(v).length)continue;
    console.log('\n'+k);
    if(k==='mixed'||k==='single')for(const [w,rows] of Object.entries(v)){console.log('workers = '+w);console.table(rows)}
    else console.table(v);
  }
}
