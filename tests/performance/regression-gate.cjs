'use strict';

const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '../..');
const EX = name => name + (process.platform === 'win32' ? '.exe' : '');

function sha256File(filePath) {
    return createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
}

function sha256Text(text) {
    return createHash('sha256').update(text).digest('hex');
}

function cleanEnv(extra = {}) {
    const env = { ...process.env, ...extra };
    delete env.UCELL_JIT;
    delete env.UCELL_JIT_POLL;
    return env;
}

function runCmd(executable, args, opts = {}) {
    const start = process.hrtime.bigint();
    const child = spawnSync(executable, args.map(String), {
        cwd: opts.cwd || ROOT,
        env: opts.env || cleanEnv(),
        encoding: 'utf8',
        windowsHide: true,
        timeout: opts.timeout || 180_000,
        maxBuffer: 32 * 1024 * 1024,
    });
    const ns = Number(process.hrtime.bigint() - start);
    if (child.error || child.status !== 0) {
        throw new Error(
            `${executable} ${args.join(' ')} failed (${child.error || child.status || child.signal})\n${child.stdout || ''}${child.stderr || ''}`
        );
    }
    return { stdout: child.stdout, stderr: child.stderr, ns };
}

function buildWorker(outExe) {
    fs.mkdirSync(path.dirname(outExe), { recursive: true });
    const cargo = runCmd('cargo', ['build', '--release', '--locked', '--offline', '-p', 'ucell', '--message-format=json']);
    const artifacts = cargo.stdout
        .trim()
        .split(/\r?\n/)
        .filter(Boolean)
        .map(JSON.parse)
        .filter(x => x.reason === 'compiler-artifact');
    const rustFlags = ['--edition=2021', '-O', '-C', 'lto=thin', '-C', 'codegen-units=1', '-C', 'target-cpu=native', '--cfg', 'ucell_vm'];
    for (const crate of ['ucell_nested_vm', 'ucellc_mir', 'ucellc_parser', 'ucell_allocator', 'ucellc_llvm']) {
        const files = artifacts
            .filter(x => x.target.name.replaceAll('-', '_') === crate)
            .flatMap(x => x.filenames)
            .filter(file => file.endsWith('.rlib'));
        if (files.length !== 1) throw new Error(`expected one Release rlib for ${crate}, got ${files.length}`);
        rustFlags.push('--extern', `${crate}=${files[0]}`);
        if (crate === 'ucell_nested_vm') rustFlags.push('-L', `dependency=${path.dirname(files[0])}`);
    }
    const workerSrc = path.join(__dirname, 'four-language', 'worker.rs');
    runCmd('rustc', [...rustFlags, workerSrc, '-o', outExe]);
    return outExe;
}

function median(values) {
    const sorted = [...values].sort((a, b) => a - b);
    const mid = Math.floor(sorted.length / 2);
    return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

function percentile(values, p) {
    const sorted = [...values].sort((a, b) => a - b);
    if (!sorted.length) return 0;
    const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((sorted.length * p) / 100) - 1));
    return sorted[idx];
}

function madPct(values) {
    const med = median(values);
    if (med <= 0) return 0;
    const deviations = values.map(v => Math.abs(v - med));
    return (median(deviations) / med) * 100;
}

function writeCsv(filePath, rows) {
    if (!rows.length) return;
    const keys = Object.keys(rows[0]);
    const q = v => `"${String(v ?? '').replaceAll('"', '""')}"`;
    const lines = [keys.join(','), ...rows.map(r => keys.map(k => q(r[k])).join(','))];
    fs.writeFileSync(filePath, lines.join('\n') + '\n');
}

function parseArgs(argv) {
    const cfg = {
        mode: 'worker',
        before: null,
        after: null,
        buildWorkerTo: null,
        cases: [],
        aaRounds: 5,
        abRounds: 9,
        batch: 8,
        warmup: 1,
        samplesPerRound: 3,
        seed: 37,
        minRegressionPct: 3.0,
        maxFuelRegressionPct: 0.0,
        maxMemRegressionPct: 5.0,
        maxRssRegressionPct: 15.0,
        rssAbsFloorBytes: 4 * 1024 * 1024,
        irDigest: false,
        injectRegressionPct: 0.0,
        output: null,
    };
    const args = [...argv];
    while (args.length) {
        const flag = args.shift();
        if (flag === '--ir-digest') {
            cfg.irDigest = true;
            continue;
        }
        const val = args.shift();
        if (val === undefined) throw new Error(`missing value for ${flag}`);
        switch (flag) {
            case '--mode': cfg.mode = val; break;
            case '--before': cfg.before = path.resolve(val); break;
            case '--after': cfg.after = path.resolve(val); break;
            case '--build-worker': cfg.buildWorkerTo = path.resolve(val); break;
            case '--case': cfg.cases.push(val); break;
            case '--aa-rounds': cfg.aaRounds = Number(val); break;
            case '--ab-rounds': cfg.abRounds = Number(val); break;
            case '--batch': cfg.batch = Number(val); break;
            case '--warmup': cfg.warmup = Number(val); break;
            case '--samples-per-round': cfg.samplesPerRound = Number(val); break;
            case '--seed': cfg.seed = Number(val); break;
            case '--min-regression-pct': cfg.minRegressionPct = Number(val); break;
            case '--max-fuel-regression-pct': cfg.maxFuelRegressionPct = Number(val); break;
            case '--max-mem-regression-pct': cfg.maxMemRegressionPct = Number(val); break;
            case '--max-rss-regression-pct': cfg.maxRssRegressionPct = Number(val); break;
            case '--rss-abs-floor-bytes': cfg.rssAbsFloorBytes = Number(val); break;
            case '--inject-regression-pct': cfg.injectRegressionPct = Number(val); break;
            case '--output': cfg.output = path.resolve(val); break;
            default: throw new Error(`unknown flag ${flag}`);
        }
    }
    if (!cfg.output) {
        const stamp = new Date().toISOString().replace(/[:.]/g, '-');
        cfg.output = path.join(ROOT, 'target', `perf-gate-${stamp}`);
    }
    return cfg;
}

function parseWorkerCase(spec) {
    const parts = spec.split(':');
    const name = parts[0];
    const size = Number(parts[1]);
    const engine = parts[2] || 'micro';
    if (!name || !Number.isFinite(size)) throw new Error(`invalid worker case spec: ${spec}`);
    return { id: `${name}/${size}/${engine}`, name, size, engine };
}

function runWorkerOnce(exe, item, cfg, isAfter = false) {
    const env = cleanEnv({ UCELL_REPORT_RSS: '1' });
    const res = runCmd(exe, [
        item.engine,
        item.name,
        item.size,
        cfg.seed,
        cfg.batch,
        cfg.warmup,
        cfg.samplesPerRound,
    ], { env });
    const lines = res.stdout.trim().split(/\r?\n/).filter(Boolean);
    const measured = [];
    for (const line of lines) {
        const cols = line.split(',');
        const trial = Number(cols[0]);
        if (trial < cfg.warmup) continue;
        let usPerCall = Number(cols[1]) / cfg.batch / 1000;
        if (isAfter && cfg.injectRegressionPct > 0) {
            usPerCall *= 1 + cfg.injectRegressionPct / 100;
        }
        measured.push({
            us: usPerCall,
            digest: cols[2],
            fuel: Number(cols[3]) / cfg.batch,
            peakLogicalBytes: Number(cols[4]),
            backend: cols[5] || 'unknown',
            metered: cols[6] || 'unknown',
            rssBytes: cols[7] ? Number(cols[7]) : 0,
        });
    }
    return measured;
}

function runCliOnce(exe, cerPath, cfg, isAfter = false) {
    const env = cleanEnv();
    const res = runCmd(exe, ['run', '--json', cerPath], { env });
    const parsed = JSON.parse(res.stdout);
    let us = res.ns / 1000;
    if (isAfter && cfg.injectRegressionPct > 0) {
        us *= 1 + cfg.injectRegressionPct / 100;
    }
    const digest = sha256Text(JSON.stringify({
        ok: parsed.ok,
        value: parsed.value,
        stdout: parsed.stdout,
        error: parsed.error,
    }));
    return [{
        us,
        digest,
        fuel: Number(parsed.stats?.fuelUsed ?? parsed.fuelUsed ?? 0),
        peakLogicalBytes: Number(parsed.stats?.peakLogicalMemoryBytes ?? parsed.peakLogicalMemoryBytes ?? 0),
        backend: 'cli',
        metered: 'yes',
        rssBytes: 0,
    }];
}

function emitIrDigest(exe, outDir, label) {
    const irFile = path.join(outDir, `ir-${label}.ll`);
    runCmd(exe, ['emit-library-llvm', irFile], { env: cleanEnv() });
    const text = fs.readFileSync(irFile, 'utf8');
    const lines = text.split(/\r?\n/);
    const functions = lines.filter(l => l.startsWith('define ')).length;
    return {
        file: irFile,
        sha256: sha256Text(text),
        bytes: Buffer.byteLength(text, 'utf8'),
        lines: lines.length,
        functions,
    };
}

function main() {
    const cfg = parseArgs(process.argv.slice(2));
    if (cfg.buildWorkerTo) {
        const built = buildWorker(cfg.buildWorkerTo);
        console.log(`Built worker: ${built}`);
        if (!cfg.before && !cfg.after) return;
    }
    if (!cfg.before || !cfg.after) {
        throw new Error('both --before and --after are required');
    }
    if (!cfg.cases.length) {
        cfg.cases = cfg.mode === 'worker'
            ? ['integer_branch:8192:micro-bytecode-stack', 'bitmix:8192:micro-mir', 'map_updates:2048:micro-mir']
            : [];
    }
    fs.mkdirSync(cfg.output, { recursive: true });

    const aaRows = [];
    const abRows = [];
    const summaryRows = [];
    let overallPass = true;

    for (const rawSpec of cfg.cases) {
        const item = cfg.mode === 'worker'
            ? parseWorkerCase(rawSpec)
            : { id: path.basename(rawSpec), path: path.resolve(rawSpec) };

        // 1. A/A Noise Floor
        const aaLeft = [];
        const aaRight = [];
        const aaLeftFuel = [];
        const aaRightFuel = [];
        for (let r = 0; r < cfg.aaRounds; r++) {
            const first = r % 2 === 0 ? 'A1' : 'A2';
            const second = r % 2 === 0 ? 'A2' : 'A1';
            for (const slot of [first, second]) {
                const samples = cfg.mode === 'worker'
                    ? runWorkerOnce(cfg.before, item, cfg, false)
                    : runCliOnce(cfg.before, item.path, cfg, false);
                for (const s of samples) {
                    aaRows.push({ case: item.id, round: r, side: slot, ...s });
                    if (slot === 'A1') {
                        aaLeft.push(s.us);
                        aaLeftFuel.push(s.fuel);
                    } else {
                        aaRight.push(s.us);
                        aaRightFuel.push(s.fuel);
                    }
                }
            }
        }
        const aaMed1 = median(aaLeft);
        const aaMed2 = median(aaRight);
        const aaDeltaPct = ((aaMed2 - aaMed1) / aaMed1) * 100;
        const aaMad = Math.max(madPct(aaLeft), madPct(aaRight));
        const noiseBandPct = Math.max(
            cfg.minRegressionPct,
            Number((2.5 * Math.abs(aaDeltaPct) + 1.5 * aaMad).toFixed(2))
        );
        const aaFuel1 = median(aaLeftFuel);
        const aaFuel2 = median(aaRightFuel);
        const aaFuelDeltaPct = aaFuel1 > 0 ? Math.abs(((aaFuel2 - aaFuel1) / aaFuel1) * 100) : 0;
        const aaFuelSpreadPct = Math.max(madPct(aaLeftFuel), madPct(aaRightFuel));
        const fuelTolerancePct = Math.max(cfg.maxFuelRegressionPct, 3.0 * aaFuelDeltaPct + 3.0 * aaFuelSpreadPct);

        // 2. Alternating A/B
        const beforeSamples = [];
        const afterSamples = [];
        for (let r = 0; r < cfg.abRounds; r++) {
            const order = r % 2 === 0 ? ['before', 'after'] : ['after', 'before'];
            for (const side of order) {
                const exe = side === 'before' ? cfg.before : cfg.after;
                const samples = cfg.mode === 'worker'
                    ? runWorkerOnce(exe, item, cfg, side === 'after')
                    : runCliOnce(exe, item.path, cfg, side === 'after');
                for (const s of samples) {
                    abRows.push({ case: item.id, round: r, side, ...s });
                    (side === 'before' ? beforeSamples : afterSamples).push(s);
                }
            }
        }

        // 3. Four-Pillar Verdict
        const bUs = beforeSamples.map(s => s.us);
        const aUs = afterSamples.map(s => s.us);
        const bMed = median(bUs);
        const aMed = median(aUs);
        const abDeltaPct = ((aMed - bMed) / bMed) * 100;

        const bDigest = beforeSamples[0].digest;
        const aDigest = afterSamples[0].digest;
        const functionalOk =
            beforeSamples.every(s => s.digest === bDigest) &&
            afterSamples.every(s => s.digest === aDigest) &&
            bDigest === aDigest;

        const bFuel = median(beforeSamples.map(s => s.fuel));
        const aFuel = median(afterSamples.map(s => s.fuel));
        const fuelDeltaPct = bFuel > 0 ? ((aFuel - bFuel) / bFuel) * 100 : 0;
        const fuelOk = fuelDeltaPct <= fuelTolerancePct + 1e-9;

        const bMem = Math.max(...beforeSamples.map(s => s.peakLogicalBytes));
        const aMem = Math.max(...afterSamples.map(s => s.peakLogicalBytes));
        const memDeltaPct = bMem > 0 ? ((aMem - bMem) / bMem) * 100 : 0;
        const memOk = memDeltaPct <= cfg.maxMemRegressionPct + 1e-9;

        const bRss = Math.max(...beforeSamples.map(s => s.rssBytes));
        const aRss = Math.max(...afterSamples.map(s => s.rssBytes));
        const rssDeltaBytes = aRss - bRss;
        const rssDeltaPct = bRss > 0 ? (rssDeltaBytes / bRss) * 100 : 0;
        const rssOk = bRss === 0 || rssDeltaBytes <= cfg.rssAbsFloorBytes || rssDeltaPct <= cfg.maxRssRegressionPct;

        let latencyStatus = 'NOISE';
        if (abDeltaPct > noiseBandPct) latencyStatus = 'REGRESSED';
        else if (abDeltaPct < -noiseBandPct) latencyStatus = 'IMPROVED';

        const reasons = [];
        if (!functionalOk) reasons.push('ORACLE_MISMATCH');
        if (!fuelOk) reasons.push(`FUEL_REGRESSED(+${fuelDeltaPct.toFixed(2)}%)`);
        if (!memOk) reasons.push(`LOGICAL_MEM_REGRESSED(+${memDeltaPct.toFixed(2)}%)`);
        if (!rssOk) reasons.push(`RSS_REGRESSED(+${rssDeltaPct.toFixed(2)}%)`);
        if (latencyStatus === 'REGRESSED') reasons.push(`LATENCY_REGRESSED(+${abDeltaPct.toFixed(2)}% > +${noiseBandPct.toFixed(2)}%)`);

        const pass = reasons.length === 0;
        if (!pass) overallPass = false;

        summaryRows.push({
            case: item.id,
            backend_before: beforeSamples[0].backend,
            backend_after: afterSamples[0].backend,
            metered_after: afterSamples[0].metered,
            aa_delta_pct: Number(aaDeltaPct.toFixed(2)),
            aa_mad_pct: Number(aaMad.toFixed(2)),
            noise_band_pct: Number(noiseBandPct.toFixed(2)),
            before_p50_us: Number(bMed.toFixed(3)),
            after_p50_us: Number(aMed.toFixed(3)),
            before_p95_us: Number(percentile(bUs, 95).toFixed(3)),
            after_p95_us: Number(percentile(aUs, 95).toFixed(3)),
            ab_delta_pct: Number(abDeltaPct.toFixed(2)),
            latency_status: latencyStatus,
            fuel_before: Number(bFuel.toFixed(1)),
            fuel_after: Number(aFuel.toFixed(1)),
            fuel_delta_pct: Number(fuelDeltaPct.toFixed(2)),
            peak_logical_before: bMem,
            peak_logical_after: aMem,
            rss_peak_before: bRss,
            rss_peak_after: aRss,
            rss_delta_pct: Number(rssDeltaPct.toFixed(2)),
            verdict: pass ? 'PASS' : 'FAIL',
            reasons: reasons.join(';'),
        });
    }

    let irAttribution = null;
    if (cfg.irDigest && cfg.mode === 'worker') {
        const beforeIr = emitIrDigest(cfg.before, cfg.output, 'before');
        const afterIr = emitIrDigest(cfg.after, cfg.output, 'after');
        irAttribution = {
            identical: beforeIr.sha256 === afterIr.sha256,
            before: beforeIr,
            after: afterIr,
            lineDelta: afterIr.lines - beforeIr.lines,
            byteDelta: afterIr.bytes - beforeIr.bytes,
        };
    }

    writeCsv(path.join(cfg.output, 'aa-samples.csv'), aaRows);
    writeCsv(path.join(cfg.output, 'ab-samples.csv'), abRows);
    writeCsv(path.join(cfg.output, 'gate-summary.csv'), summaryRows);

    const report = {
        timestamp: new Date().toISOString(),
        host: { platform: process.platform, arch: process.arch, cpus: os.cpus().length, cpuModel: os.cpus()[0]?.model },
        env: { UCELL_JIT: 'unset', UCELL_JIT_POLL: 'unset' },
        before: { path: cfg.before, sha256: sha256File(cfg.before) },
        after: { path: cfg.after, sha256: sha256File(cfg.after) },
        config: {
            mode: cfg.mode,
            aaRounds: cfg.aaRounds,
            abRounds: cfg.abRounds,
            batch: cfg.batch,
            warmup: cfg.warmup,
            samplesPerRound: cfg.samplesPerRound,
            minRegressionPct: cfg.minRegressionPct,
            maxFuelRegressionPct: cfg.maxFuelRegressionPct,
            maxMemRegressionPct: cfg.maxMemRegressionPct,
            maxRssRegressionPct: cfg.maxRssRegressionPct,
            injectRegressionPct: cfg.injectRegressionPct,
        },
        irAttribution,
        overallVerdict: overallPass ? 'PASS' : 'FAIL',
        cases: summaryRows,
    };
    fs.writeFileSync(path.join(cfg.output, 'gate-report.json'), JSON.stringify(report, null, 2) + '\n');

    console.table(summaryRows.map(r => ({
        case: r.case,
        aa_band: `±${r.noise_band_pct}%`,
        before_us: r.before_p50_us,
        after_us: r.after_p50_us,
        delta: `${r.ab_delta_pct >= 0 ? '+' : ''}${r.ab_delta_pct}%`,
        rss_mb: r.rss_peak_after ? (r.rss_peak_after / 1048576).toFixed(1) : 'n/a',
        verdict: r.verdict,
        reasons: r.reasons,
    })));
    console.log(`Overall gate verdict: ${report.overallVerdict} (${path.join(cfg.output, 'gate-report.json')})`);
    process.exit(overallPass ? 0 : 1);
}

main();
