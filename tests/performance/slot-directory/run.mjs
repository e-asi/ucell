// Windows x64, from any directory: node run.mjs <new-output-dir> [trials] [sample-ms]
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import crypto from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';

const here=path.dirname(fileURLToPath(import.meta.url)), root=path.resolve(here,'../../..');
const out=path.resolve(process.argv[2]??path.join(root,'target','t22-run-'+Date.now()));
const trials=Number(process.argv[3]??8), ms=Number(process.argv[4]??240);
assert(Number.isInteger(trials)&&trials>=4&&trials%4===0&&Number.isInteger(ms)&&ms>=100);
fs.mkdirSync(out,{recursive:true});
const file=n=>path.join(out,n), raw=file('trials.ndjson');
for (const n of ['trials.ndjson','manifest.json','summary.json']) assert(!fs.existsSync(file(n)), 'use a new output directory');
const cmd=(name,args)=>execFileSync(name,args,{cwd:root,encoding:'utf8'}).trim();
const target=path.join(root,'target/t22-throughput'), bin=path.join(target,'release/t22-slot-bench.exe');
const build=['build','--release','--offline','--locked','--manifest-path',path.join(here,'Cargo.toml'),'--target-dir',target];
execFileSync('cargo',build,{cwd:root,stdio:'inherit'});
const topology=JSON.parse(cmd(bin,['topology']));
const clusters=new Map();
for(const c of topology.cpus.filter(c=>c.eligible).sort((a,b)=>a.cpu-b.cpu)){
    const cores=clusters.get(c.llc)??new Map();
    if(!cores.has(c.core)) cores.set(c.core,c.cpu);
    clusters.set(c.llc,cores);
}
// Use nested prefixes in one cache domain. Break equal-size ties away from CPU 0.
const [llc,selected]=[...clusters].sort((a,b)=>b[1].size-a[1].size || b[0]-a[0])[0];
const cpus=[...selected.values()].slice(0,8);assert.equal(cpus.length,8,'need eight distinct allowed cores in one LLC');
const sha=p=>crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex');
const old=path.join(here,'before_quota_fix.rs'), key='src/cel-nested-vm/src/concurrent/slot_dir.rs';
const historical=JSON.parse(fs.readFileSync(path.join(root,'tests/performance/measure/history/2026-12-04/t06-resumable/manifest.json')));
assert.equal(sha(old),historical.source.changedInputs.find(f=>f.path===key).sha256.toLowerCase());
const previous=JSON.parse(fs.readFileSync(path.join(root,'tests/performance/measure/history/2026-12-04/t22-directory/manifest.json')));
assert.equal(sha(path.join(here,'before_scoped_read.rs')),previous.source_sha256[key]);
const inputs=[...['affinity.rs','bench.rs','before_quota_fix.rs','before_scoped_read.rs','Cargo.toml','Cargo.lock','run.mjs','summarize.mjs'].map(f=>path.join(here,f)),path.join(root,key)];
const manifest={head:cmd('git',['rev-parse','HEAD']),cpu:os.cpus()[0].model.trim(),os:os.version()+' '+os.release(),
    cpuSets:topology,llc,cpus,trials,sample_ms:ms,warmups_ms:[20,20,20,20],keys:{hot:1,uniform:1024},
    write_percent:[0,10,50,100],baseline:'strong',candidate:'scoped',variants:{pure_read:['epoch','strong','scoped','locked'],with_writes:['strong','scoped']},
    gates:{single_core_lookup_ns_lt:80,eight_core_read_ratio_gt:5,non_target_ns_regression_pct_max:5},
    source_sha256:Object.fromEntries(inputs.map(p=>[path.relative(root,p).split(path.sep).join('/'),sha(p)])),
    binary_sha256:sha(bin),rustc:cmd('rustc',['-Vv']),cargo:cmd('cargo',['-V']),node:process.version,
    build:'cargo build --release --offline --locked --manifest-path tests/performance/slot-directory/Cargo.toml --target-dir target/t22-throughput',
    build_env:Object.fromEntries(Object.entries(process.env).filter(([k])=>/^(RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_BUILD_TARGET|CARGO_PROFILE_RELEASE_.*)$/.test(k))),
    started:new Date().toISOString()};
const save=()=>fs.writeFileSync(file('manifest.json'),JSON.stringify(manifest,null,2)+'\n');
save();
const cases=[];
for (const cores of [1,2,4,8]) for(const layout of ['hot','uniform']) for(const pct of manifest.write_percent) cases.push({cores,layout,pct});
function rotate(a,n){return [...a.slice(n%a.length),...a.slice(0,n%a.length)];}
for(let trial=0;trial<trials;trial++){
    const order=rotate(cases,Math.floor(trial/2)*7);if(trial%2)order.reverse();
    for(const {cores,layout,pct} of order){
        const variants=pct===0?manifest.variants.pure_read:manifest.variants.with_writes;
        const seq=rotate(variants,Math.floor(trial/2)+(layout==='hot'?0:1)+Math.log2(cores));if(trial%2)seq.reverse();
        for(const [position,variant] of seq.entries()){
            const chosen=cpus.slice(0,cores);
            const row=JSON.parse(cmd(bin,[variant,chosen.join(','),layout,String(pct),String(ms)]));
            assert.deepEqual(row.cpus,chosen);assert(row.verified && row.ns>=ms*1e6 && row.reads+row.writes>0);
            assert.equal(row.writes*100,(row.reads+row.writes)*pct);
            fs.appendFileSync(raw,JSON.stringify({trial:trial+1,position,variant,cores,layout,pct,...row})+'\n');
        }
    }
    console.log(`Completed trial ${trial+1}/${trials}`);
}
manifest.completed=new Date().toISOString();manifest.trials_sha256=sha(raw);save();
execFileSync(process.execPath,[path.join(here,'summarize.mjs'),out],{stdio:'inherit'});
