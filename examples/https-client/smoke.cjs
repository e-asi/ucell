// End-to-end check for the pure .cer HTTPS client: a real TLS service is
// started with its own CA, the client is run as a separate program, and the
// service is asked to drain afterwards.
const fs = require('fs'), path = require('path'), net = require('net'), tls = require('tls'), assert = require('assert'), { spawn } = require('child_process');
const root = path.resolve(__dirname, '../..'), work = path.resolve(process.argv[2] || path.join(root, 'target', 'https-client-' + Date.now()));
fs.mkdirSync(work, { recursive: true });
const binary = path.join(root, 'target/debug/ucell.exe'), configPath = path.join(root, 'examples/http-service/service.conf');
const port = 4050, caPem = fs.readFileSync(path.join(root, 'examples/http-service/tls/ca.pem'));
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
let server = null, original = null;

function enableTls() {
  original = fs.readFileSync(configPath, 'utf8');
  const updated = original.replace(/^tls\s*=\s*false\s*$/m, 'tls = true');
  assert.notEqual(updated, original, 'service.conf must contain "tls = false" to switch');
  fs.writeFileSync(configPath, updated);
}
function restoreConfig() {
  if (original !== null) { fs.writeFileSync(configPath, original); original = null; }
}
function startServer() {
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
async function waitForListener() {
  const until = Date.now() + 10000;
  for (;;) {
    const socket = net.createConnection({ host: '127.0.0.1', port });
    const opened = await new Promise(resolve => {
      socket.once('connect', () => { socket.destroy(); resolve(true); });
      socket.once('error', () => resolve(false));
    });
    if (opened) return;
    if (Date.now() > until) throw Error('TLS service never started: ' + server.stdout + server.stderr);
    await sleep(100);
  }
}
function runClient() {
  return new Promise(resolve => {
    const item = { stdout: '', stderr: '', code: null };
    const process = spawn(binary, ['run', 'examples/https-client/main.cer', '--allow-io', '--timeout-ms', '60000'], { cwd: root, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    process.stdout.on('data', bytes => item.stdout += bytes.toString());
    process.stderr.on('data', bytes => item.stderr += bytes.toString());
    process.on('close', code => { item.code = code; resolve(item); });
  });
}
async function shutdown() {
  return new Promise((resolve, reject) => {
    const socket = tls.connect({ host: '127.0.0.1', port, ca: caPem, servername: 'localhost' });
    socket.once('error', reject);
    socket.once('secureConnect', () => socket.write('POST /shutdown HTTP/1.1\r\nHost: localhost\r\n\r\n'));
    socket.once('data', () => { socket.destroy(); resolve(); });
  });
}

async function main() {
  enableTls();
  server = startServer();
  await waitForListener();

  const client = await runClient();
  fs.writeFileSync(path.join(work, 'client.stdout.log'), client.stdout);
  fs.writeFileSync(path.join(work, 'client.stderr.log'), client.stderr);
  assert.equal(client.code, 0, 'the client must exit cleanly: ' + client.stderr + client.stdout);
  for (const expected of ['ucell http service', '{"ok":true}', 'certificate mismatch rejected']) {
    assert.ok(client.stdout.includes(expected), 'client output is missing ' + JSON.stringify(expected) + ': ' + client.stdout);
  }

  await shutdown();
  const code = await Promise.race([server.exit, sleep(10000).then(() => 'timeout')]);
  assert.equal(code, 0, 'the service must drain and exit cleanly, got ' + code);

  const summary = {
    client: 'examples/https-client/main.cer', verifiedAgainst: 'ca + server leaf',
    requests: { root: 200, health: 200 }, nameMismatchRejected: true,
    clientExit: client.code, serverExit: code, fullTests: false, benchmarks: false,
  };
  fs.writeFileSync(path.join(work, 'summary.json'), JSON.stringify(summary, null, 2) + '\n');
  console.log(JSON.stringify(summary));
}
main().catch(error => { console.error(error.stack); process.exitCode = 1; }).finally(() => {
  restoreConfig();
  if (server && !server.closed) server.child.kill();
});
