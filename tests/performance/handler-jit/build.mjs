/** Build only the current workspace. Add the measurement hooks in a private source copy. */
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import crypto from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {parseArgs} from 'node:util';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '../../..');
const {values: opt} = parseArgs({options: {out:{type:'string'}, help:{type:'boolean'}}});
if (opt.help || !opt.out) {
  console.log('node build.mjs --out NEW_DIRECTORY');
  process.exit(opt.help ? 0 : 2);
}
const out = path.resolve(opt.out);
fs.mkdirSync(out,{recursive:true});
if (fs.readdirSync(out).length) throw Error('Choose an empty build output directory');
// An independent target prevents Cargo from reusing build artifacts from a different
// checkout with matching file timestamps. Both builds below use this same source tree.
const cache = path.join(out, 'cargo-target');
const env = {...process.env, CARGO_TARGET_DIR:cache};
const ext = process.platform === 'win32' ? '.exe' : '';
const bin = name => path.join(out,name+ext);
const command = (exe,args,cwd=repo) => execFileSync(exe,args,{cwd,env,stdio:'inherit'});
const capture = (exe,args,cwd=repo) => execFileSync(exe,args,{cwd,env,encoding:'utf8',maxBuffer:64*1024*1024});
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const binaries = {};
const head = capture('git',['rev-parse','HEAD']).trim();
const manifest = {head, binaries, platform:process.platform, cpu:os.cpus()[0]?.model,
  rust:capture('rustc',['-V']).trim(), cargo:capture('cargo',['-V']).trim(), node:process.version,
  otp:capture('erl',['-noshell','-eval','io:format("~s", [erlang:system_info(otp_release)]), halt().']).trim()};

function snapshot(src) {
  fs.mkdirSync(src);
  // Include uncommitted compiler/runtime changes and Cargo workspace members.
  const files = capture('git',['ls-files','-z','--cached','--others','--exclude-standard','--',
    '.cargo','Cargo.toml','Cargo.lock','src','vendor','include','examples','stdlib','tests']).split('\0');
  const content = crypto.createHash('sha256');
  for (const name of new Set(files.filter(Boolean).sort())) {
    if (name.startsWith('tests/performance/handler-jit/')) continue;
    const original = path.join(repo,name);
    if (original.startsWith(out+path.sep) || original.startsWith(cache+path.sep)) continue;
    if (!fs.existsSync(original) || !fs.statSync(original).isFile()) continue;
    const dest = path.join(src,name);
    fs.mkdirSync(path.dirname(dest),{recursive:true});
    fs.copyFileSync(original,dest);
    content.update(name+'\0'+hash(dest)+'\n');
  }
  manifest.sourceSHA256 = content.digest('hex');
}

function instrument(src) {
  // Keep the same three timestamp sites as the dated test. The second report assignment
  // is the failure path; preserve timestamps there as well.
  const dir = path.join(src,'src/ucell-nested-vm/src');
  function edit(file,changes) {
    const f = path.join(dir,file);
    let s = fs.readFileSync(f,'utf8').replaceAll('\r\n','\n');
    for (const [from,to,count=1] of changes) {
      if (s.split(from).length!==count+1) throw Error('Review benchmark hook in '+f+': '+from);
      s=s.replaceAll(from,to);
    }
    fs.writeFileSync(f,s);
  }
  edit('async_actor.rs',[
    ['pub struct CallReport{pub stats:', 'pub struct CallReport{pub enqueued:Option<Instant>,pub started:Option<Instant>,pub replied:Option<Instant>,pub stats:'],
    ['  self.queue.push_back(Queued{','  crate::lock(&report).enqueued=Some(Instant::now());\n  self.queue.push_back(Queued{'],
    ['   self.queued_bytes-=queued.bytes;\n   self.last_stats=', '   crate::lock(&queued.report).started=Some(Instant::now());\n   self.queued_bytes-=queued.bytes;\n   self.last_stats='],
    ['*crate::lock(&active.report)=CallReport{stats:self.last_stats,output:active.frame.take_output()};','{let mut r=crate::lock(&active.report);r.stats=self.last_stats;r.output=active.frame.take_output();}',2],
    ['let committed=result.is_ok();let _=active.call.reply.send(result);','let committed=result.is_ok();crate::lock(&active.report).replied=Some(Instant::now());let _=active.call.reply.send(result);']
  ]);
  edit('owned_async.rs',[['let mut quantum=budget.min(crate::MAX_SLICE_BUDGET as u32);','let mut quantum=if budget==300_000 {budget} else {budget.min(crate::MAX_SLICE_BUDGET as u32)};']]);
}

function link(src,name,source,libs,flags=[]) {
  // Cargo supplies exact crate artifacts and native link paths. Compile the harness with
  // native CPU flags, as in the original measurement, leaving workspace crate flags intact.
  const rows=capture('cargo',['build','--locked','--release','-p','ucell-nested-vm','--message-format=json'],src)
    .trim().split(/\r?\n/).map(JSON.parse);
  const args=['--edition=2021','-O','-C','lto=thin','-C','codegen-units=1','-C','target-cpu=native',...flags,
    '-L','dependency='+path.join(cache,'release','deps')];
  for(const lib of libs) {
    const files=rows.filter(r=>r.target?.name===lib).flatMap(r=>r.filenames||[]);
    const rlib=files.find(f=>f.endsWith('.rlib'));
    if(!rlib)throw Error('Missing Cargo artifact '+lib);
    args.push('--extern',lib+'='+rlib);
  }
  for(const lib of new Set(rows.flatMap(r=>r.linked_paths||[])))args.push('-L',lib);
  command('rustc',[...args,path.join(here,source),'-o',bin(name)],src);
  binaries[name]=hash(bin(name));
}

const src=path.join(out,'source-current');
snapshot(src);
link(src,'prepare-current','prepare.rs',['ucell_nested_vm','ucellc_actor','ucellc_parser']);
instrument(src);
link(src,'current','server.rs',['ucell_nested_vm','ucellc_mir','ucellc_parser','ucell_code_lifetime','ucell_schema','ucell_runtime'],['--cfg','guest']);
command('rustc',['--edition=2021','-O',path.join(here,'client.rs'),'-o',bin('client')]);
const tokioTarget=path.join(out,'tokio-target');
command('cargo',['build','--release','--locked','--target-dir',tokioTarget,'--manifest-path',path.join(here,'tokio/Cargo.toml')]);
fs.copyFileSync(path.join(tokioTarget,'release','schedprobe'+ext),bin('tokio'));
for(const mode of ['erlang','erlang8']){
  const dir=path.join(out,mode);
  fs.mkdirSync(dir);
  command('erlc',[...(mode==='erlang8'?['-DYIELD_EVERY_8']:[]),'-o',dir,path.join(here,'handler_bench.erl')]);
  binaries[mode]=hash(path.join(dir,'handler_bench.beam'));
}
for(const n of ['client','tokio']) binaries[n]=hash(bin(n));
fs.writeFileSync(path.join(out,'build.json'),JSON.stringify(manifest,null,2)+'\n');
console.log('Measurement binaries: '+out);
