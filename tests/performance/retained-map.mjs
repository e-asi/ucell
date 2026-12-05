// Run from any directory: node tests/performance/retained-map.mjs [new-results.jsonl]
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const out = path.resolve(process.argv[2] ?? path.join(root, 'target', 'retained-map-' + Date.now() + '.jsonl'));
const sizes = [64, 256, 1024], trials = 6, updates = 16384;
const run = (file, args, extra = {}) => {
    const r = spawnSync(file, args, {cwd: root, encoding: 'utf8', windowsHide: true,
        env: {...process.env, ...extra}, timeout: 600_000, maxBuffer: 32 << 20});
    if (r.error || r.status !== 0) throw Error([file, r.error ?? r.status, r.stderr, r.stdout].join('\n'));
    return r.stdout.trim();
};
const digest = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const source = path.join(root, 'tests/performance/erlang/retained_map.erl');
fs.mkdirSync(path.dirname(out), {recursive: true});
const fd = fs.openSync(out, 'wx');
const emit = row => fs.writeSync(fd, JSON.stringify(row) + '\n');
const beam = fs.mkdtempSync(path.join(os.tmpdir(), 'ucell-map-'));
const erl = ['+S', '1:1', '-noshell', '-pa', beam];
const env = {ERL_CRASH_DUMP: path.join(beam, 'erl_crash.dump')};
try {
    const artifacts = run('cargo', ['test', '--release', '--locked', '--offline', '-p', 'celc-mir',
        '--test', 'retained_map', '--no-run', '--message-format=json']).split(/\r?\n/).map(JSON.parse);
    const found = artifacts.filter(a => a.reason === 'compiler-artifact' && a.target.name === 'retained_map' && a.executable);
    if (found.length !== 1) throw Error('expected one freshly resolved Cargo test executable');
    const exe = found[0].executable;
    run('erlc', ['-o', beam, source], env);
    const version = run('erl', [...erl, '-eval',
        'io:format("~s ~s", [erlang:system_info(otp_release), erlang:system_info(version)]),halt().'], env);
    emit({type:'setup', scope:'MIR OrderedMap host API vs OTP maps; existing u64 keys, single thread',
        head:run('git',['rev-parse','HEAD']), dirty:!!run('git',['status','--porcelain']),
        testExeSha256:digest(exe), beamSha256:digest(path.join(beam,'retained_map.beam')),
        orderedMapSha256:digest(path.join(root,'src/celc-mir/src/ordered_map.rs')),
        rustc:run('rustc',['--version']), otpAndErts:version, platform:os.platform(), arch:os.arch(),
        cpu:os.cpus()[0]?.model, trials, updates, sizes, schedulers:1});
    const data = new Map();
    for (let trial = 0; trial < trials; ++trial) {
        for (const runtime of (trial % 2 ? ['otp','mir'] : ['mir','otp'])) {
            const log = runtime === 'mir'
                ? run(exe, ['--exact', 'timed_retained_map', '--ignored', '--nocapture'], {UCELL_MAP_TRIAL:String(trial)})
                : run('erl', [...erl, '-s', 'retained_map', 'main', '-s', 'init', 'stop', '-extra', String(trial)], env);
            const seen = new Set();
            for (const line of log.split(/\r?\n/)) {
                const m = /^MAP_ROW (\d+) ([01]) (\d+) (\d+) (\d+)$/.exec(line);
                if (!m) continue;
                const [size, retained, count, checksum, ns] = m.slice(1).map(Number);
                const key = size + '/' + retained;
                // Sum of (previous + next) for keys i % size: old=i on pass 1, old=i+1 thereafter.
                if (!sizes.includes(size) || count !== updates || seen.has(key) ||
                    checksum !== count*(count-1) + count*(size+1) + Math.max(0,count-size) ||
                    !Number.isSafeInteger(ns) || ns <= 0) throw Error('invalid sample: ' + line);
                seen.add(key);
                const group = runtime + '/' + key;
                if (!data.has(group)) data.set(group, []);
                data.get(group).push(ns / count);
                emit({type:'sample', trial, runtime, size, retained:!!retained, count, checksum, ns});
            }
            if (seen.size !== 2*sizes.length) throw Error('missing workload: ' + runtime + '/' + trial);
        }
    }
    const median = a => {const s = [...a].sort((x,y)=>x-y);
        return (s[Math.floor((s.length-1)/2)]+s[Math.floor(s.length/2)])/2;};
    for (const n of sizes) for (const mode of [0,1]) {
        const mir=data.get('mir/'+n+'/'+mode), otp=data.get('otp/'+n+'/'+mode);
        const ratios=mir.map((v,i)=>v/otp[i]);
        const summary={type:'summary', size:n, retained:!!mode, mirMedianNs:median(mir),
            otpMedianNs:median(otp), pairedMedianRatio:median(ratios),
            ratioRange:[Math.min(...ratios),Math.max(...ratios)]};
        emit(summary); console.log(JSON.stringify(summary));
    }
    console.log('Raw paired samples: ' + out);
} finally {
    fs.closeSync(fd);
    // Remove only the known products of this run, even after an OTP failure.
    for (const name of ['retained_map.beam','erl_crash.dump']) fs.rmSync(path.join(beam,name),{force:true});
    fs.rmdirSync(beam);
}
