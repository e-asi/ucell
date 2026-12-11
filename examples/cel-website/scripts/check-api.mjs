// Exercise each published default through the same CLI modes used by the editor.
import { execFile } from 'node:child_process';
import { readdir, readFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { playgroundOptions } from './playground-options.mjs';

const project = fileURLToPath(new URL('../', import.meta.url));
const assetDir = path.join(project, 'public/api-help');
const defaultBinary = path.resolve(project, '../../target/debug', process.platform === 'win32' ? 'cel.exe' : 'cel');
const cel = process.env.CEL_BIN || (existsSync(defaultBinary) ? defaultBinary : 'cel');
const selected = new Set(process.argv.slice(2));
const jobs = [];
for (const filename of await readdir(assetDir)) {
  const mod = path.basename(filename, '.json');
  if (!filename.endsWith('.json') || (selected.size && !selected.has(mod))) continue;
  const entries = JSON.parse(await readFile(path.join(assetDir, filename), 'utf8'));
  for (const [key, entry] of Object.entries(entries)) if (entry.example) jobs.push({key, mod, ...entry.example});
}
if (!jobs.length) throw new Error('No API examples matched.');
let index = 0, local = 0;
const failed = [];
async function verify() {
  while (index < jobs.length) {
    const job = jobs[index++];
    const args = ['run', '-'];
    if (job.execution === 'online') {
      args.push(...playgroundOptions);
    } else {
      local++;
      args.push('--json', '--allow-io', '--check');
      if (job.mod === 'distributed' || job.mod === 'erpc') args.push('--node','demo@localhost','--accept','peer@localhost','--local-dev');
    }
    const error = await new Promise(resolve => {
      const child = execFile(cel, args, { timeout: 8000, windowsHide: true }, (err, out) => {
        try {
          const report = JSON.parse(out);
          resolve(report.ok && !err ? null : report.diagnostics?.[0]?.message || err?.message || 'Run failed');
        } catch { resolve(err?.message || 'Invalid CLI report'); }
      });
      child.stdin.on('error', () => {});
      child.stdin.end(job.source);
    });
    if (error) failed.push(job.key + ' — ' + error);
  }
}
await Promise.all(Array.from({length: 4}, verify));
if (failed.length) throw new Error(failed.join('\n'));
console.log(`Ran ${jobs.length-local} online examples and checked ${local} local programs.`);
