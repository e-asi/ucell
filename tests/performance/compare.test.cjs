'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { writeCompareArtifacts } = require('./metrics-bridge.cjs');
const { compareRuns } = require('./compare.cjs');
const COMPARE_SCRIPT = path.join(__dirname, 'compare.cjs');

test('run.cjs output directory bridges directly into compare.cjs with regression detection', () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ucell-compare-test-'));
    try {
        const baseDir = path.join(root, 'base');
        const curDir = path.join(root, 'cur');
        fs.mkdirSync(path.join(baseDir, 'four-language'), { recursive: true });
        fs.mkdirSync(path.join(curDir, 'four-language'), { recursive: true });

        fs.writeFileSync(
            path.join(baseDir, 'four-language', 'summary.json'),
            JSON.stringify([
                { language: 'cel', case: 'bitmix', size: 8192, median_us: 100.0, samples: 7, backend: 'cranelift-jit', metered: 'yes' },
            ])
        );
        fs.writeFileSync(
            path.join(curDir, 'four-language', 'summary.json'),
            JSON.stringify([
                { language: 'cel', case: 'bitmix', size: 8192, median_us: 120.0, samples: 7, backend: 'cranelift-jit', metered: 'yes' },
            ])
        );

        writeCompareArtifacts(baseDir, { selected: ['language'], options: { quick: true }, runs: [] });
        writeCompareArtifacts(curDir, { selected: ['language'], options: { quick: true }, runs: [] });

        const cmp = compareRuns(baseDir, curDir, { threshold: 5.0 });
        assert.equal(cmp.summary.regressed, 1);
        assert.equal(cmp.rows[0].key, 'language/cel/bitmix/8192');
        assert.equal(cmp.rows[0].status, 'regressed');

        const cliFail = spawnSync(process.execPath, [
            COMPARE_SCRIPT, baseDir, curDir, '--threshold', '5', '--fail-on-regression',
        ], { encoding: 'utf8' });
        assert.notEqual(cliFail.status, 0, '--fail-on-regression must exit non-zero on regression');

        const cliMissing = spawnSync(process.execPath, [
            COMPARE_SCRIPT, path.join(root, 'missing'), curDir,
        ], { encoding: 'utf8' });
        assert.notEqual(cliMissing.status, 0, 'missing baseline must exit non-zero');
    } finally {
        fs.rmSync(root, { recursive: true, force: true });
    }
});
