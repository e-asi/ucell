#!/usr/bin/env node
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const repoRoot = path.resolve(__dirname, '..', '..', '..');
const measureDir = path.resolve(__dirname);

function resolveCelBinary() {
  if (process.env.CEL_BIN) return process.env.CEL_BIN;
  const exe = process.platform === 'win32' ? 'cel.exe' : 'cel';
  const candidates = [
    path.join(repoRoot, 'target', 'release', exe),
    path.join(repoRoot, 'target', 'debug', exe),
  ];
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) return candidate;
  }
  return exe;
}

const DEFAULT_CASES = [
  // Core 8B workloads with 64 rounds so p95/p99 tail spikes are observable.
  { label: 'process_dict@1k', kind: 'process_dict', rounds: 64, size: 1024, checkRatios: true },
  { label: 'table@1k', kind: 'table', rounds: 64, size: 1024, checkRatios: true },
  { label: 'ordered_table@1k', kind: 'ordered_table', rounds: 64, size: 1024, checkRatios: true },
  { label: 'map@1k', kind: 'map', rounds: 64, size: 1024, checkRatios: true },
  // 128B heap-backed Binary payloads (non-8B fallback + CowBinary::Heap).
  { label: 'table_blob128@1k', kind: 'table_blob', rounds: 32, size: 1024, checkRatios: false },
  { label: 'ordered_table_blob128@1k', kind: 'ordered_table_blob', rounds: 32, size: 1024, checkRatios: false },
  // Ordered navigation: first/next (read), range-256 (update), last/prev (traverse).
  {
    label: 'ordered_table_nav@1k',
    kind: 'ordered_table_nav',
    rounds: 32,
    size: 1024,
    checkRatios: false,
    phaseAliases: { read: 'fwd_walk', update: 'range_256', traverse: 'rev_walk' },
  },
  // Ordered prefix scan: 8B prefix_256 (read) and 128B blob prefix_256 (traverse).
  {
    label: 'ordered_table_prefix@1k',
    kind: 'ordered_table_prefix',
    rounds: 32,
    size: 1024,
    checkRatios: false,
    phaseAliases: { read: 'prefix_256', update: 'put_blob128', traverse: 'prefix_blob128' },
  },
  // ZSet, Bag, and Cache tables (direct JIT fast paths + zero-copy streaming).
  {
    label: 'zset_table@1k',
    kind: 'zset_table',
    rounds: 32,
    size: 1024,
    checkRatios: false,
    phaseAliases: { insert: 'zadd', read: 'zrank', update: 'zincrby', traverse: 'zrange_256', delete: 'zrem' },
  },
  {
    label: 'bag_table@1k',
    kind: 'bag_table',
    rounds: 32,
    size: 1024,
    checkRatios: false,
    phaseAliases: { read: 'contains', traverse: 'lookup' },
  },
  {
    label: 'cache_table@1k',
    kind: 'cache_table',
    rounds: 32,
    size: 1024,
    checkRatios: false,
    phaseAliases: { insert: 'put_ex', read: 'get', update: 'touch', traverse: 'ttl' },
  },
  // Persistent OrderedMap CoW fork + 10% updates.
  {
    label: 'map_cow@1k',
    kind: 'map_cow',
    rounds: 32,
    size: 1024,
    checkRatios: false,
    phaseAliases: { update: 'fork_10pct' },
  },
  // Cross-partition scale (size=32768 > SPLIT_ROWS=16384).
  { label: 'ordered_table@32k', kind: 'ordered_table', rounds: 8, size: 32768, checkRatios: true },
  {
    label: 'ordered_table_nav@32k',
    kind: 'ordered_table_nav',
    rounds: 8,
    size: 32768,
    checkRatios: false,
    phaseAliases: { read: 'fwd_walk', update: 'range_256', traverse: 'rev_walk' },
  },
];

function parseArgs(argv) {
  let quick = false;
  let jsonOut = false;
  let only = null;
  for (const arg of argv) {
    if (arg === '--quick') quick = true;
    else if (arg === '--json') jsonOut = true;
    else if (arg.startsWith('--only=')) {
      only = new Set(arg.slice('--only='.length).split(',').filter(Boolean));
    } else if (arg === '-h' || arg === '--help') {
      console.log('Usage: node tests/performance/measure/run-crud.cjs [--quick] [--json] [--only=label1,label2]');
      process.exit(0);
    }
  }
  return { quick, jsonOut, only };
}

function runCase(celBin, spec) {
  const args = ['run-project', measureDir, 'crud', '--', spec.kind, String(spec.rounds), String(spec.size)];
  const res = spawnSync(celBin, args, {
    cwd: repoRoot,
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  });
  if (res.status !== 0) {
    throw new Error(`${spec.label} failed (exit ${res.status}):\n${res.stderr || res.stdout}`);
  }
  const parsed = JSON.parse(res.stdout.trim());
  if (parsed.variant !== 'Ok') {
    throw new Error(`${spec.label} returned non-Ok: ${res.stdout.trim()}`);
  }
  const phases = {};
  for (const entry of parsed.value) {
    const s = entry.stats;
    const div = spec.size;
    const p50 = Number(s.p50_ns) / div;
    const min = Number(s.min_ns) / div;
    const avg = Number(s.avg_ns) / div;
    const p95 = Number(s.p95_ns) / div;
    const p99 = Number(s.p99_ns) / div;
    phases[entry.operation] = {
      display: (spec.phaseAliases && spec.phaseAliases[entry.operation]) || entry.operation,
      p50,
      min,
      avg,
      p95,
      p99,
      tailRatio: p50 > 0 ? p99 / p50 : 0,
    };
  }
  const insertP50 = phases.insert ? phases.insert.p50 : 0;
  const readToInsert = insertP50 > 0 && phases.read ? phases.read.p50 / insertP50 : null;
  const traverseToInsert = insertP50 > 0 && phases.traverse ? phases.traverse.p50 / insertP50 : null;
  return { spec, phases, readToInsert, traverseToInsert };
}

function pad(str, width, right = false) {
  const s = String(str);
  if (s.length >= width) return s;
  return right ? ' '.repeat(width - s.length) + s : s + ' '.repeat(width - s.length);
}

function fmt(n) {
  return n.toFixed(2);
}

function main() {
  const { quick, jsonOut, only } = parseArgs(process.argv.slice(2));
  const celBin = resolveCelBinary();
  let cases = DEFAULT_CASES.map((c) => ({
    ...c,
    rounds: quick ? Math.min(c.rounds, c.size > 4096 ? 4 : 12) : c.rounds,
  }));
  if (only) {
    cases = cases.filter((c) => only.has(c.label) || only.has(c.kind));
  }
  if (cases.length === 0) {
    console.error('No matching benchmark cases.');
    process.exit(1);
  }

  const results = [];
  const warnings = [];
  for (const spec of cases) {
    const out = runCase(celBin, spec);
    results.push(out);
    if (spec.checkRatios) {
      if (out.readToInsert !== null && out.readToInsert > 1.5) {
        warnings.push(`${spec.label}: read/insert = ${out.readToInsert.toFixed(2)}x (> 1.50x)`);
      }
      if (out.traverseToInsert !== null && out.traverseToInsert > 2.5) {
        warnings.push(`${spec.label}: traverse/insert = ${out.traverseToInsert.toFixed(2)}x (> 2.50x)`);
      }
    }
    if (spec.rounds >= 32) {
      for (const [op, m] of Object.entries(out.phases)) {
        if (m.tailRatio > 4.0) {
          warnings.push(`${spec.label}.${op}: p99/p50 = ${m.tailRatio.toFixed(2)}x (> 4.00x)`);
        }
      }
    }
  }

  if (jsonOut) {
    console.log(JSON.stringify({ celBin, results, warnings }, null, 2));
    return;
  }

  console.log(`Binary: ${celBin}\n`);
  const header = [
    pad('Workload', 26),
    pad('Phase', 12),
    pad('p50', 8, true),
    pad('min', 8, true),
    pad('avg', 8, true),
    pad('p95', 8, true),
    pad('p99', 8, true),
    pad('p99/p50', 8, true),
  ].join('  ');
  console.log(header);
  console.log('-'.repeat(header.length));

  for (const { spec, phases, readToInsert, traverseToInsert } of results) {
    const order = ['insert', 'read', 'update', 'traverse', 'delete'];
    let first = true;
    for (const op of order) {
      const m = phases[op];
      if (!m) continue;
      const row = [
        pad(first ? `${spec.label} (r=${spec.rounds})` : '', 26),
        pad(m.display, 12),
        pad(fmt(m.p50), 8, true),
        pad(fmt(m.min), 8, true),
        pad(fmt(m.avg), 8, true),
        pad(fmt(m.p95), 8, true),
        pad(fmt(m.p99), 8, true),
        pad(`${m.tailRatio.toFixed(2)}x`, 8, true),
      ].join('  ');
      console.log(row);
      first = false;
    }
    if (spec.checkRatios && readToInsert !== null && traverseToInsert !== null) {
      console.log(
        `  ratios: read/insert=${readToInsert.toFixed(2)}x  traverse/insert=${traverseToInsert.toFixed(2)}x`
      );
    }
  }

  if (warnings.length > 0) {
    console.log('\nAlerts:');
    for (const w of warnings) console.log(`  - ${w}`);
  } else {
    console.log('\nAlerts: none (all read/insert, traverse/insert, and p99/p50 guards within threshold)');
  }
}

main();
