// Render the three comparable matrices after summarize.mjs has verified the raw histograms.
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
const base=path.resolve(process.argv[2]), kinds=['ordered_set','bag','duplicate_bag'];
const read=(dir,name)=>JSON.parse(fs.readFileSync(path.join(dir,name)));
const legacy=read(path.join(base,'../t24-managed-point'),'manifest.json');
const f=(v,places=1)=>v.toFixed(places);
const count=v=>v.toLocaleString('en-US');
const ratio=r=>`${f(r.median,3)}×（${f(r.min,3)}–${f(r.max,3)}）`;
const lines=['# T2.4 三种托管表的逐请求测量','',
    '每种表单独比较强引用版和局部读保护版。每次请求包括本地 Actor 调度、表操作和回复。热点使用同一个键，均匀负载使用 1024 个键。各核数取 CPU `16,18,20,22,24,26,28,30` 的对应前缀。','',
    '表中两列绝对值为强引用版 → 局部读保护版的各自跨轮中位数。吞吐比和 P99 比为同轮候选值除以基线值，先配对再取中位数。括号给出各轮最小值和最大值。',''];
let shared;
let samples=0,requests=0;
for(const kind of kinds){
    const dir=path.join(base,kind),m=read(dir,'manifest.json'),rows=read(dir,'summary.json');
    assert.equal(m.table,kind);
    assert.deepEqual(m.cpus,legacy.cpus);
    for(const field of ['cpu','os','warmups_ms','window_ms','min_requests','initial_pairs','extra_pairs','gates','native_actor_jit'])assert.deepEqual(m[field],legacy[field]);
    for(const v of ['strong','scoped']){
        assert.equal(m.build.binaries[v].slot_sha256,legacy.build.binaries[v].slot_sha256);
        assert.equal(m.build.binaries[v].fresh_vm_compilation,true);
    }
    assert.notEqual(m.build.binaries.strong.sha256,m.build.binaries.scoped.sha256);
    const profile={build:m.build,runner:m.runner_sha256,topology:m.topology,cpus:m.cpus,gates:m.gates,window:m.window_ms,warmups:m.warmups_ms,minimum:m.min_requests};
    if(shared)assert.deepEqual(profile,shared); else shared=profile;
    assert.equal(m.histograms_sha256,createHash('sha256').update(fs.readFileSync(path.join(dir,'histograms.ndjson.gz'))).digest('hex'));
    const cells=new Map(rows.map(row=>[row.key,row]));
    assert.equal(cells.size,32);
    assert.equal(m.samples,rows.reduce((a,r)=>a+2*r.pairs,0));
    const n=rows.reduce((a,r)=>a+r.strong.requests+r.scoped.requests,0);
    const trials=fs.readFileSync(path.join(dir,'trials.ndjson'),'utf8').trimEnd().split('\n').map(JSON.parse);
    assert.equal(trials.length,m.samples);
    assert.equal(trials.reduce((sum,r)=>sum+r.reads+r.writes,0),n);
    samples+=m.samples; requests+=n;
    const operation=kind==='ordered_set'?'读为 get，写为 put。':'读为 contains，写按键和调用者依次执行首次插入、重复插入及删除对象，每个请求只执行一个表原语。';
    lines.push(`## \`${kind}\``,'',`${operation} 本表共 ${m.samples} 个进程样本、${count(n)} 次计时请求。32 组中有 ${m.repeat_cells.length} 组按规则从 8 对加测至 16 对。`,'',
        '| 物理核 | 键分布 | 写占比 | 配对轮数 | 吞吐（千请求/秒） | 请求 P99（µs） | 配对吞吐比 | 配对 P99 比 |',
        '|---:|---|---:|---:|---:|---:|---:|---:|');
    for(const layout of ['hot','uniform'])for(const cores of [1,2,4,8])for(const pct of [0,10,50,100]){
        const r=cells.get([cores,layout,pct].join('/')); assert(r);
        const pair=(k,scale)=>[r.strong,r.scoped].map(v=>f(v[k].median/scale)).join(' → ');
        lines.push(`| ${cores} | ${layout==='hot'?'热点':'均匀'} | ${pct}% | ${r.pairs} | ${pair('kreq_s',1)} | ${pair('p99_ns',1000)} | ${ratio(r.throughput_ratio)} | ${ratio(r.p99_ratio)} |`);
    }
    const outside=(name,gate)=>rows.filter(r=>r[name].median>gate).length;
    const cost=layout=>f(1000/cells.get('1/'+layout+'/0').scoped.kreq_s.median,2);
    lines.push('',`候选版单核热点与均匀纯读的摊销墙钟成本分别为 ${cost('hot')} 和 ${cost('uniform')} µs/请求。32 组中，每请求耗时的配对中位数超过 +5% 参考线的有 ${outside('ns_per_request_ratio',1.05)} 组，请求 P99 超过 +10% 的有 ${outside('p99_ratio',1.10)} 组。`,'',
        `[构建、绑核及加测清单](./${kind}/manifest.json) · [延迟频数](./${kind}/histograms.ndjson.gz) · [逐轮样本](./${kind}/trials.ndjson) · [汇总](./${kind}/summary.json) · [分别统计读和写的 P99](./${kind}/by-operation.json)`,'');
    if(kind!=='ordered_set'){
        const steps=[0,0,0];
        for(const r of trials)r.bag_write_steps.forEach((n,i)=>steps[i]+=n);
        assert(steps.every(n=>n>0));assert.equal(steps.reduce((a,b)=>a+b),trials.reduce((sum,r)=>sum+r.writes,0));
        lines.push(`两端合计的计时写请求中，首次插入 ${count(steps[0])} 次、重复插入 ${count(steps[1])} 次、删除对象 ${count(steps[2])} 次。写延迟统计包含这三类请求。`,'');
    }
}
lines.push(`三种表共 96 组、${count(samples)} 个进程样本、${count(requests)} 次计时请求。各类型的 P99 单独计算。原有 [set 对照](../t24-managed-point/summary.json)使用此前的独立构建和采样。`,'');
fs.writeFileSync(path.join(base,'report.md'),lines.join('\n'));
