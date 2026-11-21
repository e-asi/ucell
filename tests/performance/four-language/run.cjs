'use strict';

const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { Worker } = require('node:worker_threads');
const { micro, processCases, fileFixture, echoPayload, mix } = require('./workloads.cjs');

const root = path.resolve(__dirname, '../../..');
const languages = ['rust', 'erlang', 'ucell', 'cpp'];
const ex = name => name + (process.platform === 'win32' ? '.exe' : '');
const cpp = process.env.CXX || 'clang++';

function run(executable, args, cwd = root, timeout = 180_000) {
    const start = process.hrtime.bigint();
    const child = spawnSync(executable, args.map(String), {
        cwd, encoding: 'utf8', windowsHide: true, timeout, maxBuffer: 32 * 1024 * 1024,
    });
    const ns = Number(process.hrtime.bigint() - start);
    if (child.error || child.status !== 0) {
        throw new Error(`${executable} ${args.join(' ')} failed (${child.error || child.status || child.signal})\n${child.stdout || ''}${child.stderr || ''}`);
    }
    return { stdout: child.stdout.trim(), ns };
}

function options(args) {
    const config = { quick: false, withNative: false, cases: [] };
    while (args.length) {
        const flag = args.shift();
        if (flag === '--quick') config.quick = true;
        else if (flag === '--with-native') config.withNative = true;
        else if (['--case', '--output', '--samples', '--warmup', '--batch', '--seed'].includes(flag)) {
            const value = args.shift();
            if (!value || value.startsWith('--')) throw new Error(`${flag} needs a value`);
            if (flag === '--case') config.cases.push(value);
            else if (flag === '--output') config.output = path.resolve(value);
            else {
                const number = Number(value);
                const maximum = flag === '--seed' ? 60_000 : 100;
                const minimum = flag === '--warmup' ? 0 : 1;
                if (!/^\d+$/.test(value) || !Number.isSafeInteger(number) || number < minimum || number > maximum)
                    throw new Error(`${flag} must be an integer in ${minimum}..${maximum}`);
                config[flag.slice(2)] = number;
            }
        } else throw new Error(`unknown option ${flag}`);
    }
    for (const name of config.cases) {
        if (![...micro, ...processCases].some(workload => workload.name === name)) throw new Error(`unknown case ${name}`);
    }
    const stamp = new Date().toISOString().replace(/[:.]/g, '-');
    config.output ??= path.join(root, 'target', `four-language-${stamp}`);
    config.batch ??= config.quick ? 4 : 16;
    config.warmup ??= config.quick ? 1 : 2;
    config.samples ??= config.quick ? 3 : 7;
    config.seed ??= 37;
    return config;
}

function valueRuntimeLibrary() {
    const candidates = [
        process.env.UCELL_VALUE_RUNTIME_LIBRARY,
        path.join(root, 'target', 'debug', 'ucell_value_runtime.lib'),
        path.join(root, 'target', 'debug', 'ucell_value_audit.lib'),
    ].filter(Boolean);
    const found = candidates.find(file => fs.existsSync(file));
    if (!found) throw new Error('native value runtime library not found; build ucell-value-runtime first');
    return found;
}

function build(output, needsMicro, withNative) {
    console.log('Building Rust, Erlang, ucell and C++ workers');
    const cargo = run('cargo', ['build', '--release', '--locked', '-p', 'ucell', '--message-format=json']);
    const artifacts = cargo.stdout.split(/\r?\n/).map(JSON.parse).filter(x => x.reason === 'compiler-artifact');
    const cli = artifacts.find(x => x.target.name === 'ucell' && x.executable)?.executable;
    if (!cli) throw new Error('Cargo did not report the ucell executable');
    const rust = path.join(output, ex('rust-worker'));
    const ucell = path.join(output, ex('ucell-vm-worker'));
    const native = path.join(output, ex('cpp-worker'));
    const rustFlags = ['--edition=2021', '-O', '-C', 'lto=thin', '-C', 'codegen-units=1'];
    const rustSource = path.join(__dirname, 'worker.rs');
    run('rustc', [...rustFlags, rustSource, '-o', rust]);
    if (needsMicro) {
        const flags = ['--cfg', 'ucell_vm'];
        for (const crate of ['ucell_nested_vm', 'ucellc_mir', 'ucellc_parser', 'ucell_allocator', 'ucellc_llvm']) {
            const files = artifacts.filter(x => x.target.name.replaceAll('-', '_') === crate)
                .flatMap(x => x.filenames).filter(file => file.endsWith('.rlib'));
            if (files.length !== 1) throw new Error(`expected one Release library for ${crate}`);
            flags.push('--extern', `${crate}=${files[0]}`);
            if (crate === 'ucell_nested_vm') flags.push('-L', `dependency=${path.dirname(files[0])}`);
        }
        run('rustc', [...rustFlags, ...flags, rustSource, '-o', ucell]);
    }
    const sockets = process.platform === 'win32' ? '-lws2_32' : '-pthread';
    const cppFlags = ['-O3', '-DNDEBUG', '-std=c++20', '-ffp-contract=off', path.join(__dirname, 'worker.cpp'), sockets];
    run(cpp, [...cppFlags, '-o', native]);
    run('erlc', ['-o', output, path.join(__dirname, 'four_bench.erl')]);
    const workers = { rust, ucell, cpp: native, cli };
    if (needsMicro && withNative) {
        const ir = path.join(output, 'ucell-native.ll');
        workers.ucell_native = path.join(output, ex('ucell-native-worker'));
        run(ucell, ['emit-library-llvm', ir]);
        // Heap and value-codec intrinsics resolve through the native value runtime.
        const emitted = fs.readFileSync(ir, 'utf8');
        const runtime = ['@ucell_heap_codec_v1(', '@ucell_value_codec_v1('].some(name => emitted.includes(name))
            ? valueRuntimeLibrary() : null;
        const link = runtime ? ['-x', 'none', runtime] : [];
        if (runtime && process.platform === 'win32')
            link.push('-fms-runtime-lib=dll', '-lkernel32', '-luserenv', '-lbcrypt', '-lntdll', '-ladvapi32');
        run(cpp, [...cppFlags, '-DUCELL_AOT_BENCH', ir, ...link, '-o', workers.ucell_native]);
    }
    return workers;
}

function invoke(language, args, workers, output, cwd, concurrent = false, timeout) {
    if (language === 'erlang') {
        const schedulers = concurrent ? '4:4' : '1:1';
        return run('erl', ['-noshell', '+S', schedulers, '-pa', output, '-s', 'four_bench', 'main', '-extra', ...args], cwd, timeout);
    }
    return run(workers[language], args, cwd, timeout);
}

function ordered(offset, backends = languages) {
    return backends.map((_, i) => backends[(i + offset) % backends.length]);
}

function echoServer() {
    const state = new Int32Array(new SharedArrayBuffer(4));
    const worker = new Worker(path.join(__dirname, 'echo_server.cjs'), { workerData: { ready: state.buffer, payload: echoPayload } });
    Atomics.wait(state, 0, 0, 5000);
    const port = Atomics.load(state, 0);
    if (port > 0) return { worker, port };
    worker.terminate();
    throw new Error('loopback echo server did not start');
}

function csv(file, rows) {
    const keys = Object.keys(rows[0]);
    const quote = value => `"${String(value ?? '').replaceAll('"', '""')}"`;
    fs.writeFileSync(file, [keys.join(','), ...rows.map(row => keys.map(key => quote(row[key])).join(','))].join('\n') + '\n');
}

function summarize(rows) {
    const grouped = new Map();
    for (const row of rows.filter(row => !row.warmup)) {
        const key = `${row.case}/${row.size}/${row.language}`;
        if (!grouped.has(key)) grouped.set(key, []);
        grouped.get(key).push(row);
    }
    return [...grouped.values()].map(group => {
        const first = group[0];
        const times = group.map(row => row.ns_per_invocation).sort((a, b) => a - b);
        const middle = Math.floor(times.length / 2);
        const median = times.length % 2 ? times[middle] : (times[middle - 1] + times[middle]) / 2;
        return {
            profile: first.profile, case: first.case, size: first.size, unit: first.unit, language: first.language,
            samples: times.length, median_us: median / 1000, min_us: times[0] / 1000, max_us: times.at(-1) / 1000,
            p95_us: times.length < 20 ? null : times[Math.ceil(times.length * 0.95) - 1] / 1000,
            p99_us: times.length < 100 ? null : times[Math.ceil(times.length * 0.99) - 1] / 1000,
            median_ns_per_unit: median / first.size,
            vm_fuel_per_invocation: first.vm_fuel === null ? null : first.vm_fuel / first.invocations,
            vm_peak_logical_bytes: first.vm_peak_logical_bytes === null ? null : Math.max(...group.map(row => row.vm_peak_logical_bytes)),
        };
    });
}

function pivot(summary, withNative) {
    const byWorkload = new Map();
    for (const row of summary) {
        const key = `${row.case}/${row.size}`;
        if (!byWorkload.has(key)) {
            const { profile, case: name, size, unit } = row;
            const comparison = { profile, case: name, size, unit, rust_us: null, erlang_us: null, ucell_us: null, cpp_us: null };
            if (withNative) comparison.ucell_native_us = null;
            byWorkload.set(key, comparison);
        }
        const entry = byWorkload.get(key);
        entry[`${row.language}_us`] = Number(row.median_us.toFixed(3));
    }
    return [...byWorkload.values()];
}

function main() {
    const config = options(process.argv.slice(2));
    const selected = workload => config.cases.length === 0 || config.cases.includes(workload.name);
    const kernels = micro.filter(selected);
    const processes = processCases.filter(selected);
    fs.mkdirSync(path.dirname(config.output), { recursive: true });
    fs.mkdirSync(config.output);
    const workers = build(config.output, kernels.length !== 0, config.withNative);
    const kernelBackends = workers.ucell_native ? [...languages, 'ucell_native'] : languages;
    const rows = [];
    let offset = 0;
    function add(profile, workload, size, language, sample, invocations, elapsed, digest, fuel = null, peak = null) {
        if (!Number.isSafeInteger(elapsed) || elapsed <= 0) throw new Error(`invalid duration for ${language}/${workload.name}`);
        rows.push({ profile, case: workload.name, size, unit: workload.unit, language, sample,
            warmup: sample < config.warmup, invocations, elapsed_ns: elapsed, ns_per_invocation: elapsed / invocations,
            digest, vm_fuel: fuel, vm_peak_logical_bytes: peak });
    }

    for (const workload of kernels) {
        for (const size of config.quick ? workload.sizes.slice(0, 1) : workload.sizes) {
            let expected = 0;
            const seed = config.seed;
            for (let i = 0; i < config.batch; i++) expected = mix(expected, workload.oracle(size, seed + i % 23));
            for (const language of ordered(offset++, kernelBackends)) {
                const args = ['micro', workload.name, size, seed, config.batch, config.warmup, config.samples];
                const timeout = Math.max(180_000, (config.warmup + config.samples) * config.batch * 250);
                const lines = invoke(language, args, workers, config.output, root, false, timeout).stdout.split(/\r?\n/);
                if (lines.length !== config.warmup + config.samples) throw new Error(`wrong sample count for ${language}/${workload.name}/${size}`);
                for (const [sample, line] of lines.entries()) {
                    if (!/^\d+,\d+,\d+,\d+,\d+$/.test(line)) throw new Error(`malformed ${language} row: ${line}`);
                    const [trial, elapsed, digest, fuel, peak] = line.split(',').map(Number);
                    if (trial !== sample || digest !== expected) throw new Error(`${language}/${workload.name}/${size} sample ${sample}: expected digest ${expected}, got ${digest}`);
                    add('kernel', workload, size, language, sample, config.batch, elapsed, digest,
                        language === 'ucell' ? fuel : null, language === 'ucell' ? peak : null);
                }
            }
            console.log(`Verified ${workload.name}/${size} on all ${kernelBackends.length} backends`);
        }
    }

    const fixture = fileFixture();
    const ioDir = path.join(config.output, 'files');
    const outputFile = path.join(ioDir, 'output.bin');
    if (processes.some(workload => workload.name === 'file_pipeline')) {
        fs.mkdirSync(ioDir);
        fixture.inputs.forEach((bytes, index) => fs.writeFileSync(path.join(ioDir, `input-${index}.bin`), bytes));
    }
    const echo = processes.some(workload => workload.name === 'tcp_echo') ? echoServer() : null;
    try {
        for (const workload of processes) {
            const files = workload.name === 'file_pipeline';
            const network = workload.name === 'tcp_echo';
            for (let sample = 0; sample < config.warmup + config.samples; sample++) {
                for (const language of ordered(offset++)) {
                    if (files && fs.existsSync(outputFile)) fs.unlinkSync(outputFile);
                    let result, digest, fuel = null, peak = null;
                    if (language === 'ucell') {
                        const args = ['run', path.join(__dirname, `${workload.name}.cer`), '--json', '--timeout-ms', '15000'];
                        if (files) args.push('--allow-io', '--io-root', ioDir);
                        if (network) args.push('--allow-io', '--actor', 'Client', '--handler', 'Run', '--arg', JSON.stringify(`127.0.0.1:${echo.port}`));
                        result = run(workers.cli, args);
                        const reply = JSON.parse(result.stdout);
                        if (!reply.ok || reply.stdout) throw new Error(`ucell ${workload.name}: ${result.stdout}`);
                        const value = reply.result?.value;
                        const payload = value?.variant === 'Ok' ? value.value : value;
                        if (typeof payload !== 'string' || !/^\d+$/.test(payload)) throw new Error(`invalid ucell result: ${result.stdout}`);
                        digest = Number(payload);
                        fuel = reply.stats?.fuelUsed ?? null;
                        peak = reply.stats?.peakLogicalMemoryBytes ?? null;
                    } else {
                        const args = network ? [workload.name, echo.port] : [workload.name];
                        result = invoke(language, args, workers, config.output, files ? ioDir : root, workload.name === 'worker_fanout');
                        if (!/^\d+$/.test(result.stdout)) throw new Error(`invalid ${language} result: ${result.stdout}`);
                        digest = Number(result.stdout);
                    }
                    if (digest !== workload.expected) throw new Error(`${language}/${workload.name}: expected ${workload.expected}, got ${digest}`);
                    if (files && !fs.readFileSync(outputFile).equals(fixture.output)) throw new Error(`${language} produced an incorrect file`);
                    add('process', workload, workload.size, language, sample, 1, result.ns, digest, fuel, peak);
                }
            }
            console.log(`Verified ${workload.name} in all four languages`);
        }
    } finally {
        echo?.worker.terminate();
    }

    csv(path.join(config.output, 'samples.csv'), rows);
    const summary = summarize(rows);
    csv(path.join(config.output, 'summary.csv'), summary);
    csv(path.join(config.output, 'comparison.csv'), pivot(summary, Boolean(workers.ucell_native)));
    const sha = bytes => createHash('sha256').update(bytes).digest('hex');
    const sources = fs.readdirSync(__dirname).filter(name => /\.(cer|cjs|cpp|erl|rs)$/.test(name));
    const metadata = {
        timestamp_utc: new Date().toISOString(), host: { os: os.version(), arch: os.arch(), cpu: os.cpus()[0]?.model, logical_cpus: os.cpus().length },
        config, versions: {
            node: process.version, rust: run('rustc', ['--version']).stdout,
            cxx: run(cpp, ['--version']).stdout.split(/\r?\n/)[0],
            erlang: run('erl', ['-noshell', '+S', '1:1', '-eval', 'io:format("OTP ~s / ERTS ~s / ~p~n", [erlang:system_info(otp_release),erlang:system_info(version),erlang:system_info(emu_flavor)]),halt().']).stdout,
        },
        source_sha256: Object.fromEntries(sources.map(name => [name, sha(fs.readFileSync(path.join(__dirname, name)))])),
        executable_sha256: Object.fromEntries(Object.entries(workers).filter(([, file]) => fs.existsSync(file)).map(([name, file]) => [name, sha(fs.readFileSync(file))])),
        expected_pipeline_sha256: sha(fixture.output),
    };
    fs.writeFileSync(path.join(config.output, 'environment.json'), JSON.stringify(metadata, null, 2) + '\n');
    console.log(`Saved ${rows.length} verified samples to ${config.output}`);
}

try { main(); } catch (error) { console.error(error.message); process.exitCode = 1; }
