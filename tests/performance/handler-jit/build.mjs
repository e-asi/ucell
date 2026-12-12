/** Build a private source snapshot with the runtime request timing hooks enabled. */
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

function link(src,name,source,libs,flags=[]) {
  // Cargo supplies exact crate artifacts and native link paths. Compile the harness with
  // native CPU flags, as in the original measurement, leaving workspace crate flags intact.
  const rows=capture('cargo',['build','--locked','--release','-p','cel-nested-vm','--features','actor-profile','--message-format=json'],src)
    .trim().split(/\r?\n/).map(JSON.parse);
  const args=['--edition=2021','-O','-C','lto=thin','-C','codegen-units=1','-C','target-cpu=native',...flags,
    '-L','dependency='+path.join(cache,'release','deps')];
  for(const lib of libs) {
    const files=rows.filter(r=>r.target?.name===lib).flatMap(r=>r.filenames||[]);
    const rlib=files.find(f=>f.endsWith('.rlib'));
    if(!rlib)throw Error('Missing Cargo artifact '+lib);
    args.push('--extern',lib+'='+rlib);
  }
  const dependencies = rows.flatMap(r=>r.filenames||[])
    .filter(file=>/\.(rlib|rmeta|dll|so|dylib)$/.test(file)).map(file=>path.dirname(file));
  for(const dir of new Set(dependencies))args.push('-L','dependency='+dir);
  for(const lib of new Set(rows.flatMap(r=>r.linked_paths||[])))args.push('-L',lib);
  command('rustc',[...args,path.join(here,source),'-o',bin(name)],src);
  binaries[name]=hash(bin(name));
}

const src=path.join(out,'source-current');
snapshot(src);
link(src,'prepare-current','prepare.rs',['cel_nested_vm','celc_actor','celc_parser']);
link(src,'current','server.rs',['cel_nested_vm','celc_mir','celc_parser','cel_code_lifetime','cel_schema','cel_runtime'],['--cfg','guest']);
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
