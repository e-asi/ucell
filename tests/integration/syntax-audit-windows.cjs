'use strict';

// From the repository root, run: node tests/integration/syntax-audit-windows.cjs
const { execFile, execFileSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const probes = require('./syntax-audit-probes.json');

const root = path.resolve(__dirname, '../..');
const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'], {
    cwd: root, encoding: 'utf8',
}));
execFileSync('cargo', ['build', '--release', '--locked', '-p', 'ucell', '-p', 'ucellc', '--bins'], {
    cwd: root, stdio: 'inherit',
});
const bin = path.join(metadata.target_directory, 'release');
const out = path.join(metadata.target_directory, 'syntax-audit', 'latest');
const compiler = path.join(bin, 'ucellc.exe');
const runtime = path.join(bin, 'ucell.exe');
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(path.join(out, 'audit-input.txt'), '0123456789'.repeat(4) + '42');

function invoke(executable, args, input) {
    return new Promise((resolve, reject) => {
        const proc = execFile(executable, args, {
            cwd: root, encoding: 'utf8', timeout: 30_000, windowsHide: true,
        }, (error, stdout, stderr) => {
            if (error && (error.killed || typeof error.code !== 'number')) {
                reject(error);
                return;
            }
            resolve({ status: error ? error.code ?? null : 0, signal: error?.signal ?? null, stdout, stderr });
        });
        proc.stdin.on('error', (error) => { if (error.code !== 'EPIPE') reject(error); });
        proc.stdin.end(input);
    });
}

function json(result) {
    return result.stdout.split(/\r?\n/).filter(Boolean).map((line) => JSON.parse(line));
}

function diagnostic(result) {
    return result.stderr.trim().split(/\r?\n/).find((line) => !line.startsWith('warning:')) || result.stdout.trim();
}

function inputForShell(source) {
    const imports = [];
    const declarations = source.replace(/^\s*module [\w.]+;\s*/m, '')
        .replace(/^\s*import ([\w.]+);\s*/gm, (_, name) => {
            imports.push('load(' + JSON.stringify(name) + ').');
            return '';
        });
    return [...imports, 'begin', declarations.trim(), 'end.', 'main().', 'quit().', ''].join('\n');
}

function expectedExit(result) {
    if (result?.type === 'void') return 0;
    if (result?.type === 'bool') return Number(result.value);
    if (/^[iu](?:8|16|32|64|128)$/.test(result?.type ?? '')) {
        return Number(BigInt.asUintN(32, BigInt(result.value)));
    }
    return null;
}

function comparison(vm, shell, native) {
    return {
        shell: vm?.ok && shell?.ok
            ? JSON.stringify(vm.result) === JSON.stringify(shell.result) && vm.stdout === shell.stdout
            : null,
        nativeExit: vm?.ok && native && expectedExit(vm.result) !== null
            ? expectedExit(vm.result) === native.status
            : null,
        nativeOutput: vm?.ok && native ? vm.stdout === native.stdout : null,
        nativeOutputLF: vm?.ok && native
            ? vm.stdout.replaceAll('\r\n', '\n') === native.stdout.replaceAll('\r\n', '\n')
            : null,
    };
}

async function auditProbe(probe) {
    const file = path.join(out, 'probe-' + probe.id + '.cer');
    const executable = path.join(out, 'probe-' + probe.id + '.exe');
    let shellInput;
    const flags = probe.flags ?? [];
    const shellArgs = ['shell', '--json', ...flags];
    let args, checkArgs, buildArgs;
    if (probe.project) {
        const project = probe.project.root ? path.join(root, probe.project.root) : path.join(out, 'project-' + probe.id);
        for (const [name, source] of Object.entries(probe.project.files ?? {})) {
            const target = path.join(project, name);
            fs.mkdirSync(path.dirname(target), { recursive: true });
            fs.writeFileSync(target, source.trimEnd() + '\n');
        }
        const entry = probe.project.entry;
        args = ['run-project', project, entry, '--json'];
        checkArgs = ['check-project', project, entry];
        buildArgs = ['build-project', project, entry, executable];
        shellArgs.push('--module-root', project);
        shellInput = 'load(' + JSON.stringify(entry) + ').\n' + entry + '.main().\nquit().\n';
    } else {
        const source = probe.file ? fs.readFileSync(path.join(root, probe.file), 'utf8') : probe.source;
        fs.writeFileSync(file, source.trimEnd() + '\n');
        shellInput = probe.shell || inputForShell(source);
        const io = probe.io ? ['--allow-io', '--io-root', out] : [];
        args = ['run', file, '--json', ...flags, ...io];
        checkArgs = ['check', file];
        buildArgs = ['build', file, executable];
    }
    fs.writeFileSync(path.join(out, 'shell-' + probe.id + '.txt'), shellInput);
    const [checked, ran, submitted, compilerCheck, build] = await Promise.all([
        invoke(runtime, [...args, '--check']),
        invoke(runtime, args),
        invoke(runtime, shellArgs, shellInput),
        invoke(compiler, checkArgs),
        invoke(compiler, buildArgs),
    ]);
    const shellRecords = json(submitted).filter((record) => record.requestId);
    const shell = shellRecords.find((record) => !record.ok) ?? shellRecords.at(-1);
    const vm = json(ran)[0];
    const native = build.status === 0 ? await invoke(executable, []) : null;
    const check = json(checked)[0];
    if (!check || !vm || !shell) {
        throw new Error(`Probe ${probe.id} did not return a JSON record on every managed entry point`);
    }
    return {
        ...probe, managedCheck: check, vm, shell, shellRecords,
        compilerCheck: { ok: compilerCheck.status === 0, diagnostic: diagnostic(compilerCheck) },
        nativeBuild: { ok: build.status === 0, diagnostic: diagnostic(build) },
        native, parity: comparison(vm, shell, native),
    };
}

async function mapConcurrent(values, limit, callback) {
    const results = [];
    let index = 0;
    async function worker() {
        while (index < values.length) {
            const next = index++;
            results[next] = await callback(values[next]);
        }
    }
    await Promise.all(Array.from({ length: limit }, worker));
    return results;
}

async function main() {
    const results = await mapConcurrent(probes, 4, auditProbe);
    const files = execFileSync('rg', ['--files', 'examples', '-g', '*.cer'], { cwd: root, encoding: 'utf8' })
        .trim().split(/\r?\n/).sort().filter((file) =>
            /^[ \t]*(?:pub[ \t]+)?(?:async[ \t]+)?(?:fn[ \t]+)?main[ \t]*\(/m.test(fs.readFileSync(path.join(root, file), 'utf8'))
        );
    const examples = await mapConcurrent(files, 8, async (file) => {
        const [check, managed] = await Promise.all([
            invoke(compiler, ['check', file]), invoke(runtime, ['run', file, '--check', '--json']),
        ]);
        return { file, compiler: { ok: check.status === 0, diagnostic: diagnostic(check) }, managed: json(managed)[0] };
    });
    const sha = (file) => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
    const report = {
        timestamp: new Date().toISOString(),
        toolchain: {
            rust: execFileSync('rustc', ['--version'], { cwd: root, encoding: 'utf8' }).trim(),
            clang: execFileSync(process.env.UCELL_CLANG || 'clang', ['--version'], { cwd: root, encoding: 'utf8' }).split(/\r?\n/)[0],
            runtimeSha256: sha(runtime), compilerSha256: sha(compiler),
        },
        probes: results, examples,
    };
    const reportPath = path.join(out, 'results.json');
    fs.writeFileSync(reportPath, JSON.stringify(report, null, 2) + '\n');
    const totals = Object.fromEntries(['managedCheck', 'vm', 'shell', 'compilerCheck', 'nativeBuild']
        .map((key) => [key, results.filter((probe) => probe[key]?.ok).length]));
    console.log(JSON.stringify({ probes: results.length, ...totals,
        corpus: examples.length, corpusCompiler: examples.filter((example) => example.compiler.ok).length,
        corpusManaged: examples.filter((example) => example.managed?.ok).length, reportPath }));
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
