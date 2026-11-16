// TLS functional checks: real handshake, keep-alive reuse, request body,
// plaintext rejection and cooperative shutdown. The service configuration is
// switched to TLS for the run and restored afterwards.
const fs = require('fs'), path = require('path'), net = require('net'), tls = require('tls'), assert = require('assert'), { spawn } = require('child_process');
const root = path.resolve(__dirname, '../..'), work = path.resolve(process.argv[2] || path.join(root, 'target', 'https-service-' + Date.now()));
fs.mkdirSync(work, { recursive: true });
const binary = path.join(root, 'target/debug/ucell.exe'), configPath = path.join(root, 'examples/http-service/service.conf');
const port = 4050, caPem = fs.readFileSync(path.join(root, 'examples/http-service/tls/ca.pem'));
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
let child = null, original = null;
function enableTls() {
  original = fs.readFileSync(configPath, 'utf8');
  const updated = original.replace(/^tls\s*=\s*false\s*$/m, 'tls = true');
  assert.notEqual(updated, original, 'service.conf must contain "tls = false" to switch');
  fs.writeFileSync(configPath, updated);
}
function restoreConfig() {
  if (original !== null) { fs.writeFileSync(configPath, original); original = null; }
}
function start() {
  const item = { stdout: '', stderr: '', closed: false };
  const process = spawn(binary, ['run', 'examples/http-service/main.cer', '--allow-io', '--timeout-ms', '300000'], { cwd: root, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
  process.stdout.on('data', bytes => item.stdout += bytes.toString());
  process.stderr.on('data', bytes => item.stderr += bytes.toString());
  item.exit = new Promise(resolve => process.on('close', code => {
    item.closed = true;
    fs.writeFileSync(path.join(work, 'server.stdout.log'), item.stdout);
    fs.writeFileSync(path.join(work, 'server.stderr.log'), item.stderr);
    resolve(code);
  }));
  item.child = process;
  return item;
}
async function connect(server) {
  const until = Date.now() + 10000;
  for (;;) {
    // Full verification, exactly like a normal client: the CA is the only
    // trust anchor, and the name is checked against the certificate.
    const socket = tls.connect({ host: '127.0.0.1', port, ca: caPem, servername: 'localhost' });
    try {
      await new Promise((resolve, reject) => { socket.once('secureConnect', resolve); socket.once('error', reject); });
      socket.removeAllListeners('error'); socket.on('error', () => {});
      return socket;
    } catch (error) {
      socket.destroy();
      if (Date.now() > until || server.closed) throw Error('TLS server unavailable: ' + server.stdout + server.stderr);
      await sleep(50);
    }
  }
}
function exchange(socket, raw) {
  return new Promise((resolve, reject) => {
    let pending = Buffer.alloc(0);
    const timer = setTimeout(() => { cleanup(); reject(Error('response timeout')); }, 5000);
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
const get = target => `GET ${target} HTTP/1.1\r\nHost: localhost\r\n\r\n`;
async function main() {
  enableTls();
  const server = start(); child = server.child;
  let socket = await connect(server);
  const root200 = await exchange(socket, get('/'));
  assert.equal(root200.status, 200, root200.head);
  assert.equal(root200.body, 'ucell http service\n');
  const health = await exchange(socket, get('/health'));
  assert.equal(health.status, 200);
  assert.deepEqual(JSON.parse(health.body), { ok: true });
  const echoed = await exchange(socket, 'POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 9\r\n\r\nhello-tls');
  assert.equal(echoed.status, 200);
  assert.equal(echoed.body, 'hello-tls');
  socket.end();

  // Plaintext must never be answered. rustls may wait for more handshake bytes
  // instead of closing immediately, so the assertion is "no HTTP response".
  const plain = net.createConnection({ host: '127.0.0.1', port });
  const plainResult = await new Promise(resolve => {
    let data = Buffer.alloc(0);
    const timer = setTimeout(() => { plain.destroy(); resolve({ closed: false, data }); }, 3000);
    plain.on('data', chunk => { data = Buffer.concat([data, chunk]); });
    plain.on('close', () => { clearTimeout(timer); resolve({ closed: true, data }); });
    plain.on('error', () => { clearTimeout(timer); resolve({ closed: true, data }); });
    plain.write('GET / HTTP/1.1\r\nHost: localhost\r\n\r\n');
  });
  const plainText = plainResult.data.toString('latin1');
  assert.ok(!plainText.includes('HTTP/1.1'), 'a plaintext request must never be answered with HTTP over the TLS listener');

  // A name the certificate was not issued for must be refused by the same
  // verification that just succeeded, otherwise the check above proves nothing.
  const mismatch = await new Promise(resolve => {
    const attempt = tls.connect({ host: '127.0.0.1', port, ca: caPem, servername: 'not-the-owner.test' });
    const timer = setTimeout(() => { attempt.destroy(); resolve('timeout'); }, 4000);
    attempt.once('secureConnect', () => { clearTimeout(timer); attempt.destroy(); resolve('accepted'); });
    attempt.once('error', error => { clearTimeout(timer); resolve(error.code || error.message); });
  });
  assert.equal(mismatch, 'ERR_TLS_CERT_ALTNAME_INVALID', 'a certificate for another name must be rejected, got ' + mismatch);

  socket = await connect(server);
  const stopStarted = Date.now();
  const bye = await exchange(socket, 'POST /shutdown HTTP/1.1\r\nHost: localhost\r\n\r\n');
  assert.equal(bye.status, 200);
  const code = await Promise.race([server.exit, sleep(10000).then(() => 'timeout')]);
  const shutdownMs = Date.now() - stopStarted;
  assert.equal(code, 0, 'TLS service must drain and exit cleanly, got ' + code);
  socket.destroy();

  const summary = {
    tlsBackend: 'rustls', trustedChain: 'ca + server leaf', verifiedHandshake: true,
    routed: { root: root200.status, health: health.status },
    keepAliveReuse: 2, bodyEcho: echoed.status, plaintextAnswered: false, plaintextBytes: plainResult.data.length, plaintextClosed: plainResult.closed,
    nameMismatch: mismatch, gracefulExit: code, shutdownMs, fullTests: false, benchmarks: false,
  };
  fs.writeFileSync(path.join(work, 'summary.json'), JSON.stringify(summary, null, 2) + '\n');
  console.log(JSON.stringify(summary));
}
main().catch(error => { console.error(error.stack); process.exitCode = 1; }).finally(() => {
  restoreConfig();
  if (child && !child.killed) child.kill();
});
