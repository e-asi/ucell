const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const root = path.resolve(__dirname, '../..');
const work = path.resolve(process.argv[2] || path.join(root, 'target/shared-auto-check'));
const binary = path.join(root, 'target/debug/cel.exe');
const source = path.join(__dirname, 'shared_auto.cer');

const ok = value => ({ variant: 'Ok', value });
const err = value => ({ variant: 'Err', value });
const cases = [
  { input: 'Init()', value: ok('7') },
  { input: 'ClearFirst()', value: true },
  { input: 'ReadSecond()', value: ok('7') },
  { input: 'StopSecond()', value: true },
  { input: 'Orphan()', value: ok(true) },
  { input: 'Fail()', trap: 'ExplicitTrap' },
  { input: 'Orphan()', value: ok(true) },
  { input: 'Sweep(140)', value: ok('140') },
  { input: 'Reject()', value: err('rejected') },
  { input: 'ReadSecond()', value: err('missing') },
];
const requests = [...cases.map(test => test.input), ':quit', ''].join('\n');
const scenarios = [];
fs.mkdirSync(work, { recursive: true });
fs.writeFileSync(path.join(work, 'requests.txt'), requests);

for (const backend of ['managed', 'native']) {
  const directory = path.join(work, backend);
  const args = ['serve', source, '--actor', 'Root'];
  if (backend === 'native') args.push('--native-segments', directory);
  const run = spawnSync(binary, args, {
    cwd: root, input: requests, encoding: 'utf8', windowsHide: true, timeout: 60000,
  });
  fs.writeFileSync(path.join(work, backend + '.stdout.log'), run.stdout || '');
  fs.writeFileSync(path.join(work, backend + '.stderr.log'), run.stderr || '');
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stdout + run.stderr);

  const events = run.stdout.trim().split(/\r?\n/).map(JSON.parse);
  assert.equal(events[0].event, 'ready');
  assert.equal(events.at(-1).reason, 'quit');
  const replies = events.filter(event => event.requestId);
  assert.equal(replies.length, cases.length);
  for (const [i, test] of cases.entries()) {
    const reply = replies[i];
    assert.equal(reply.requestId, String(i + 1));
    assert.equal(reply.ok, !test.trap, test.input + ': ' + JSON.stringify(reply));
    if (test.trap) {
      assert(reply.diagnostics.some(d => d.code === 'E_RUNTIME' && d.message.includes(test.trap)));
    } else {
      assert.deepEqual(reply.result.value, test.value, test.input);
    }
  }
  if (backend === 'native') {
    const usage = JSON.parse(fs.readFileSync(path.join(directory, 'usage.json'), 'utf8'));
    assert(usage.executions > 0);
    assert.equal(usage.fallback, false);
  }
  scenarios.push({
    backend, requests: replies.length, tableInherited: true, twoStateAliases: true,
    handleInvalidAfterHeirExit: true, failedTurnRecovery: true,
    temporaryOwnersRetired: 140, requestReceive: true,
  });
}

const summary = { scenarios, fullTests: false, benchmarks: false };
fs.writeFileSync(path.join(work, 'summary.json'), JSON.stringify(summary, null, 2) + '\n');
console.log(JSON.stringify(summary));
