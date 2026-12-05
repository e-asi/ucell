// Each process samples exactly 2,000 requests from the T2.4 workload.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {extract} from './stats.mjs';

const [output, ...variants] = process.argv.slice(2);
assert(output && variants.length > 0 && !fs.existsSync(output));
const cpus = [16, 18];
const args = [cpus.join(','), 'uniform', '10', 'quick', 'duplicate_bag'];
const env = {...process.env, CEL_EXPERIMENTAL_ACTOR_NATIVE_JIT: '0'};
const percentile = (values, p) => [...values].sort((a,b) => a-b)[Math.ceil(values.length*p)-1];
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const started = new Date().toISOString();
const results = [];
for (const variant of variants) {
    const [name, file, ...flags] = variant.split('|');
    const executable = path.resolve(file);
    const sample = JSON.parse(execFileSync(executable, [...args, ...flags], {
        encoding: 'utf8', env, timeout: 30_000, maxBuffer: 4<<20,
    }));
    assert.equal(sample.table, 'duplicate_bag');
    assert.deepEqual(sample.cpus, cpus);
    const {stages, stage_names: names, ...record} = sample;
    const metrics = extract({cores: 2, layout: 'uniform', pct: 10, ...record}, true);
    const result = {name, binary_sha256: sha(executable), flags, ...metrics, hist: sample.hist};
    if (flags.includes('--trace')) {
        assert.equal(stages.length, 2000);
        assert.equal(stages.filter(row => row[1]).length, 200);
        for (const [elapsed,, phases] of stages) assert.equal(phases.reduce((a,b) => a+b, 0), elapsed);
        assert.equal(percentile(stages.map(row => row[0]), .99), metrics.p99_ns);
        const sorted = [...stages].sort((a,b) => a[0]-b[0]);
        const tail = sorted.slice(1970,1990);
        result.segments = Object.fromEntries(names.map((stage, i) => [stage, {
            p50_ns: percentile(stages.map(row => row[2][i]), .50),
            p99_ns: percentile(stages.map(row => row[2][i]), .99),
            near_p99_median_ns: percentile(tail.map(row => row[2][i]), .50),
        }]));
        result.stages = stages;
    }
    results.push(result);
    const {p99_ns, read_p99_ns, write_p99_ns, kreq_s, segments} = result;
    console.log(JSON.stringify({name, p99_ns, read_p99_ns, write_p99_ns, kreq_s, segments}));
}
fs.mkdirSync(path.dirname(output), {recursive: true});
fs.writeFileSync(output, JSON.stringify({started, args, results})+'\n', {flag:'wx'});
