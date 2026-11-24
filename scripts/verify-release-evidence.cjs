'use strict';

const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');
const UCELL = path.join(ROOT, 'target', 'release', 'ucell.exe');
const OUT = path.join(ROOT, 'target', 'release-evidence-latest');
fs.mkdirSync(OUT, { recursive: true });

function run(cmd, args, opts = {}) {
    const env = { ...process.env, ...(opts.env || {}) };
    delete env.UCELL_JIT;
    delete env.UCELL_JIT_POLL;
    const t0 = process.hrtime.bigint();
    const res = spawnSync(cmd, args, {
        cwd: ROOT,
        env,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 180_000,
        maxBuffer: 32 * 1024 * 1024,
    });
    const ms = Number(process.hrtime.bigint() - t0) / 1e6;
    return { status: res.status, stdout: res.stdout || '', stderr: res.stderr || '', ms: Number(ms.toFixed(1)) };
}

function assert(cond, msg) {
    if (!cond) throw new Error(`EVIDENCE CHECK FAILED: ${msg}`);
}

function verifyTool01Diagnostics() {
    // 1. Parse error with exact source location
    const rParse = run(UCELL, ['eval', '--json', '1 + ']);
    const pParse = JSON.parse(rParse.stdout);
    assert(!pParse.ok && pParse.diagnostics[0]?.stage === 'parse' && pParse.diagnostics[0]?.location?.line >= 1,
        `parse diagnostic missing location: ${rParse.stdout}`);

    // 2. Type error with machine-readable code & stage
    const rType = run(UCELL, ['eval', '--json', '1 + "bad"']);
    const pType = JSON.parse(rType.stdout);
    assert(!pType.ok && pType.diagnostics[0]?.stage === 'type' && pType.diagnostics[0]?.code,
        `type diagnostic missing code: ${rType.stdout}`);

    // 3. Runtime error with code & stdout preserved
    const rRt = run(UCELL, ['eval', '--json', 'print_u64(99); assert(false)']);
    const pRt = JSON.parse(rRt.stdout);
    assert(!pRt.ok && pRt.diagnostics[0]?.stage === 'runtime' && pRt.stdout.includes('99'),
        `runtime diagnostic failed: ${rRt.stdout}`);

    return {
        parseDiagWithLocation: pParse.diagnostics[0],
        typeDiag: pType.diagnostics[0],
        runtimeDiagWithStdout: { code: pRt.diagnostics[0].code, stdout: pRt.stdout.trim() },
    };
}

function verifyTool05ActorLogicalStack() {
    const r = run('cargo', ['test', '--locked', '--offline', '-p', 'ucell-nested-vm', '--lib', 'frozen_live_', '--', '--test-threads=1']);
    assert(r.status === 0, `TOOL-05 logical stack tests failed:\n${r.stdout}\n${r.stderr}`);
    const passed = Number((r.stdout.match(/test result: ok\. (\d+) passed/) || [])[1] || '0');
    assert(passed >= 4, `expected >=4 frozen_live_ diagnostic tests, got ${passed}`);
    return { logicalStackDiagnosticTestsPassed: passed, ms: r.ms };
}

function main() {
    const summary = {
        timestamp: new Date().toISOString(),
        host: { platform: process.platform, arch: process.arch, cpus: os.cpus().length },
        checks: {},
    };

    // 1. TOOL-04 Provenance generate + verify
    const provFile = path.join(OUT, 'provenance.json');
    const rGen = run('node', ['scripts/provenance.cjs', 'generate', '--out', provFile, 'target/release/ucell.exe', 'target/release/ucellc.exe', 'target/release/ucell_value_runtime.lib']);
    assert(rGen.status === 0, `provenance generate failed: ${rGen.stderr}`);
    const rVer = run('node', ['scripts/provenance.cjs', 'verify', provFile]);
    assert(rVer.status === 0, `provenance verify failed: ${rVer.stderr}`);
    summary.checks.provenance = { ok: true, file: path.relative(ROOT, provFile) };

    // 2. TOOL-01 Machine-readable diagnostics
    summary.checks.tool01_diagnostics = verifyTool01Diagnostics();

    // 3. TOOL-05 Actor fault diagnostics & logical continuation stack
    summary.checks.tool05_logical_stack = verifyTool05ActorLogicalStack();

    // 4. REL-02/03 Persistent release journal & counter floor
    const rJournal = run('cargo', ['test', '--locked', '--offline', '-p', 'ucell-eval', '--lib', 'release_journal', '--', '--test-threads=1']);
    assert(rJournal.status === 0, `release_journal failed: ${rJournal.stdout}`);
    summary.checks.release_journal = { ok: true, ms: rJournal.ms };

    const outPath = path.join(OUT, 'evidence-summary.json');
    fs.writeFileSync(outPath, JSON.stringify(summary, null, 2) + '\n');
    console.log(JSON.stringify(summary, null, 2));
}

main();
