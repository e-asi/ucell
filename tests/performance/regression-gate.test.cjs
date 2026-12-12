'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const path = require('node:path');

const gate = require('./regression-gate.cjs');
const GATE_SCRIPT = path.join(__dirname, 'regression-gate.cjs');

function baseCfg(overrides = {}) {
    return {
        mode: 'worker',
        before: __filename,
        after: __filename,
        cases: ['bitmix:8192:micro-mir'],
        expectedBackend: null,
        aaRounds: 2,
        abRounds: 2,
        batch: 8,
        warmup: 1,
        samplesPerRound: 2,
        seed: 37,
        minRegressionPct: 3.0,
        maxFuelRegressionPct: 0.0,
        maxMemRegressionPct: 5.0,
        maxRssRegressionPct: 15.0,
        rssAbsFloorBytes: 4 * 1024 * 1024,
        injectRegressionPct: 0.0,
        ...overrides,
    };
}

function makeSamples(count, overrides = {}) {
    return Array.from({ length: count }, () => ({
        us: 100.0,
        digest: 'deadbeef',
        fuel: 500,
        peakLogicalBytes: 4096,
        backend: 'cranelift-jit',
        metered: 'yes',
        rssBytes: 10 * 1024 * 1024,
        ...overrides,
    }));
}

test('CLI output digest detects actual return value and diagnostic changes', () => {
    const cfg = baseCfg({ mode: 'cli' });
    const ok42 = gate.parseCliOutput(
        JSON.stringify({
            ok: true,
            exitCode: 0,
            result: { type: 'i64', value: 42 },
            resultType: 'i64',
            stdout: '',
            diagnostics: [],
            stats: { fuelUsed: 120, steps: 10, peakLogicalMemoryBytes: 512, backend: 'cranelift-jit', metered: true },
        }),
        2_000_000,
        cfg,
        false
    );
    const ok43 = gate.parseCliOutput(
        JSON.stringify({
            ok: true,
            exitCode: 0,
            result: { type: 'i64', value: 43 },
            resultType: 'i64',
            stdout: '',
            diagnostics: [],
            stats: { fuelUsed: 120, steps: 10, peakLogicalMemoryBytes: 512, backend: 'cranelift-jit', metered: true },
        }),
        2_000_000,
        cfg,
        true
    );
    assert.notEqual(ok42[0].digest, ok43[0].digest, 'different result.value must produce different digest');
    assert.equal(ok42[0].backend, 'cranelift-jit');
    assert.equal(ok42[0].metered, 'yes');

    const verdict = gate.evaluateCaseSamples({
        caseId: 'cli-case',
        expectedBackend: 'cranelift-jit',
        aaLeftSamples: [ok42[0], ok42[0]],
        aaRightSamples: [ok42[0], ok42[0]],
        beforeSamples: [ok42[0], ok42[0]],
        afterSamples: [ok43[0], ok43[0]],
        expectedAaSamplesPerSide: 2,
        expectedAbSamplesPerSide: 2,
        cfg,
    });
    assert.equal(verdict.pass, false);
    assert.match(verdict.summary.reasons, /ORACLE_MISMATCH/);
});

test('wrong backend and backend drift fail gate with BACKEND_MISMATCH', () => {
    const cfg = baseCfg();
    const drift = gate.evaluateCaseSamples({
        caseId: 'bitmix/8192/micro',
        expectedBackend: gate.expectedBackendForEngine('micro'),
        aaLeftSamples: makeSamples(4),
        aaRightSamples: makeSamples(4),
        beforeSamples: makeSamples(4, { backend: 'cranelift-jit' }),
        afterSamples: makeSamples(4, { backend: 'mir' }),
        expectedAaSamplesPerSide: 4,
        expectedAbSamplesPerSide: 4,
        cfg,
    });
    assert.equal(drift.pass, false);
    assert.match(drift.summary.reasons, /BACKEND_MISMATCH/);

    const wrongBoth = gate.evaluateCaseSamples({
        caseId: 'bitmix/8192/micro',
        expectedBackend: gate.expectedBackendForEngine('micro'),
        aaLeftSamples: makeSamples(4, { backend: 'mir' }),
        aaRightSamples: makeSamples(4, { backend: 'mir' }),
        beforeSamples: makeSamples(4, { backend: 'mir' }),
        afterSamples: makeSamples(4, { backend: 'mir' }),
        expectedAaSamplesPerSide: 4,
        expectedAbSamplesPerSide: 4,
        cfg,
    });
    assert.equal(wrongBoth.pass, false);
    assert.match(wrongBoth.summary.reasons, /BACKEND_MISMATCH\(expected=cranelift-jit/);
});

test('missing samples fail gate with MISSING_SAMPLES', () => {
    const cfg = baseCfg();
    const res = gate.evaluateCaseSamples({
        caseId: 'bitmix/8192/micro',
        expectedBackend: 'cranelift-jit',
        aaLeftSamples: makeSamples(4),
        aaRightSamples: makeSamples(4),
        beforeSamples: makeSamples(4),
        afterSamples: makeSamples(2),
        expectedAaSamplesPerSide: 4,
        expectedAbSamplesPerSide: 4,
        cfg,
    });
    assert.equal(res.pass, false);
    assert.match(res.summary.reasons, /MISSING_SAMPLES/);
});

test('invalid, NaN, zero, or negative numeric values fail gate with INVALID_NUMERIC', () => {
    const cfg = baseCfg();
    const zeroUs = gate.evaluateCaseSamples({
        caseId: 'bitmix/8192/micro',
        expectedBackend: 'cranelift-jit',
        aaLeftSamples: makeSamples(4, { us: 0 }),
        aaRightSamples: makeSamples(4, { us: 0 }),
        beforeSamples: makeSamples(4, { us: 0 }),
        afterSamples: makeSamples(4, { us: 0 }),
        expectedAaSamplesPerSide: 4,
        expectedAbSamplesPerSide: 4,
        cfg,
    });
    assert.equal(zeroUs.pass, false);
    assert.match(zeroUs.summary.reasons, /INVALID_NUMERIC/);

    const nanFuel = gate.evaluateCaseSamples({
        caseId: 'bitmix/8192/micro',
        expectedBackend: 'cranelift-jit',
        aaLeftSamples: makeSamples(4),
        aaRightSamples: makeSamples(4),
        beforeSamples: makeSamples(4),
        afterSamples: makeSamples(4, { fuel: Number.NaN }),
        expectedAaSamplesPerSide: 4,
        expectedAbSamplesPerSide: 4,
        cfg,
    });
    assert.equal(nanFuel.pass, false);
    assert.match(nanFuel.summary.reasons, /INVALID_NUMERIC/);
});

test('zero cases and missing baseline exit non-zero with clear error', () => {
    const zeroCases = spawnSync(process.execPath, [
        GATE_SCRIPT, '--mode', 'cli', '--before', __filename, '--after', __filename,
    ], { encoding: 'utf8' });
    assert.notEqual(zeroCases.status, 0);
    assert.match(zeroCases.stderr, /ZERO_CASES/);

    const missingBaseline = spawnSync(process.execPath, [
        GATE_SCRIPT, '--mode', 'worker', '--before', '/nonexistent/before-bin', '--after', __filename,
    ], { encoding: 'utf8' });
    assert.notEqual(missingBaseline.status, 0);
    assert.match(missingBaseline.stderr, /MISSING_BASELINE/);
});

test('clean identical samples pass and injected latency regression fails', () => {
    const cfg = baseCfg();
    const passRes = gate.evaluateCaseSamples({
        caseId: 'bitmix/8192/micro',
        expectedBackend: 'cranelift-jit',
        aaLeftSamples: makeSamples(4),
        aaRightSamples: makeSamples(4),
        beforeSamples: makeSamples(4),
        afterSamples: makeSamples(4),
        expectedAaSamplesPerSide: 4,
        expectedAbSamplesPerSide: 4,
        cfg,
    });
    assert.equal(passRes.pass, true);
    assert.equal(passRes.summary.verdict, 'PASS');

    const regRes = gate.evaluateCaseSamples({
        caseId: 'bitmix/8192/micro',
        expectedBackend: 'cranelift-jit',
        aaLeftSamples: makeSamples(4),
        aaRightSamples: makeSamples(4),
        beforeSamples: makeSamples(4, { us: 100 }),
        afterSamples: makeSamples(4, { us: 115 }),
        expectedAaSamplesPerSide: 4,
        expectedAbSamplesPerSide: 4,
        cfg,
    });
    assert.equal(regRes.pass, false);
    assert.match(regRes.summary.reasons, /LATENCY_REGRESSED/);
});
