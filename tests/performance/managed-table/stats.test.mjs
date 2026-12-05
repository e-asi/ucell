import test from 'node:test';
import assert from 'node:assert/strict';
import {extract,repeat,summarize} from './stats.mjs';

const sample={cores:1,actors:1,workers:1,cpus:[16],mask:'0x10000',layout:'hot',pct:50,
    probes:{get:{fuel:62,metered:true,backend:'cranelift-jit',jit_frames:'resumable'},put:{fuel:27,metered:true,backend:'cranelift-jit',jit_frames:'resumable'}},
    reads:5000,writes:5000,verified:true,wall_ns:250000000,hist:[[100,5000,4899],[300,0,1],[900,0,100]]};
test('request P99 uses exact ranks and weights for pooled, read and write samples',()=>{
    const r=extract(sample);
    assert.deepEqual([r.p99_ns,r.read_p99_ns,r.write_p99_ns,r.kreq_s],[300,100,900,40]);
    assert.throws(()=>extract({...sample,hist:sample.hist.slice(0,-1)}));
    const pure=extract({...sample,pct:0,writes:0,reads:10000,hist:[[100,10000,0]]});
    assert.equal(pure.write_p99_ns,null);
});
test('quick runs require exactly 2000 completed requests across all workers',()=>{
    for(const n of [1999,2000,2001]){
        const r={...sample,pct:0,reads:n,writes:0,wall_ns:5e6,hist:[[100,n,0]]};
        if(n===2000){assert.equal(extract(r,true).read_p99_ns,100);assert.throws(()=>extract(r));}
        else assert.throws(()=>extract(r,true));
    }
});
test('bag write-phase totals account for every measured write',()=>{
    const p=sample.probes.put,probes={contains:p,insert:p,repeat_insert:p,delete_object:p};
    const bag={...sample,table:'duplicate_bag',probes,bag_write_steps:[1800,1650,1550]};
    assert.equal(extract(bag).write_p99_ns,900);
    assert.throws(()=>extract({...bag,bag_write_steps:[1800,1650,1549]}));
    assert.throws(()=>extract({...bag,probes:sample.probes}));
});
test('pairs are matched within trial before computing the median and deciding on extra runs',()=>{
    const r=extract(sample),rows=[];
    for(let i=0;i<8;i++){
        for(const [j,variant] of ['strong','scoped'].entries()){
            rows.push({...r,trial:i+1,position:(i+j)%2,variant,kreq_s:(i+1)*(j+1),p99_ns:j?110+i:110});
        }
    }
    const [s]=summarize(rows.reverse());
    assert.equal(s.throughput_ratio.median,2);
    assert.equal(repeat(s),false);
    assert.equal(repeat({...s,p99_ratio:{min:1.02,max:1.20}}),true);
    assert.throws(()=>summarize(rows.slice(1)));
});
