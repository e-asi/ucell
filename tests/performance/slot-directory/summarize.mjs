import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import assert from 'node:assert/strict';
const dir=process.argv[2], raw=fs.readFileSync(path.join(dir,'trials.ndjson'));
const m=JSON.parse(fs.readFileSync(path.join(dir,'manifest.json')));
assert.equal(crypto.createHash('sha256').update(raw).digest('hex'),m.trials_sha256);
const rows=raw.toString().trim().split('\n').map(s=>JSON.parse(s));
const variants=m.variants??{pure_read:['epoch','strong','scoped','locked'],with_writes:['epoch','strong']};
const coresList=[1,2,4,8], layouts=['hot','uniform'];
const modes=pct=>pct===0?variants.pure_read:variants.with_writes;
assert.equal(rows.length,m.trials*coresList.length*layouts.length*m.write_percent.reduce((n,p)=>n+modes(p).length,0));
const stats=a=>{
    assert.equal(a.length,m.trials);
    const s=[...a].sort((a,b)=>a-b);
    return {median:(s[(s.length-1)>>1]+s[s.length>>1])/2,min:s[0],max:s.at(-1)};
};
const rate=r=>(r.reads+r.writes)*1000/r.ns;
const result=[];
for(const cores of coresList)for(const layout of layouts)for(const pct of m.write_percent){
    const cell=rows.filter(r=>r.cores===cores&&r.layout===layout&&r.pct===pct);
    const byVariant={}, pairs={};
    for(const variant of modes(pct)){
        const trials=cell.filter(r=>r.variant===variant).sort((a,b)=>a.trial-b.trial);
        assert.deepEqual(trials.map(r=>r.trial),Array.from({length:m.trials},(_,i)=>i+1));
        assert(trials.every(r=>r.verified&&r.reads+r.writes>0));
        pairs[variant]=trials.map(rate);
        byVariant[variant]={mops:stats(pairs[variant]),wall_ns_per_op:stats(pairs[variant].map(v=>1000/v)),
            retries_per_op:stats(trials.map(r=>r.retries/(r.reads+r.writes)))};
    }
    const relative={};
    for(const ref of Object.keys(pairs).filter(v=>v!==m.candidate)){
        relative[ref]=stats(pairs[m.candidate].map((v,i)=>v/pairs[ref][i]));
    }
    result.push({cores,layout,pct,byVariant,[m.candidate+'_over']:relative});
}
fs.writeFileSync(path.join(dir,'summary.json'),JSON.stringify(result,null,2)+'\n');
console.log(`Verified ${rows.length} samples in ${result.length} workloads`);
