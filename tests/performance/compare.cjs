'use strict';

const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '../..');

function resolveRunDir(input) {
    if (!input) throw new Error('Missing run directory path');
    if (input === 'latest') {
        const latestFile = path.join(ROOT, 'target', 'perf-runs', 'latest.json');
        if (!fs.existsSync(latestFile)) {
            throw new Error(`No latest run pointer found at ${latestFile}`);
        }
        const info = JSON.parse(fs.readFileSync(latestFile, 'utf8'));
        return path.resolve(info.run_dir);
    }
    return path.resolve(input);
}

function loadRun(dir) {
    const resolved = resolveRunDir(dir);
    const metricsPath = path.join(resolved, 'metrics.json');
    if (!fs.existsSync(metricsPath)) {
        throw new Error(`metrics.json not found in ${resolved}`);
    }
    const metaPath = path.join(resolved, 'metadata.json');
    const metrics = JSON.parse(fs.readFileSync(metricsPath, 'utf8'));
    const metadata = fs.existsSync(metaPath)
        ? JSON.parse(fs.readFileSync(metaPath, 'utf8'))
        : { run_dir: resolved };
    return { dir: resolved, metadata, metrics };
}

function formatNumber(value, unit) {
    if (value === null || value === undefined || Number.isNaN(value)) return '—';
    const abs = Math.abs(value);
    if (unit === 'msgs/s' || unit === 'ops/s' || unit === 'spawns/s') {
        if (abs >= 1_000_000) return `${(value / 1_000_000).toFixed(2)}M`;
        if (abs >= 10_000) return `${Math.round(value).toLocaleString('en-US')}`;
        return value.toFixed(1);
    }
    if (abs >= 1000) return value.toLocaleString('en-US', { maximumFractionDigits: 1 });
    if (abs >= 10) return value.toFixed(2);
    return value.toFixed(3);
}

function formatPct(pct) {
    if (pct === null || pct === undefined || Number.isNaN(pct)) return '—';
    const sign = pct > 0 ? '+' : '';
    return `${sign}${pct.toFixed(1)}%`;
}

function formatRatio(ratio) {
    if (ratio === null || ratio === undefined || !Number.isFinite(ratio)) return '—';
    return `${ratio.toFixed(2)}x`;
}

function compareRuns(baseDirInput, curDirInput, opts = {}) {
    const threshold = Number.isFinite(opts.threshold) ? opts.threshold : 5.0;
    const base = loadRun(baseDirInput);
    const cur = loadRun(curDirInput);

    const allKeys = [...new Set([...Object.keys(base.metrics), ...Object.keys(cur.metrics)])];
    const rows = [];
    const summary = {
        improved: 0,
        regressed: 0,
        flat: 0,
        added: 0,
        removed: 0,
        total: allKeys.length,
        baseline_count: Object.keys(base.metrics).length,
        current_count: Object.keys(cur.metrics).length,
    };

    for (const key of allKeys) {
        const b = base.metrics[key] || null;
        const c = cur.metrics[key] || null;
        const meta = c || b;
        const higherIsBetter = Boolean(meta.higher_is_better);
        const unit = meta.unit || '';
        const suite = meta.suite || 'other';
        const label = meta.label || key;

        let deltaPct = null;
        let ratio = null;
        let status = 'flat';

        if (!b && c) {
            status = 'added';
            summary.added += 1;
        } else if (b && !c) {
            status = 'removed';
            summary.removed += 1;
        } else if (typeof b.value === 'number' && typeof c.value === 'number') {
            if (b.value !== 0) {
                deltaPct = ((c.value - b.value) / Math.abs(b.value)) * 100;
                ratio = c.value / b.value;
            } else if (c.value === 0) {
                deltaPct = 0;
                ratio = 1;
            }
            if (deltaPct === null || Math.abs(deltaPct) < threshold) {
                status = 'flat';
                summary.flat += 1;
            } else {
                const better = higherIsBetter ? deltaPct > 0 : deltaPct < 0;
                status = better ? 'improved' : 'regressed';
                summary[status] += 1;
            }
        } else {
            summary.flat += 1;
        }

        rows.push({
            key,
            suite,
            label,
            unit,
            higher_is_better: higherIsBetter,
            baseline: b ? b.value : null,
            current: c ? c.value : null,
            delta_pct: deltaPct !== null ? Number(deltaPct.toFixed(2)) : null,
            ratio: ratio !== null && Number.isFinite(ratio) ? Number(ratio.toFixed(4)) : null,
            status,
        });
    }

    return {
        threshold_pct: threshold,
        baseline: {
            dir: base.dir,
            timestamp: base.metadata.timestamp_utc || null,
            git_sha: base.metadata.git?.sha_short || null,
            git_branch: base.metadata.git?.branch || null,
            tag: base.metadata.tag || null,
            quick: base.metadata.options?.quick ?? null,
        },
        current: {
            dir: cur.dir,
            timestamp: cur.metadata.timestamp_utc || null,
            git_sha: cur.metadata.git?.sha_short || null,
            git_branch: cur.metadata.git?.branch || null,
            tag: cur.metadata.tag || null,
            quick: cur.metadata.options?.quick ?? null,
        },
        summary,
        rows,
    };
}

function statusBadge(status) {
    switch (status) {
        case 'improved': return '✅ 提升';
        case 'regressed': return '⚠️ 回退';
        case 'added': return '🆕 新增';
        case 'removed': return '🗑️ 移除';
        default: return '— 持平';
    }
}

function formatComparisonMarkdown(result) {
    const lines = [];
    lines.push('# 性能版本对比报告');
    lines.push('');
    lines.push('| 项 | 基线 (Baseline) | 当前 (Current) |');
    lines.push('| --- | --- | --- |');
    lines.push(`| 目录 | \`${result.baseline.dir}\` | \`${result.current.dir}\` |`);
    lines.push(`| 时间 (UTC) | ${result.baseline.timestamp || '—'} | ${result.current.timestamp || '—'} |`);
    lines.push(`| Git | \`${result.baseline.git_sha || '—'}\` (${result.baseline.git_branch || '—'}) | \`${result.current.git_sha || '—'}\` (${result.current.git_branch || '—'}) |`);
    if (result.baseline.tag || result.current.tag) {
        lines.push(`| 标签 | ${result.baseline.tag || '—'} | ${result.current.tag || '—'} |`);
    }
    lines.push('');
    lines.push(
        `> 判定阈值：**±${result.threshold_pct}%** ｜ ` +
        `提升 **${result.summary.improved}** ｜ 回退 **${result.summary.regressed}** ｜ ` +
        `持平 **${result.summary.flat}** ｜ 新增 **${result.summary.added}** ｜ 移除 **${result.summary.removed}**`
    );
    lines.push('');

    const suites = [...new Set(result.rows.map(r => r.suite))];
    for (const suite of suites) {
        const suiteRows = result.rows.filter(r => r.suite === suite);
        lines.push(`## ${suite}`);
        lines.push('');
        lines.push('| 指标 | 方向 | 单位 | 基线 | 当前 | 变化 | 倍率 | 判定 |');
        lines.push('| --- | :---: | --- | ---: | ---: | ---: | ---: | :---: |');
        for (const row of suiteRows) {
            const dirIcon = row.higher_is_better ? '↑ 越高越好' : '↓ 越低越好';
            lines.push(
                `| ${row.label} | ${dirIcon} | ${row.unit || '—'} | ` +
                `${formatNumber(row.baseline, row.unit)} | ${formatNumber(row.current, row.unit)} | ` +
                `${formatPct(row.delta_pct)} | ${formatRatio(row.ratio)} | ${statusBadge(row.status)} |`
            );
        }
        lines.push('');
    }

    return lines.join('\n');
}

function parseCli(argv) {
    const positional = [];
    const opts = { threshold: 5.0, out: null, jsonOut: null, failOnRegression: false };
    for (let i = 0; i < argv.length; i++) {
        const arg = argv[i];
        if (arg === '--threshold') {
            opts.threshold = Number(argv[++i]);
        } else if (arg === '--out') {
            opts.out = path.resolve(argv[++i]);
        } else if (arg === '--json-out') {
            opts.jsonOut = path.resolve(argv[++i]);
        } else if (arg === '--fail-on-regression') {
            opts.failOnRegression = true;
        } else if (arg === '--help' || arg === '-h') {
            console.log('Usage: node tests/performance/compare.cjs <baseline-dir> <current-dir|latest> [--threshold 5] [--out file.md] [--json-out file.json]');
            process.exit(0);
        } else if (arg.startsWith('--')) {
            throw new Error(`Unknown option: ${arg}`);
        } else {
            positional.push(arg);
        }
    }
    if (positional.length !== 2) {
        throw new Error('Expected 2 arguments: <baseline-dir> <current-dir|latest>');
    }
    return { baseDir: positional[0], curDir: positional[1], opts };
}

if (require.main === module) {
    try {
        const { baseDir, curDir, opts } = parseCli(process.argv.slice(2));
        const result = compareRuns(baseDir, curDir, opts);
        const markdown = formatComparisonMarkdown(result);
        console.log(markdown);
        if (opts.out) {
            fs.mkdirSync(path.dirname(opts.out), { recursive: true });
            fs.writeFileSync(opts.out, markdown + '\n', 'utf8');
        }
        if (opts.jsonOut) {
            fs.mkdirSync(path.dirname(opts.jsonOut), { recursive: true });
            fs.writeFileSync(opts.jsonOut, JSON.stringify(result, null, 2) + '\n', 'utf8');
        }
        if (opts.failOnRegression) {
            if (result.summary.current_count === 0) {
                console.error('compare.cjs: current run contains 0 metrics; refusing to pass regression gate');
                process.exit(1);
            }
            const matched = result.summary.improved + result.summary.regressed + result.summary.flat;
            if (result.summary.baseline_count > 0 && matched === 0) {
                console.error('compare.cjs: 0 baseline metrics matched in current run; refusing to pass regression gate');
                process.exit(1);
            }
            if (result.summary.regressed > 0) {
                console.error(`compare.cjs: ${result.summary.regressed} metric(s) regressed beyond ${result.threshold_pct}%`);
                process.exit(1);
            }
        }
    } catch (err) {
        console.error(`compare.cjs error: ${err.message}`);
        process.exit(1);
    }
}

module.exports = { compareRuns, formatComparisonMarkdown, formatNumber, resolveRunDir };
