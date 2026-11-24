'use strict';

const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');

function sha256File(filePath) {
    return createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
}

function sha256Text(text) {
    return createHash('sha256').update(text, 'utf8').digest('hex');
}

function toolVersion(cmd, args) {
    const res = spawnSync(cmd, args, { cwd: ROOT, encoding: 'utf8', windowsHide: true });
    if (res.error || res.status !== 0) return 'unavailable';
    return (res.stdout || res.stderr || '').trim().split(/\r?\n/)[0];
}

function generate(outFile, artifactArgs) {
    if (!artifactArgs.length) throw new Error('generate requires at least one artifact path');
    const gitCommit = toolVersion('git', ['rev-parse', 'HEAD']);
    const gitStatus = spawnSync('git', ['status', '--porcelain'], { cwd: ROOT, encoding: 'utf8', windowsHide: true });
    const gitDirty = Boolean((gitStatus.stdout || '').trim().length);
    const cargoLockPath = path.join(ROOT, 'Cargo.lock');
    const cargoLockSha256 = fs.existsSync(cargoLockPath) ? sha256File(cargoLockPath) : null;

    const artifacts = artifactArgs.map(raw => {
        const abs = path.resolve(ROOT, raw);
        if (!fs.existsSync(abs) || !fs.statSync(abs).isFile()) {
            throw new Error(`artifact not found: ${abs}`);
        }
        return {
            path: path.relative(ROOT, abs).split(path.sep).join('/'),
            bytes: fs.statSync(abs).size,
            sha256: sha256File(abs),
        };
    });

    const body = {
        schemaVersion: 'ucell-provenance-v1',
        generatedAt: new Date().toISOString(),
        source: {
            gitCommit,
            gitDirty,
            cargoLockSha256,
        },
        toolchain: {
            rustc: toolVersion('rustc', ['--version']),
            cargo: toolVersion('cargo', ['--version']),
            clang: toolVersion(process.env.UCELL_CLANG || 'clang', ['--version']),
        },
        host: {
            platform: process.platform,
            arch: process.arch,
            osRelease: os.release(),
        },
        artifacts,
    };
    const manifestDigest = sha256Text(JSON.stringify(body));
    const manifest = { ...body, manifestDigest };
    fs.mkdirSync(path.dirname(outFile), { recursive: true });
    fs.writeFileSync(outFile, JSON.stringify(manifest, null, 2) + '\n');
    console.log(`Wrote provenance manifest: ${outFile} (${artifacts.length} artifacts, digest=${manifestDigest.slice(0, 16)})`);
}

function verify(manifestFile) {
    const raw = JSON.parse(fs.readFileSync(manifestFile, 'utf8'));
    const { manifestDigest, ...body } = raw;
    if (body.schemaVersion !== 'ucell-provenance-v1') {
        throw new Error(`unsupported provenance schema: ${body.schemaVersion}`);
    }
    const expectedDigest = sha256Text(JSON.stringify(body));
    if (manifestDigest !== expectedDigest) {
        throw new Error(`manifest digest mismatch: expected ${expectedDigest}, got ${manifestDigest}`);
    }
    const cargoLockPath = path.join(ROOT, 'Cargo.lock');
    if (body.source.cargoLockSha256 && fs.existsSync(cargoLockPath)) {
        const actualLock = sha256File(cargoLockPath);
        if (actualLock !== body.source.cargoLockSha256) {
            throw new Error(`Cargo.lock sha256 mismatch: expected ${body.source.cargoLockSha256}, got ${actualLock}`);
        }
    }
    for (const art of body.artifacts) {
        const abs = path.resolve(ROOT, art.path);
        if (!fs.existsSync(abs)) throw new Error(`missing artifact: ${art.path}`);
        const stat = fs.statSync(abs);
        if (stat.size !== art.bytes) throw new Error(`size mismatch for ${art.path}: expected ${art.bytes}, got ${stat.size}`);
        const actual = sha256File(abs);
        if (actual !== art.sha256) throw new Error(`sha256 mismatch for ${art.path}: expected ${art.sha256}, got ${actual}`);
    }
    console.log(`Provenance verified OK: ${manifestFile} (${body.artifacts.length} artifacts, commit=${body.source.gitCommit.slice(0, 12)})`);
}

function main() {
    const [cmd, ...rest] = process.argv.slice(2);
    if (cmd === 'generate') {
        let out = null;
        const files = [];
        for (let i = 0; i < rest.length; i++) {
            if (rest[i] === '--out') out = path.resolve(ROOT, rest[++i]);
            else files.push(rest[i]);
        }
        if (!out) throw new Error('generate requires --out <manifest.json>');
        generate(out, files);
    } else if (cmd === 'verify') {
        if (!rest[0]) throw new Error('verify requires <manifest.json>');
        verify(path.resolve(ROOT, rest[0]));
    } else {
        throw new Error('usage: node scripts/provenance.cjs generate --out <file> <artifacts...> | verify <file>');
    }
}

try {
    main();
} catch (err) {
    console.error(`PROVENANCE ERROR: ${err.message}`);
    process.exit(1);
}
