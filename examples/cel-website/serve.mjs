// Local launcher. The public HTTP application and its routes live in src/*.cer.
import { spawn } from 'node:child_process';
import { existsSync, statSync } from 'node:fs';
import { mkdtemp, rmdir } from 'node:fs/promises';
import http from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { playgroundOptions } from './scripts/playground-options.mjs';

const project = path.dirname(fileURLToPath(import.meta.url));
const binary = process.platform === 'win32' ? 'cel.exe' : 'cel';
const built = ['release', 'debug'].map(profile => path.resolve(project, '../../target', profile, binary));
const recent = built.filter(existsSync).sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
const configured = process.env.CEL_BIN;
const cel = configured && /[\\/]/.test(configured) ? path.resolve(configured) : configured || recent[0] || binary;
const address = process.env.CEL_WEBSITE_ADDRESS || '127.0.0.1:4816';
const externalRunner = process.env.CEL_WEBSITE_RUNNER_URL;
const maxBody = 96 * 1024;
const maxSource = 32 * 1024;
const jobs = new Set();
let active = 0;

function failure(message) {
  return { ok: false, stdout: '', result: null, diagnostics: [{ stage: 'runner', message }] };
}

function send(res, status, report) {
  if (res.destroyed || res.writableEnded) return;
  res.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
  res.end(JSON.stringify(report));
}

async function readJob(req) {
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > maxBody) throw new Error('Request exceeds the byte limit.');
    chunks.push(chunk);
  }
  const job = JSON.parse(Buffer.concat(chunks).toString('utf8'));
  if (!job || !['program', 'snippet'].includes(job.mode) || typeof job.source !== 'string'
      || !job.source.trim() || Buffer.byteLength(job.source) > maxSource) {
    throw new Error('Expected a Cel program or snippet of up to 32 KiB.');
  }
  return job;
}

async function execute(job, res) {
  const cwd = await mkdtemp(path.join(tmpdir(), 'cel-website-'));
  try {
    if (res.destroyed) return;
    const command = job.mode === 'program' ? ['run', '-'] : ['eval', '--stdin'];
    const args = [...command, ...playgroundOptions];
    // Pass only what is needed to start the executable on this platform.
    const env = {};
    for (const key of ['PATH', 'SystemRoot', 'WINDIR', 'TEMP', 'TMP', 'LD_LIBRARY_PATH']) {
      if (process.env[key]) env[key] = process.env[key];
    }
    const child = spawn(cel, args, { cwd, env, windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
    jobs.add(child);
    let stopReason = '';
    const kill = () => child.kill('SIGKILL');
    const timer = setTimeout(() => { stopReason = 'Time limit exceeded.'; kill(); }, 3500);
    res.once('close', kill);
    const chunks = [];
    let size = 0;
    try {
      await new Promise((resolve, reject) => {
        child.on('error', reject);
        child.stdout.on('data', chunk => {
          size += chunk.length;
          if (size <= 192 * 1024) chunks.push(chunk);
          else { stopReason = 'Result exceeds the output limit.'; kill(); }
        });
        child.once('close', resolve);
        child.stdin.on('error', () => {}); // A compile error can close stdin early.
        child.stdin.end(job.source);
      });
      if (stopReason) return send(res, 422, failure(stopReason));
      const report = JSON.parse(Buffer.concat(chunks).toString('utf8'));
      send(res, 200, report);
    } finally {
      clearTimeout(timer);
      res.off('close', kill);
      jobs.delete(child);
    }
  } finally {
    await rmdir(cwd);
  }
}

// A private process adapter lets the Cel HTTP application use the normal CLI stdin/JSON contract.
// A public deployment supplies its own OS-isolated worker at CEL_WEBSITE_RUNNER_URL.
const adapter = http.createServer(async (req, res) => {
  const localHost = '127.0.0.1:' + adapter.address().port;
  if (req.headers.host !== localHost || req.headers.origin || req.headers['sec-fetch-mode']) {
    return send(res, 403, failure('Private runner.'));
  }
  if (req.method !== 'POST' || req.url !== '/run') return send(res, 404, failure('Unknown endpoint.'));
  if (req.headers['content-type']?.split(';')[0] !== 'application/json') {
    return send(res, 415, failure('Expected application/json.'));
  }
  if (active >= 2) return send(res, 429, failure('Runner is busy. Try again.'));
  active++;
  try {
    let job;
    try { job = await readJob(req); }
    catch { return send(res, 400, failure('Invalid program or request exceeds the byte limit.')); }
    await execute(job, res);
  } catch {
    send(res, 503, failure('Cel did not return an execution report.'));
  } finally {
    active--;
  }
});
adapter.requestTimeout = 5000;
adapter.headersTimeout = 5000;
adapter.timeout = 6000;

if (!externalRunner && !/^127\.0\.0\.1:\d+$/.test(address)) {
  throw new Error('For a public listener, configure an isolated CEL_WEBSITE_RUNNER_URL.');
}
if (!externalRunner) {
  await new Promise((resolve, reject) => {
    adapter.once('error', reject);
    adapter.listen(0, '127.0.0.1', resolve);
  });
}
const workerUrl = externalRunner || 'http://127.0.0.1:' + adapter.address().port + '/run';
const site = spawn(cel, ['run-project', project, 'main', '--service', '--allow-io',
  '--io-root', path.join(project, 'public'), '--allow-env', 'CEL_WEBSITE_ADDRESS',
  '--allow-env', 'CEL_WEBSITE_RUNNER_URL'], {
  cwd: project, windowsHide: true, stdio: 'inherit',
  env: { ...process.env, CEL_WEBSITE_ADDRESS: address, CEL_WEBSITE_RUNNER_URL: workerUrl }
});
function shutdown() {
  for (const job of jobs) job.kill('SIGKILL');
  site.kill();
  if (adapter.listening) { adapter.close(); adapter.closeAllConnections(); }
}
site.on('error', err => {
  console.error('Unable to start Cel. Set CEL_BIN to the executable path.\n' + err.message);
  process.exitCode = 1;
});
site.once('close', code => { shutdown(); process.exitCode ||= code ?? 0; });
process.once('SIGTERM', shutdown);
process.once('SIGINT', shutdown);
console.log('Cel website: http://' + address);
