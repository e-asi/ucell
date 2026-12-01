//! Binary module cache (`.ucm`, Way 2) and single-file package / escriptize (`.ucp`, Ways 3 & 4).
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::path::{Path, PathBuf};
use crate::config::ProjectConfig;
use crate::{load_in_memory_dynamic, load_in_memory_native};
use ucellc_parser::Program;


/// Generate a process- and thread-unique temporary path next to `target` so
/// concurrent builds never collide on a fixed `.tmp` filename (`P2-03`).
fn unique_temp_path(target: &Path, tag: &str) -> PathBuf {
    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let base = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("artifact");
    target.with_file_name(format!(".{base}.{tag}.{pid}.{seq}.tmp"))
}

fn atomic_write_file(target: &Path, tag: &str, bytes: &[u8]) -> Result<(), String> {
    let tmp = unique_temp_path(target, tag);
    if let Err(e) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cannot write {}: {e}", tmp.display()));
    }
    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cannot finalize {}: {e}", target.display()));
    }
    Ok(())
}

const UCM_MAGIC: &[u8; 4] = b"UCM1";
const UCP_MAGIC: &[u8; 4] = b"UCP1";
const FORMAT_VERSION: u32 = 1;
const FLAG_EXECUTABLE: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileReport {
    pub out_dir: PathBuf,
    pub total: usize,
    pub compiled: usize,
    pub cached: usize,
    pub modules: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackReport {
    pub output: PathBuf,
    pub launcher: Option<PathBuf>,
    pub app: String,
    pub vsn: String,
    pub entry: String,
    pub module_count: usize,
    pub bytes: usize,
    pub executable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageMeta {
    pub app: String,
    pub vsn: String,
    pub entry: String,
    pub executable: bool,
    pub module_names: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LoadedPackage {
    pub meta: PackageMeta,
    pub modules: BTreeMap<String, String>,
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn write_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    write_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    let end = pos.checked_add(4).ok_or_else(|| "u32 offset overflow".to_owned())?;
    if end > bytes.len() {
        return Err("unexpected EOF reading u32".into());
    }
    let val = u32::from_le_bytes(bytes[*pos..end].try_into().unwrap());
    *pos = end;
    Ok(val)
}

fn read_str(bytes: &[u8], pos: &mut usize) -> Result<String, String> {
    let len = read_u32(bytes, pos)? as usize;
    let end = pos.checked_add(len).ok_or_else(|| "string length overflow".to_owned())?;
    if end > bytes.len() {
        return Err("unexpected EOF reading string".into());
    }
    let s = std::str::from_utf8(&bytes[*pos..end])
        .map_err(|_| "invalid UTF-8 in artifact".to_owned())?
        .to_owned();
    *pos = end;
    Ok(s)
}

fn encode_ucm(module_name: &str, source: &str) -> Vec<u8> {
    let src_hash = fnv1a64(source.as_bytes());
    let mut buf = Vec::with_capacity(64 + module_name.len() + source.len());
    buf.extend_from_slice(UCM_MAGIC);
    write_u32(&mut buf, FORMAT_VERSION);
    write_u64(&mut buf, src_hash);
    write_str(&mut buf, module_name);
    write_str(&mut buf, source);
    let checksum = fnv1a64(&buf);
    write_u64(&mut buf, checksum);
    buf
}

fn check_ucm_cache(path: &Path, expected_hash: u64) -> bool {
    let Ok(bytes) = read_bounded_file(path, MAX_UCP_BYTES) else { return false; };
    if bytes.len() < 4 + 4 + 8 + 8 {
        return false;
    }
    if &bytes[..4] != UCM_MAGIC {
        return false;
    }
    let body = &bytes[..bytes.len() - 8];
    let stored_checksum = u64::from_le_bytes(bytes[bytes.len() - 8..].try_into().unwrap());
    if fnv1a64(body) != stored_checksum {
        return false;
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let src_hash = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    version == FORMAT_VERSION && src_hash == expected_hash
}

/// Way 2 (`ucell compile`): Automatically fetch missing dependencies, then
/// perform incremental per-module compilation into `<out_dir>/<mod>.ucm`.
pub fn compile_project(cfg: &ProjectConfig) -> Result<CompileReport, String> {
    compile_project_checked(cfg, |_| Ok(()))
}

/// Validate the linked entry before publishing any module cache updates.
/// Cached sources also need validation against the current backend.
pub fn compile_project_checked(cfg: &ProjectConfig, check: impl FnOnce(Program) -> Result<(), String>) -> Result<CompileReport, String> {
    compile_modules(cfg, check).map(|(report, _)| report)
}

fn compile_modules(cfg: &ProjectConfig, check: impl FnOnce(Program) -> Result<(), String>)
    -> Result<(CompileReport, BTreeMap<String, String>), String> {
    crate::deps::ensure_deps(cfg)?;
    let discovered = cfg.discover_modules()?;
    if discovered.is_empty() {
        return Err(format!("no .cer modules found under {}", cfg.root.display()));
    }
    let out_dir = cfg.root.join(&cfg.out_dir);
    fs::create_dir_all(&out_dir)
        .map_err(|e| format!("cannot create out_dir {}: {e}", out_dir.display()))?;

    let mut compiled = 0usize;
    let mut cached = 0usize;
    let mut sources = BTreeMap::new();
    let mut needs_write: Vec<(String, PathBuf, String)> = Vec::new();

    for (name, path) in &discovered {
        let source = fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let hash = fnv1a64(source.as_bytes());
        let ucm_path = out_dir.join(format!("{name}.ucm"));
        if check_ucm_cache(&ucm_path, hash) {
            cached += 1;
        } else {
            compiled += 1;
            needs_write.push((name.clone(), ucm_path, source.clone()));
        }
        sources.insert(name.clone(), source);
    }

    if sources.contains_key(&cfg.entry) {
        check(load_in_memory_dynamic(&sources, &cfg.entry).map_err(|e| e.0)?)?;
    }

    for (name, ucm_path, source) in needs_write {
        let encoded = encode_ucm(&name, &source);
        atomic_write_file(&ucm_path, "ucm", &encoded)?;
    }

    Ok((CompileReport {
        out_dir,
        total: discovered.len(),
        compiled,
        cached,
        modules: discovered.keys().cloned().collect(),
    }, sources))
}

/// Ways 3 & 4 (`ucell pack` / `ucell escriptize`):
/// Pack all compiled `.ucm` modules into a single cross-platform `.ucp` file.
/// When `executable == true` (escriptize), prepends `#!/usr/bin/env ucell\n`
/// and emits a Windows `.cmd` launcher alongside when on Windows.
pub fn pack_project(
    cfg: &ProjectConfig,
    executable: bool,
    explicit_out: Option<&Path>,
) -> Result<PackReport, String> {
    pack_project_checked(cfg, executable, explicit_out, |_| Ok(()))
}

/// Check the linked entry and pack its validated sources. The callback runs
/// before updating the module cache or publishing the package or launcher.
pub fn pack_project_checked(
    cfg: &ProjectConfig, executable: bool, explicit_out: Option<&Path>,
    check: impl FnOnce(Program) -> Result<(), String>,
) -> Result<PackReport, String> {
    // Package the same bytes that passed linking and backend validation.
    let (_, modules) = compile_modules(cfg, check)?;

    let dist_dir = cfg.root.join(&cfg.dist_dir);
    let output = match explicit_out {
        Some(p) => p.to_path_buf(),
        None => {
            fs::create_dir_all(&dist_dir)
                .map_err(|e| format!("cannot create dist_dir {}: {e}", dist_dir.display()))?;
            let stem = if executable {
                cfg.escript_name.as_deref().unwrap_or(&cfg.app)
            } else {
                &cfg.app
            };
            dist_dir.join(format!("{stem}.ucp"))
        }
    };
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
    }

    let mut payload = Vec::new();
    payload.extend_from_slice(UCP_MAGIC);
    write_u32(&mut payload, FORMAT_VERSION);
    payload.push(if executable { FLAG_EXECUTABLE } else { 0 });
    write_str(&mut payload, &cfg.app);
    write_str(&mut payload, &cfg.vsn);
    write_str(&mut payload, &cfg.entry);
    write_u32(&mut payload, modules.len() as u32);
    for (name, source) in &modules {
        write_str(&mut payload, name);
        write_str(&mut payload, source);
    }
    let checksum = fnv1a64(&payload);
    write_u64(&mut payload, checksum);

    let mut final_bytes = Vec::with_capacity(payload.len() + 32);
    if executable {
        final_bytes.extend_from_slice(b"#!/usr/bin/env ucell\n");
    }
    final_bytes.extend_from_slice(&payload);

    atomic_write_file(&output, "ucp", &final_bytes)?;

    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&output, fs::Permissions::from_mode(0o755));
    }

    let launcher = if executable && cfg!(windows) {
        let cmd_path = output.with_extension("cmd");
        let file_name = output.file_name().and_then(|n| n.to_str()).unwrap_or("app.ucp");
        let script = format!("@echo off\r\nucell run \"%~dp0{file_name}\" %*\r\n");
        fs::write(&cmd_path, script)
            .map_err(|e| format!("cannot write launcher {}: {e}", cmd_path.display()))?;
        Some(cmd_path)
    } else {
        None
    };

    Ok(PackReport {
        output,
        launcher,
        app: cfg.app.clone(),
        vsn: cfg.vsn.clone(),
        entry: cfg.entry.clone(),
        module_count: modules.len(),
        bytes: final_bytes.len(),
        executable,
    })
}

/// Detect whether a file starts with a `.ucp` header (with or without `#!` shebang).
pub fn is_ucp_bytes(bytes: &[u8]) -> bool {
    let payload = strip_shebang(bytes);
    payload.len() >= 4 && &payload[..4] == UCP_MAGIC
}

fn strip_shebang(bytes: &[u8]) -> &[u8] {
    if bytes.starts_with(b"#!") {
        if let Some(nl) = bytes.iter().position(|&b| b == b'\n') {
            return &bytes[nl + 1..];
        }
    }
    bytes
}

const MAX_UCP_BYTES: u64 = 64 * 1024 * 1024;
const MAX_UCP_MODULES: usize = 4096;

fn read_bounded_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = fs::File::open(path)
        .map_err(|e| format!("cannot read package {}: {e}", path.display()))?;
    let mut raw = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|e| format!("cannot read package {}: {e}", path.display()))?;
    if raw.len() as u64 > limit {
        return Err(format!(
            "package {} exceeds maximum size of {} bytes",
            path.display(),
            limit
        ));
    }
    Ok(raw)
}

/// Load and verify a `.ucp` single-file package from disk (no source files needed).
pub fn load_package(path: &Path) -> Result<LoadedPackage, String> {
    let raw = read_bounded_file(path, MAX_UCP_BYTES)?;
    let payload = strip_shebang(&raw);
    if payload.len() < 16 || &payload[..4] != UCP_MAGIC {
        return Err(format!("invalid .ucp package header: {}", path.display()));
    }
    let body = &payload[..payload.len() - 8];
    let stored_checksum = u64::from_le_bytes(payload[payload.len() - 8..].try_into().unwrap());
    if fnv1a64(body) != stored_checksum {
        return Err(format!("corrupted .ucp package checksum: {}", path.display()));
    }
    let mut pos = 4usize;
    let version = read_u32(body, &mut pos)?;
    if version != FORMAT_VERSION {
        return Err(format!("unsupported .ucp version {version}"));
    }
    if pos >= body.len() {
        return Err("truncated .ucp flags".into());
    }
    let flags = body[pos];
    if flags & !FLAG_EXECUTABLE != 0 {
        return Err(format!("unsupported .ucp flags: 0x{flags:02x}"));
    }
    pos += 1;
    let app = read_str(body, &mut pos)?;
    let vsn = read_str(body, &mut pos)?;
    let entry = read_str(body, &mut pos)?;
    let count = read_u32(body, &mut pos)? as usize;
    if count > MAX_UCP_MODULES {
        return Err(format!("too many modules in .ucp package: {count} (max {MAX_UCP_MODULES})"));
    }
    let mut modules = BTreeMap::new();
    let mut module_names = Vec::with_capacity(count);
    for _ in 0..count {
        let name = read_str(body, &mut pos)?;
        let source = read_str(body, &mut pos)?;
        if modules.insert(name.clone(), source).is_some() {
            return Err(format!("duplicate module `{name}` in .ucp package"));
        }
        module_names.push(name);
    }
    if pos != body.len() {
        return Err("unexpected trailing bytes in .ucp package".into());
    }
    Ok(LoadedPackage {
        meta: PackageMeta {
            app,
            vsn,
            entry,
            executable: (flags & FLAG_EXECUTABLE) != 0,
            module_names,
        },
        modules,
    })
}

/// Link a `.ucp` package directly in memory for VM execution (or optional `entry_override`).
pub fn link_package(path: &Path, entry_override: Option<&str>) -> Result<(Program, PackageMeta), String> {
    let pkg = load_package(path)?;
    let entry = entry_override.unwrap_or(&pkg.meta.entry);
    let program = load_in_memory_dynamic(&pkg.modules, entry).map_err(|e| e.0)?;
    Ok((program, pkg.meta))
}

/// Link a project configured by `rebar.config` / `Emakefile` for native AOT (`ucell build`).
pub fn link_project_for_native(cfg: &ProjectConfig) -> Result<Program, String> {
    let discovered = cfg.discover_modules()?;
    let mut sources = BTreeMap::new();
    for (name, path) in discovered {
        let source = fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        sources.insert(name, source);
    }
    load_in_memory_native(&sources, &cfg.entry).map_err(|e| e.0)
}

#[cfg(test)]
mod ucp_security_tests {
    use super::*;

    fn write_raw_ucp(name: &str, body: &[u8]) -> PathBuf {
        let mut bytes = body.to_vec();
        let checksum = fnv1a64(body);
        bytes.extend_from_slice(&checksum.to_le_bytes());
        let path = std::env::temp_dir().join(format!("ucell-{name}-{}.ucp", std::process::id()));
        fs::write(&path, bytes).unwrap();
        path
    }

    fn push_str(buf: &mut Vec<u8>, s: &str) {
        buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    }

    #[test]
    fn rejects_unknown_flags_excessive_count_duplicate_module_and_trailing_bytes() {
        // 1. Unknown flag bit
        let mut body = Vec::new();
        body.extend_from_slice(UCP_MAGIC);
        body.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        body.push(0x80);
        push_str(&mut body, "app");
        push_str(&mut body, "1.0");
        push_str(&mut body, "main");
        body.extend_from_slice(&0u32.to_le_bytes());
        let p = write_raw_ucp("bad-flags", &body);
        assert!(load_package(&p).unwrap_err().contains("unsupported .ucp flags"));
        let _ = fs::remove_file(&p);

        // 2. Excessive module count (no OOM allocation)
        let mut body = Vec::new();
        body.extend_from_slice(UCP_MAGIC);
        body.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        body.push(0);
        push_str(&mut body, "app");
        push_str(&mut body, "1.0");
        push_str(&mut body, "main");
        body.extend_from_slice(&u32::MAX.to_le_bytes());
        let p = write_raw_ucp("huge-count", &body);
        assert!(load_package(&p).unwrap_err().contains("too many modules"));
        let _ = fs::remove_file(&p);

        // 3. Duplicate module name
        let mut body = Vec::new();
        body.extend_from_slice(UCP_MAGIC);
        body.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        body.push(0);
        push_str(&mut body, "app");
        push_str(&mut body, "1.0");
        push_str(&mut body, "main");
        body.extend_from_slice(&2u32.to_le_bytes());
        push_str(&mut body, "main");
        push_str(&mut body, "fn main(): i64 -> 1.");
        push_str(&mut body, "main");
        push_str(&mut body, "fn main(): i64 -> 2.");
        let p = write_raw_ucp("dup-mod", &body);
        assert!(load_package(&p).unwrap_err().contains("duplicate module"));
        let _ = fs::remove_file(&p);

        // 4. Trailing bytes
        let mut body = Vec::new();
        body.extend_from_slice(UCP_MAGIC);
        body.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        body.push(0);
        push_str(&mut body, "app");
        push_str(&mut body, "1.0");
        push_str(&mut body, "main");
        body.extend_from_slice(&0u32.to_le_bytes());
        body.push(0xFF);
        let p = write_raw_ucp("trailing", &body);
        assert!(load_package(&p).unwrap_err().contains("trailing bytes"));
        let _ = fs::remove_file(&p);
    }
}
