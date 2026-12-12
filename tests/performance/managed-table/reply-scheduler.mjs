// Match a single scheduler-traced benchmark run to Windows ETW scheduler events.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import {extract} from './stats.mjs';

const [input, etl, decoder, output] = process.argv.slice(2);
const buf = fs.readFileSync(input);
const sample = JSON.parse(buf.toString(buf[0] === 255 ? 'utf16le' : 'utf8').replace(/^\uFEFF/, ''));
const {scheduler_stamps: stamps, stages, hist, ...info} = sample;
const metrics = extract({...info, hist, cores: 2, layout: 'uniform', pct: 10}, true);
assert.equal(sample.table, 'duplicate_bag');
assert.deepEqual(sample.cpus, [16, 18]);
assert.equal(sample.dequeued_on_caller, 0);
assert.equal(stamps.length, 2000);
assert.equal(stages.length, 2000);
const tids = [...new Set(stamps.flatMap(row => row.slice(0, 2)))];
const rows = execFileSync(path.resolve(decoder), [etl, ...tids.map(String)], {encoding: 'utf8', maxBuffer: 16<<20})
    .trim().split(/\r?\n/).map(line => line.split(','));
const [clock, frequency] = rows.shift();
assert.equal(clock, 'qpc'); assert.equal(Number(frequency), sample.qpc_frequency);
const events = rows.map(([kind, ...columns]) => [kind, ...columns.map(Number)]).sort((a,b) => a[1]-b[1]);
const ticks = n => n * 1e9 / sample.qpc_frequency;

const previousReceive = new Map();
const matches = stamps.map(([caller, sender, start, end, received], i) => {
    const [request_ns, write, stage_ns] = stages[i];
    const previous = previousReceive.get(caller) ?? 0;
    previousReceive.set(caller, received);
    const within = events.filter(([, t]) => t >= start && t <= received);
    const callerBeforeSend = events.findLast(([kind, tick, next, previous]) =>
        kind === 'switch' && tick <= start && (next === caller || previous === caller));
    const senderBeforeSend = events.findLast(([kind, tick, next, previous]) =>
        kind === 'switch' && tick <= start && (next === sender || previous === sender));
    const callerBlocked = callerBeforeSend?.[3] === caller && callerBeforeSend[5] === 5;
    const senderLeft = senderBeforeSend?.[2] === sender && events.findLast(([kind, tick, , outgoing]) =>
        kind === 'switch' && tick < senderBeforeSend[1] && outgoing === sender);
    const senderWake = senderLeft?.[5] === 5 && events.findLast(([kind, tick, target]) =>
        kind === 'ready' && tick > senderLeft[1] && tick >= previous && tick <= senderBeforeSend[1] && target === sender);
    const ready = within.filter(([kind, tick, target, source, cpu]) =>
        kind === 'ready' && target === caller && tick <= end &&
        (source === sender || (source === 0xffffffff && callerBlocked &&
            senderBeforeSend?.[2] === sender && senderBeforeSend[4] === cpu)));
    const result = {request_ns, write, stages: stage_ns, caller, sender,
        send_qpc: start, send_return_qpc: end, receive_qpc: received, send_ns: ticks(end-start),
        same_cpu_at_send: Boolean(callerBeforeSend && senderBeforeSend?.[2] === sender &&
            callerBeforeSend[4] === senderBeforeSend[4]),
        worker_woke_for_request: Boolean(senderWake),
        ...(senderWake ? {worker_ready_qpc: senderWake[1], worker_resume_qpc: senderBeforeSend[1],
            worker_wait_to_run_ns: ticks(senderBeforeSend[1]-senderWake[1])} : {})};
    if (ready.length !== 1) {
        const lastSwitch = events.findLast(([kind, tick, next, previous]) =>
            kind === 'switch' && tick <= received && (next === caller || previous === caller));
        const enteredDuringSend = within.some(([kind,, next]) => kind === 'switch' && next === caller);
        result.match = ready.length ? 'ambiguous' :
            lastSwitch?.[2] === caller && !enteredDuringSend ? 'caller_already_running' : 'unmatched';
        return result;
    }
    const wake = ready[0][1];
    const resumed = within.find(([kind, t, next]) => kind === 'switch' && t >= wake && next === caller);
    if (!resumed) return {...result, match: 'unmatched_resume'};
    const [, resume, , outgoing, cpu, outgoingState] = resumed;
    assert(sample.cpus.includes(cpu));
    return {...result, match: 'matched', ready_qpc: wake, resume_qpc: resume,
        send_to_ready_ns: ticks(wake-start), ready_to_running_ns: ticks(resume-wake),
        running_to_receive_ns: ticks(received-resume), sender_switched_out: outgoing === sender, cpu, outgoing_state: outgoingState,
        sender_cpu_match: cpu === senderBeforeSend?.[4], ready_has_sender_id: ready[0][3] === sender};
});

function summarize(all) {
    const counts = {};
    for (const r of all) counts[r.match] = (counts[r.match] ?? 0) + 1;
    const matched = all.filter(r => r.match === 'matched');
    const quantile = (rows, field, p) => {
        const values = rows.map(row => row[field]).sort((a,b) => a-b);
        return values.length ? values[Math.ceil(values.length*p)-1] : null;
    };
    const statistics = {};
    for (const field of ['send_ns', 'send_to_ready_ns', 'ready_to_running_ns', 'running_to_receive_ns']) {
        const rows = field === 'send_ns' ? all : matched;
        statistics[field] = {p50: quantile(rows, field, .5), p99: quantile(rows, field, .99)};
    }
    const woke = all.filter(r => r.worker_woke_for_request);
    return {counts, statistics, worker_wakes: woke.length,
        worker_wake_p50_ns: quantile(woke, 'worker_wait_to_run_ns', .5),
        same_cpu_at_send: all.filter(r => r.same_cpu_at_send).length,
        sender_switched_out: matched.filter(r => r.sender_switched_out).length,
        sender_became_waiting: matched.filter(r => r.sender_switched_out && r.outgoing_state === 5).length,
        sender_cpu_match: matched.filter(r => r.sender_cpu_match).length,
        ready_has_sender_id: matched.filter(r => r.ready_has_sender_id).length};
}
const nearP99 = [...matches].sort((a,b) => a.request_ns-b.request_ns).slice(1970,1990);
const summary = {p99_ns: metrics.p99_ns, kreq_s: metrics.kreq_s, all: summarize(matches), near_p99: summarize(nearP99)};
fs.mkdirSync(path.dirname(output), {recursive:true});
fs.writeFileSync(output, JSON.stringify({summary, qpc_frequency: sample.qpc_frequency, matches})+'\n', {flag:'wx'});
console.log(JSON.stringify(summary));
