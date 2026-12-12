import assert from 'node:assert/strict';
import { once } from 'node:events';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { profiles, scaleLab, startLab } from './launch.mjs';

const args = process.argv.slice(2);
const cel = args.find(arg => !arg.startsWith('--'));
const profile = args.includes('--max') ? 'max' : args.includes('--stress') ? 'stress' : null;
const lab = await startLab(cel && resolve(cel));
const endpoint = new URL(lab.url);
const token = endpoint.hash.slice(1);
const ws = new WebSocket('ws://' + endpoint.host + '/stream');

async function exchange(payload) {
  const response = once(ws, 'message', { signal: AbortSignal.timeout(10000) });
  ws.send(JSON.stringify(payload));
  const [message] = await response;
  return JSON.parse(message.data);
}

async function sample(view, fields = {}) {
  const until = Date.now() + 10000;
  while (true) {
    const data = await exchange({ v: 2, view, ...fields });
    if (!data.error) return data;
    if (Date.now() > until) throw Error(view + ': ' + data.error);
    await sleep(100);
  }
}

const field = (data, key) => data.groups?.flatMap(group => group.fields).find(([name]) => name === key)?.[1];

try {
  await once(ws, 'open', { signal: AbortSignal.timeout(10000) });
  assert((await exchange({ token })).auth);
  const page = await fetch(new URL('/', endpoint), { signal: AbortSignal.timeout(5000) });
  assert(page.ok);
  assert((await page.text()).includes('<option value="complete">'));

  const system = await sample('system');
  assert(system.statusBar.processes > 85 && system.statusBar.tables === 57);
  const load = await sample('load');
  assert(load.rows.length && load.memorySeries && load.ioSeries);
  const memory = await sample('memory', { allocator: true });
  assert(memory.allocators.length && memory.report);

  const app = await sample('tree');
  assert.equal(field(app, '应用'), 'observer_lab');
  const parents = new Set(app.tree.map(node => node.parent));
  assert(app.tree.some(node => parents.has(node.current)), 'nested supervisors');
  assert((await sample('modules')).rows.some(row => row.cells[0] === 'lab.network'));
  assert((await sample('names')).rows.some(row => row.cells[0] === 'obs.jobs'));

  const actors = await sample('actors');
  assert(actors.next && actors.rows.length >= 48, 'Actors can paginate');
  const worker = (await sample('actors', { q: 'obs.jobs.worker.0' })).rows[0].id;
  let detail = await sample('detail', { actor: worker });
  assert(detail.pdict.length >= 2 && detail.state.length >= 3);
  assert(detail.relations.links.length && detail.relations.monitoredBy.length);

  if (args.includes('--idle')) {
    async function command(op) {
      return Promise.race([
        lab.command(op),
        sleep(5000, undefined, { ref: false }).then(() => { throw Error(op + ' did not reply'); })
      ]);
    }
    const reader = (await sample('actors', { q: 'TcpReader' })).rows[0].id;
    const before = await command('load_off');
    assert.equal(before, 'background load off');
    const exit = await Promise.race([lab.done, sleep(35000, null, { ref: false })]);
    assert.equal(exit, null, 'fixture must survive past the implicit 30-second Actor wait deadline');
    assert.match(await command('status'), new RegExp('worker=' + worker + '\\b.*load=off'));
    assert.equal((await sample('system')).statusBar.domain, system.statusBar.domain);
    assert((await sample('sockets')).rows.some(row => row.owner === reader && row.cells[6] > 0),
      'the same TCP reader still has a pending read with background traffic paused');
    assert.equal(await command('pulse'), 'TCP payload sent');
    await command('load_on');
    console.log('空闲 35 秒后，验收终端、Observer 和暂停流量的 TCP 连接仍可用。');
  }

  const ports = await sample('ports');
  assert(ports.rows.some(row => String(row.cells[1]).toLowerCase().includes('ws')));
  const sockets = await sample('sockets');
  assert(sockets.rows.length >= 18 && sockets.rows.some(row => row.cells[4]?.startsWith('127.0.0.1:')),
    'expected live loopback sockets, received ' + sockets.rows.length + ': ' + JSON.stringify(sockets.rows.slice(0, 3)));
  await lab.command('pulse');

  const tables = await sample('tables');
  assert(tables.next && tables.total === 57);
  const sessions = (await sample('tables', { q: 'obs_sessions' })).rows[0];
  assert(sessions.browse && sessions.cells[3] === 192);
  const first = await sample('rows', { table: sessions.id });
  const second = await sample('rows', { table: sessions.id, cursor: first.next });
  assert(first.next && first.rows.length === 48 && second.rows.length === 48);
  assert.notDeepEqual(first.rows, second.rows);
  const tags = (await sample('tables', { q: 'obs_tags' })).rows[0];
  assert.equal((await sample('rows', { table: tags.id, key: 'topic', keyMode: 'utf8' })).rows.length, 48);
  assert.equal((await sample('tables', { q: 'obs_private' })).rows[0].browse, false);

  await lab.command('queue', { ms: 4000, count: 120 });
  for (let attempt = 0; attempt < 10; attempt++) {
    detail = await sample('detail', { actor: worker });
    if (detail.queue.length && detail.stackStatus?.state === 'waiting') break;
  }
  assert(detail.queue.length, 'a genuine queued mailbox');
  const stack = await sample('detail', { actor: worker, section: 'stack' });
  assert.equal(stack.stackStatus.state, 'waiting');
  assert.equal(stack.stackStatus.handler, 'Hold');
  assert.equal(stack.rows.length, stack.stackStatus.depth);
  assert(stack.rows.some(row => row.handlerFrame), 'the current handler has a display name');
  const [, file, line, column, waiting] = stack.rows.at(-1).cells;
  assert.equal(waiting, 'std::time::sleep_ms');
  assert.equal(file, 'lab.actors.cer');
  const workerSource = await readFile(new URL('./src/lab/actors.cer', import.meta.url), 'utf8');
  assert(workerSource.split(/\r?\n/)[line - 1]?.slice(column - 1).startsWith('sleep_ms(milliseconds)'),
    'stack coordinates point at the suspended call in SampleWorker.Hold');

  await sample('trace', { watch: true });
  const sent = await lab.command('burst', { count: 30 });
  const target = sent.match(/Actor (\d+)$/)?.[1];
  assert(target);
  const trace = await sample('trace', { watch: true, actor: target, event: 'complete' });
  assert(trace.rows.length && trace.rows.every(row => row.actor === target && row.cells[3] === 'complete'));
  const transition = (await lab.command('crash')).match(/Actor (\d+) -> (\d+)/);
  assert(transition && transition[1] !== transition[2], 'supervised failure creates a new Actor');
  const exited = await sample('trace', { watch: true, actor: transition[1], event: 'exit' });
  assert(exited.rows.some(row => row.actor === transition[1] && row.cells[3] === 'exit'));
  assert.equal(field(await sample('trace'), '状态'), '已停止');
  assert(Number(field(await sample('tree'), '累计重启')) > 0);

  if (profile) {
    const sizes = profiles[profile];
    const summary = await scaleLab(lab, profile);
    assert((await sample('system')).statusBar.processes >= sizes.actors);
    assert.equal((await sample('tables', { q: 'obs_sessions' })).rows[0].cells[3], sizes.rows);
    let socketCount = 0, cursor = null;
    do {
      const page = await sample('sockets', { cursor });
      socketCount += page.rows.length;
      cursor = page.next;
    } while (cursor != null);
    assert(socketCount >= sizes.sockets * 2);
    console.log(summary);
  }
  console.log('Observer 验收通过，覆盖应用、进程状态与邮箱、真实连接、共享表翻页、事件筛选和监督重启。');
} catch (error) {
  ws.close();
  await lab.close();
  if (lab.diagnostics()) console.error(lab.diagnostics());
  throw error;
} finally {
  ws.close();
  await lab.close();
}
assert.equal((await lab.done).code, 0, 'fixture exits cleanly after console disconnect');
