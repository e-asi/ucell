// Build from one private copy of the working tree. Never replace the live VM source.
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'../../..');
const dest=path.resolve(process.argv[2]),stage=path.join(dest,'source');
assert(!fs.existsSync(dest),'use a fresh build directory');
assert(dest.startsWith(path.join(root,'target')+path.sep),'build under repository target');
const run=(bin,args,cwd=root)=>execFileSync(bin,args,{cwd,encoding:'utf8',maxBuffer:64<<20}).trim();
const hash=b=>createHash('sha256').update(b).digest('hex');
const files=run('git',['ls-files','-co','--exclude-standard','-z']).split('\0').filter(p=>p&&(/^(src|vendor|stdlib|include|examples|tests)\//.test(p)||['Cargo.toml','Cargo.lock'].includes(p))&&!p.startsWith('tests/performance/measure/history/'));
const inputs=createHash('sha256');
for(const p of files.sort()){
    const f=path.join(root,p);
    if(!fs.existsSync(f))continue;
    const bytes=fs.readFileSync(f),dst=path.join(stage,p);
    fs.mkdirSync(path.dirname(dst),{recursive:true});fs.writeFileSync(dst,bytes);
    inputs.update(p+'\0'+hash(bytes)+'\n');
}
const key='src/cel-nested-vm/src/concurrent/slot_dir.rs',slot=path.join(stage,key);
const fixture='tests/performance/slot-directory/before_scoped_read.rs';
const prior=JSON.parse(fs.readFileSync(path.join(root,'tests/performance/measure/history/2026-12-04/t22-scoped-final/manifest.json')));
const scoped=fs.readFileSync(slot),strong=fs.readFileSync(path.join(stage,fixture));
assert.equal(hash(strong),prior.source_sha256[fixture]);assert.equal(hash(scoped),prior.source_sha256[key]);
const bridge='\nimpl<T> SlotDirectory<T> { #[inline] pub(super) fn read(&self, id:u64) -> Option<Arc<SlotEntry<T>>> { self.get(id) } }\n';
const target=path.join(dest,'cargo');
const profiling=process.argv[3]==='--profile-requests';
const args=['build','--release','--locked','--offline','-j','3','-p','cel-eval',
    ...(profiling?['--features','actor-profile']:[]),
    '--example','t24_managed_table','--message-format=json-render-diagnostics','--target-dir',target];
const built={head:run('git',['rev-parse','HEAD']),tree_digest:inputs.digest('hex'),hash_scheme:'sorted path + NUL + sha256(file bytes) + LF, before baseline overlay',files_considered:files.length,
    release_args:args.slice(0,-1).concat('<private-build-dir>/cargo'),rustc:run('rustc',['-Vv']),cargo:run('cargo',['-V']),
    build_env:Object.fromEntries(Object.entries(process.env).filter(([k])=>/^(RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_PROFILE_RELEASE_.*|CARGO_BUILD_TARGET)$/.test(k))),
    lock_sha256:hash(fs.readFileSync(path.join(stage,'Cargo.lock'))),old_fixture_sha256:hash(strong),baseline_adapter:bridge,binaries:{}};
for(const [v,bytes] of [['strong',Buffer.concat([strong,Buffer.from(bridge)])],['scoped',scoped]]){
    fs.writeFileSync(slot,bytes);
    const messages=execFileSync('cargo',args,{cwd:stage,stdio:['ignore','pipe','inherit'],encoding:'utf8',maxBuffer:32<<20}).trim().split('\n').map(s=>JSON.parse(s));
    const vm=messages.find(m=>m.reason==='compiler-artifact'&&m.target.name==='cel_nested_vm'&&m.target.kind.includes('lib'));
    assert(vm&&!vm.fresh,'each variant must compile the VM from the private source tree');
    assert.equal(path.resolve(vm.target.src_path),path.join(stage,'src/cel-nested-vm/src/lib.rs'));
    const exe=messages.find(m=>m.reason==='compiler-artifact'&&m.target.name==='t24_managed_table'&&m.executable);
    assert(exe&&!exe.fresh&&path.resolve(exe.executable).startsWith(target+path.sep));
    const out=path.join(dest,v+'.exe');fs.copyFileSync(exe.executable,out);
    built.binaries[v]={sha256:hash(fs.readFileSync(out)),slot_sha256:hash(bytes),fresh_vm_compilation:true};
}
assert.notEqual(built.binaries.strong.sha256,built.binaries.scoped.sha256);
fs.writeFileSync(path.join(dest,'build.json'),JSON.stringify(built,null,2)+'\n');
