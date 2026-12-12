// Per-operation P99 within each workload, including the minority operation.
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import {stats,key} from './stats.mjs';
const dir=process.argv[2],read=n=>fs.readFileSync(path.join(dir,n),'utf8');
const rows=read('trials.ndjson').trimEnd().split('\n').map(JSON.parse);
const workloads=JSON.parse(read('summary.json')),out=[];
const bag=['bag','duplicate_bag'].includes(JSON.parse(read('manifest.json')).table);
for(const s of workloads){
    const cell=rows.filter(r=>key(r)===s.key);
    for(const [op,count,field] of [[bag?'contains':'get','reads','read_p99_ns'],[bag?'insert / repeat insert / delete_object':'put','writes','write_p99_ns']]){
        const byVariant={},paired={};
        for(const v of ['strong','scoped']){
            const samples=cell.filter(r=>r.variant===v).sort((a,b)=>a.trial-b.trial);
            assert.equal(samples.length,s.pairs);
            if(samples.every(r=>r[count]===0))continue;
            assert(samples.every(r=>r[count]>0&&r[field]!==null));
            paired[v]=samples.map(r=>r[field]);
            byVariant[v]={requests:samples.reduce((n,r)=>n+r[count],0),p99_ns:stats(paired[v])};
        }
        if(paired.strong)out.push({key:s.key,operation:op,pairs:s.pairs,...byVariant,p99_ratio:stats(paired.scoped.map((n,i)=>n/paired.strong[i]))});
    }
}
assert.equal(out.length,48);
fs.writeFileSync(path.join(dir,'by-operation.json'),JSON.stringify(out,null,2)+'\n');
console.log('Verified separate get/put P99 in 48 workload and operation combinations');
