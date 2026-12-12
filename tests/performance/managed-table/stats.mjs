import assert from 'node:assert/strict';
export const median=a=>{const s=[...a].sort((a,b)=>a-b);assert(s.length);return (s[(s.length-1)>>1]+s[s.length>>1])/2};
export const stats=a=>({median:median(a),min:Math.min(...a),max:Math.max(...a)});
export const key=r=>[r.cores,r.layout,r.pct].join('/');
export function extract(record, quick=false){
    const {hist,...r}=record;
    const n=r.reads+r.writes;
    assert(r.verified && (quick ? n===2000 && r.wall_ns>0 : n>=10_000 && r.wall_ns>=240e6));
    assert.equal(r.writes*100,n*r.pct);
    assert.equal(r.workers,r.cores);assert.equal(r.actors,r.cores);
    assert.equal(r.mask,'0x'+r.cpus.reduce((v,c)=>v|(1n<<BigInt(c)),0n).toString(16));
    for(const p of Object.values(r.probes))assert(p.fuel>0&&p.metered&&p.backend==='cranelift-jit'&&p.jit_frames==='resumable');
    if(['bag','duplicate_bag'].includes(r.table)){
        assert.deepEqual(Object.keys(r.probes).sort(),['contains','delete_object','insert','repeat_insert']);
        assert.equal(r.bag_write_steps.length,3);
        assert(r.bag_write_steps.every(n=>Number.isSafeInteger(n)&&n>=0));
        assert.equal(r.bag_write_steps.reduce((a,b)=>a+b),r.writes);
    }
    const counts=[n,r.reads,r.writes],acc=[0,0,0],q=[null,null,null];let prev=-1;
    for(const [ns,reads,writes] of hist){
        assert(Number.isSafeInteger(ns)&&ns>prev&&Number.isInteger(reads)&&reads>=0&&Number.isInteger(writes)&&writes>=0&&reads+writes>0);prev=ns;
        for(const [i,k] of [reads+writes,reads,writes].entries()){
            acc[i]+=k;if(counts[i] && q[i]===null && acc[i]>=Math.ceil(counts[i]*.99))q[i]=ns;
        }
    }
    assert.deepEqual(acc,counts);
    return {...r,kreq_s:n*1e6/r.wall_ns,p99_ns:q[0],read_p99_ns:q[1],write_p99_ns:q[2]};
}
export function summarize(rows){
    const cells={};
    for(const r of rows)(cells[key(r)]??=[]).push(r);
    return Object.entries(cells).map(([k,cell])=>{
        const order=v=>cell.filter(r=>r.variant===v).sort((a,b)=>a.trial-b.trial);
        const a=order('strong'),b=order('scoped'),n=a.length;
        assert([8,16].includes(n));assert.equal(b.length,n);
        a.forEach((r,i)=>{assert.equal(r.trial,i+1);assert.equal(b[i].trial,r.trial);assert.notEqual(b[i].position,r.position);assert.deepEqual(r.cpus,b[i].cpus);assert.deepEqual(r.probes,b[i].probes);});
        const both={};for(const [v,rr] of [['strong',a],['scoped',b]])both[v]={requests:rr.reduce((s,r)=>s+r.reads+r.writes,0),
            kreq_s:stats(rr.map(r=>r.kreq_s)),p99_ns:stats(rr.map(r=>r.p99_ns))};
        const paired=f=>stats(b.map((r,i)=>f(r)/f(a[i])));
        return {key:k,cores:b[0].cores,layout:b[0].layout,pct:b[0].pct,pairs:n,...both,
            throughput_ratio:paired(r=>r.kreq_s),ns_per_request_ratio:paired(r=>1/r.kreq_s),p99_ratio:paired(r=>r.p99_ns)};
    });
}
export function repeat(s){
    const crosses=(r,g)=>r.min<g&&r.max>g;
    return crosses(s.ns_per_request_ratio,1.05)||crosses(s.p99_ratio,1.10);
}
