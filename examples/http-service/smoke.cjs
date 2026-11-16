// Functional checks against the real .cer HTTP service. No throughput sampling.
const fs = require('fs'), path = require('path'), net = require('net'), assert = require('assert'), { spawn } = require('child_process');
const root = path.resolve(__dirname, '../..'), work = path.resolve(process.argv[2] || path.join(root, 'target', 'http-service-' + Date.now()));
fs.mkdirSync(work, { recursive: true });
const binary = path.join(root, 'target/debug/ucell.exe'), port = 4050;
let child = null;
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
function freePort() {
  return new Promise((resolve, reject) => {
    const probe = net.createServer();
    probe.once('error', () => reject(Error(`port ${port} is already in use; stop the other service first`)));
    probe.listen(port, '127.0.0.1', () => probe.close(resolve));
  });
}
function start() {
  const item = { stdout: '', stderr: '', closed: false };
  const process = spawn(binary, ['run', 'examples/http-service/main.cer', '--allow-io', '--timeout-ms', '600000'], { cwd: root, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
  process.stdout.on('data', bytes => item.stdout += bytes.toString());
  process.stderr.on('data', bytes => item.stderr += bytes.toString());
  item.exit = new Promise(resolve => process.on('close', code => { item.closed = true; item.code = code; fs.writeFileSync(path.join(work, 'server.stdout.log'), item.stdout); fs.writeFileSync(path.join(work, 'server.stderr.log'), item.stderr); resolve(code); }));
  item.child = process;
  return item;
}
async function connect(server) {
  const until = Date.now() + 8000;
  for (;;) {
    const socket = net.createConnection({ host: '127.0.0.1', port });
    try {
      await new Promise((resolve, reject) => { socket.once('connect', resolve); socket.once('error', reject); });
      socket.removeAllListeners('error'); socket.on('error', () => {});
      return socket;
    } catch (error) {
      socket.destroy();
      if (error.code !== 'ECONNREFUSED' || Date.now() > until || server.closed) throw Error('server unavailable: ' + server.stdout + server.stderr);
      await sleep(20);
    }
  }
}
// Reads exactly one response so the next request can reuse the same socket.
function exchange(socket, raw) {
  return new Promise((resolve, reject) => {
    let pending = Buffer.alloc(0);
    const timer = setTimeout(() => { cleanup(); reject(Error('response timeout')); }, 4000);
    function cleanup() { clearTimeout(timer); socket.off('data', onData); socket.off('end', onEnd); }
    function onEnd() { cleanup(); reject(Error('early EOF')); }
    function onData(chunk) {
      pending = Buffer.concat([pending, chunk]);
      const split = pending.indexOf('\r\n\r\n');
      if (split < 0) return;
      const head = pending.subarray(0, split).toString();
      const length = Number((head.match(/content-length:\s*(\d+)/i) || [0, 0])[1]);
      if (pending.length < split + 4 + length) return;
      cleanup();
      resolve({ status: Number(head.split(' ')[1]), head, body: pending.subarray(split + 4, split + 4 + length).toString() });
    }
    socket.on('data', onData); socket.once('end', onEnd);
    socket.write(raw);
  });
}
const get = target => `GET ${target} HTTP/1.1\r\nHost: demo\r\n\r\n`;
async function main() {
  await freePort();
  const server = start(); child = server.child;
  let socket = await connect(server);
  const root200 = await exchange(socket, get('/'));
  assert.equal(root200.status, 200, root200.head);
  assert.equal(root200.body, 'ucell http service\n');
  assert.equal((root200.head.match(/content-length:\s*19/i) || []).length, 1);
  const health = await exchange(socket, get('/health'));
  assert.equal(health.status, 200);
  assert.deepEqual(JSON.parse(health.body), { ok: true });
  const missing = await exchange(socket, get('/nope'));
  assert.equal(missing.status, 404);
  socket.end();

  socket = await connect(server);
  const broken = await exchange(socket, 'GET / HTTP/1.1\r\nBad Header: x\r\n\r\n');
  assert.equal(broken.status, 400);
  socket.end();

  socket = await connect(server);
  const echoed = await exchange(socket, 'POST /echo HTTP/1.1\r\nHost: demo\r\nContent-Length: 5\r\n\r\nhello');
  assert.equal(echoed.status, 200, echoed.head);
  assert.equal(echoed.body, 'hello');
  // The body was consumed, so the same connection must still route normally.
  const afterBody = await exchange(socket, get('/health'));
  assert.equal(afterBody.status, 200, 'a body-carrying request must not corrupt the next one');
  socket.end();

  socket = await connect(server);
  const tooLarge = await exchange(socket, 'POST /echo HTTP/1.1\r\nHost: demo\r\nContent-Length: 70000\r\n\r\n');
  assert.equal(tooLarge.status, 413);
  socket.end();

  socket = await connect(server);
  const chunked = await exchange(socket, 'POST /echo HTTP/1.1\r\nHost: demo\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n');
  assert.equal(chunked.status, 200, chunked.head);
  assert.equal(chunked.body, 'hello');
  const chunkedAgain = await exchange(socket, 'POST /echo HTTP/1.1\r\nHost: demo\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\nX-Sum: 1\r\n\r\n');
  assert.equal(chunkedAgain.status, 200);
  assert.equal(chunkedAgain.body, 'abcde', 'multiple chunks with a trailer must decode in order');
  const afterChunked = await exchange(socket, get('/health'));
  assert.equal(afterChunked.status, 200, 'a chunked body must be fully consumed before reuse');
  socket.end();

  // A malformed chunk stream must fail closed instead of hanging or reusing the connection.
  socket = await connect(server);
  const brokenChunked = await exchange(socket, 'POST /echo HTTP/1.1\r\nHost: demo\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nhello\r\n');
  assert.equal(brokenChunked.status, 400);
  socket.end();

  const pipelined = await connect(server);
  const first = await exchange(pipelined, get('/'));
  const second = await exchange(pipelined, get('/health'));
  const third = await exchange(pipelined, get('/nope'));
  assert.deepEqual([first.status, second.status, third.status], [200, 200, 404], 'keep-alive reuse must route each request');
  pipelined.end();
  await sleep(50);

  // Graceful stop: keep one idle connection so a worker is parked inside a
  // shutdown-aware read, then ask the service to drain through /shutdown.
  const idle = await connect(server);
  socket = await connect(server);
  const stopStarted = Date.now();
  const bye = await exchange(socket, 'POST /shutdown HTTP/1.1\r\nHost: demo\r\n\r\n');
  assert.equal(bye.status, 200, bye.head);
  assert.equal(bye.body, 'shutting down\n');
  const code = await Promise.race([server.exit, sleep(10000).then(() => 'timeout')]);
  const shutdownMs = Date.now() - stopStarted;
  assert.equal(code, 0, 'the service must drain and exit cleanly, got ' + code);
  idle.destroy();
  socket.destroy();

  const summary = {
    pureCerService: true, configDrivenAddress: '127.0.0.1:4050',
    routed: { root: root200.status, health: health.status, missing: missing.status },
    malformedRequest: broken.status, bodyEcho: echoed.status, bodyTooLarge: tooLarge.status,
    chunkedEcho: [chunked.status, chunkedAgain.status], chunkedMalformed: brokenChunked.status,
    reusedAfterBody: afterBody.status, reusedAfterChunked: afterChunked.status,
    keepAliveReuse: [first.status, second.status, third.status],
    gracefulExit: code, shutdownMs, workerCount: 2, fullTests: false, benchmarks: false,
  };
  fs.writeFileSync(path.join(work, 'summary.json'), JSON.stringify(summary, null, 2) + '\n');
  console.log(JSON.stringify(summary));
}
main().catch(error => { console.error(error.stack); process.exitCode = 1; }).finally(() => { if (child && !child.killed) child.kill(); });
