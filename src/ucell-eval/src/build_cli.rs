//! Unified project build & packaging commands for `ucell`:
//! - `ucell new <name>`
//! - `ucell compile [DIR] [--json]`       (Way 2: incremental per-module ebin/*.ucm)
//! - `ucell pack [DIR] [--out FILE] [--json]`       (Way 3: single-file .ucp package)
//! - `ucell escriptize [DIR] [--out FILE] [--json]` (Way 4: executable .ucp + launcher)
//! - `ucell build [DIR] [--out FILE] [--json]`      (Way 1: native AOT executable)
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use ucellc_project::bundle::{compile_with_options, pack_project_checked, CompileOptions};
use ucellc_project::config::ProjectConfig;
use ucellc_project::deps::fetch_deps;

pub fn recognizes(command: &str) -> bool {
    matches!(command, "new" | "get-deps" | "compile" | "pack" | "escriptize" | "build")
}

pub fn run(command: &str, args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    match command {
        "new" => run_new(args, json),
        "get-deps" => run_get_deps(args, json),
        "compile" => run_compile(args, json),
        "pack" => run_pack(args, false, json),
        "escriptize" => run_pack(args, true, json),
        "build" => run_build(args, json),
        _ => 1,
    }
}

fn parse_dir_and_out(args: &[String]) -> Result<(PathBuf, Option<PathBuf>), String> {
    let mut dir: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--out" | "-o" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("--out requires a file path".into());
                };
                out = Some(PathBuf::from(val));
                i += 1;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option: {flag}"));
            }
            positional => {
                if dir.is_some() {
                    return Err(format!("unexpected extra argument: {positional}"));
                }
                dir = Some(PathBuf::from(positional));
                i += 1;
            }
        }
    }
    Ok((dir.unwrap_or_else(|| PathBuf::from(".")), out))
}

fn fail(msg: &str, json: bool) -> i32 {
    if json {
        let escaped = msg.replace('\\', "\\\\").replace('"', "\\\"");
        println!("{{\"ok\":false,\"error\":\"{escaped}\"}}");
    } else {
        eprintln!("error: {msg}");
    }
    1
}

fn run_new(args: &[String], json: bool) -> i32 {
    let name = match args.iter().find(|a| !a.starts_with('-')) {
        Some(n) => n.as_str(),
        None => return fail("usage: ucell new <project_name>", json),
    };
    let root = PathBuf::from(name);
    if root.exists() {
        return fail(&format!("directory already exists: {}", root.display()), json);
    }
    let src_dir = root.join("src");
    if let Err(e) = fs::create_dir_all(&src_dir) {
        return fail(&format!("cannot create {}: {e}", src_dir.display()), json);
    }
    let app_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("app")
        .replace('-', "_");
    let ucell_cfg = format!(
        "%% ucell project configuration (ucell.config)\n\
         {{app, {app_name}}}.\n\
         {{vsn, \"0.1.0\"}}.\n\
         {{entry, main}}.\n\
         {{src_dirs, [\"src\"]}}.\n\
         {{out_dir, \"ebin\"}}.\n\
         {{dist_dir, \"dist\"}}.\n\
         {{escript_name, \"{app_name}\"}}.\n\
         {{deps, []}}.\n"
    );
    let math_cer = "\
module math.
export [twice/1].

twice(n: i64): i64 -> n * 2.
";
    let main_cer = "\
module main.

main(): i64 ->
    math:twice(21).
";
    if let Err(e) = fs::write(root.join("ucell.config"), ucell_cfg)
        .and_then(|_| fs::write(src_dir.join("math.cer"), math_cer))
        .and_then(|_| fs::write(src_dir.join("main.cer"), main_cer))
    {
        return fail(&format!("failed to write scaffold: {e}"), json);
    }
    if json {
        println!("{{\"ok\":true,\"command\":\"new\",\"app\":\"{app_name}\",\"root\":\"{}\"}}", root.display().to_string().replace('\\', "\\\\"));
    } else {
        println!("created ucell project `{app_name}` at {}", root.display());
        println!("  next: cd {} && ucell compile && ucell pack", root.display());
    }
    0
}

fn run_get_deps(args: &[String], json: bool) -> i32 {
    let update = args.iter().any(|a| a == "--update" || a == "-u");
    let filtered: Vec<String> = args
        .iter()
        .filter(|a| a.as_str() != "--update" && a.as_str() != "-u")
        .cloned()
        .collect();
    let (dir, _) = match parse_dir_and_out(&filtered) {
        Ok(v) => v,
        Err(e) => return fail(&e, json),
    };
    let cfg = match ProjectConfig::load(&dir) {
        Ok(c) => c,
        Err(e) => return fail(&e, json),
    };
    let report = match fetch_deps(&cfg, update) {
        Ok(r) => r,
        Err(e) => return fail(&e, json),
    };
    if json {
        let lock_json = report
            .lock_file
            .as_ref()
            .map(|p| format!("\"{}\"", p.display().to_string().replace('\\', "\\\\")))
            .unwrap_or_else(|| "null".into());
        println!(
            "{{\"ok\":true,\"command\":\"get-deps\",\"app\":\"{}\",\"fetched\":{},\"updated\":{},\"cached\":{},\"local\":{},\"lockFile\":{lock_json}}}",
            cfg.app, report.fetched, report.updated, report.cached, report.local
        );
    } else {
        println!(
            "deps for `{}`: {} fetched, {} updated, {} cached, {} local",
            cfg.app, report.fetched, report.updated, report.cached, report.local
        );
        if let Some(lock) = &report.lock_file {
            println!("  lockfile: {}", lock.display());
        }
    }
    0
}

fn run_compile(args: &[String], json: bool) -> i32 {
    if args.iter().any(|arg| matches!(arg.as_str(), "-h" | "--help")) {
        println!("ucell compile [DIR] [-o|--out-dir DIR] [--debug-info] [--deterministic] [--force] [-v|--verbose] [--json]\n\
            --debug-info       Store function declaration line and column in the module\n\
            --deterministic    Omit build source paths for reproducible artifacts\n\
            --force            Rebuild even if the artifact matches\n\
            --verbose          List each module and its artifact path on stderr\n\
            --out-dir DIR      Write UCM files here (relative to project root or absolute)");
        return 0;
    }
    let mut options = CompileOptions::default();
    let mut verbose = false;
    let mut paths = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--force" => options.force = true,
            "--debug-info" => options.debug_info = true,
            "--deterministic" => options.deterministic = true,
            "-v" | "--verbose" => verbose = true,
            "--out-dir" | "--out" | "-o" => {
                let Some(dir) = iter.next().filter(|v| !v.is_empty() && !v.starts_with('-')) else {
                    return fail("output directory option requires a directory", json);
                };
                paths.extend(["--out".to_owned(), dir.clone()]);
            }
            _ => paths.push(arg.clone()),
        }
    }
    let (dir, out) = match parse_dir_and_out(&paths) {
        Ok(v) => v,
        Err(e) => return fail(&e, json),
    };
    let cfg = match ProjectConfig::load(&dir) {
        Ok(c) => c,
        Err(e) => return fail(&e, json),
    };
    let mut cfg = cfg;
    if let Some(out) = out { cfg.out_dir = out; }
    let report = match compile_with_options(&cfg, &options, crate::check_linked_jit) {
        Ok(r) => r,
        Err(e) => return fail(&e, json),
    };
    if !cfg.nifs.is_empty() {
        if let Err(e) = ucell_nested_vm::nif::build_and_load_nifs(&cfg.root, &cfg.nifs, true) {
            return fail(&e, json);
        }
    }
    if verbose {
        for module in &report.modules {
            eprintln!("{module} -> {}", report.out_dir.join(format!("{module}.ucm")).display());
        }
    }
    if json {
        println!(
            "{{\"ok\":true,\"command\":\"compile\",\"app\":\"{}\",\"total\":{},\"compiled\":{},\"cached\":{},\"outDir\":\"{}\"}}",
            cfg.app,
            report.total,
            report.compiled,
            report.cached,
            report.out_dir.display().to_string().replace('\\', "\\\\")
        );
    } else {
        println!(
            "compiled `{}` ({} compiled, {} cached, {} total) -> {}",
            cfg.app,
            report.compiled,
            report.cached,
            report.total,
            report.out_dir.display()
        );
    }
    0
}

fn run_pack(args: &[String], executable: bool, json: bool) -> i32 {
    let (dir, out) = match parse_dir_and_out(args) {
        Ok(v) => v,
        Err(e) => return fail(&e, json),
    };
    let cfg = match ProjectConfig::load(&dir) {
        Ok(c) => c,
        Err(e) => return fail(&e, json),
    };
    let report = match pack_project_checked(&cfg, executable, out.as_deref(), crate::check_linked_jit) {
        Ok(r) => r,
        Err(e) => return fail(&e, json),
    };
    let cmd = if executable { "escriptize" } else { "pack" };
    if json {
        let launcher_json = report
            .launcher
            .as_ref()
            .map(|p| format!("\"{}\"", p.display().to_string().replace('\\', "\\\\")))
            .unwrap_or_else(|| "null".into());
        println!(
            "{{\"ok\":true,\"command\":\"{cmd}\",\"app\":\"{}\",\"vsn\":\"{}\",\"entry\":\"{}\",\"modules\":{},\"bytes\":{},\"executable\":{},\"output\":\"{}\",\"launcher\":{launcher_json}}}",
            report.app,
            report.vsn,
            report.entry,
            report.module_count,
            report.bytes,
            report.executable,
            report.output.display().to_string().replace('\\', "\\\\")
        );
    } else {
        println!(
            "{cmd} `{}` v{} ({} modules, {} bytes) -> {}",
            report.app,
            report.vsn,
            report.module_count,
            report.bytes,
            report.output.display()
        );
        if let Some(launcher) = &report.launcher {
            println!("  launcher: {}", launcher.display());
        }
    }
    0
}

fn run_build(args: &[String], json: bool) -> i32 {
    let (dir, out) = match parse_dir_and_out(args) {
        Ok(v) => v,
        Err(e) => return fail(&e, json),
    };
    let cfg = match ProjectConfig::load(&dir) {
        Ok(c) => c,
        Err(e) => return fail(&e, json),
    };
    let dist_dir = cfg.root.join(&cfg.dist_dir);
    if let Err(e) = fs::create_dir_all(&dist_dir) {
        return fail(&format!("cannot create dist_dir: {e}"), json);
    }
    let output = out.unwrap_or_else(|| {
        let ext = if cfg!(windows) { ".exe" } else { "" };
        dist_dir.join(format!("{}{ext}", cfg.app))
    });
    let project_root = if cfg.config_source.is_some() {
        cfg.root.clone()
    } else {
        cfg.root.join(&cfg.src_dirs[0])
    };
    // Invoke `ucell build-project` on our own executable so a single `ucell`
    // binary handles all 4 compilation modes without needing a separate `ucellc`.
    let self_exe = std::env::current_exe()
        .unwrap_or_else(|_| PathBuf::from(if cfg!(windows) { "ucell.exe" } else { "ucell" }));

    let status = Command::new(&self_exe)
        .arg("build-project")
        .arg(project_root)
        .arg(&cfg.entry)
        .arg(&output)
        .output();
    match status {
        Ok(out_res) if out_res.status.success() => {
            if json {
                println!(
                    "{{\"ok\":true,\"command\":\"build\",\"app\":\"{}\",\"entry\":\"{}\",\"output\":\"{}\"}}",
                    cfg.app,
                    cfg.entry,
                    output.display().to_string().replace('\\', "\\\\")
                );
            } else {
                println!("built native binary `{}` -> {}", cfg.app, output.display());
            }
            0
        }
        Ok(out_res) => {
            let err = String::from_utf8_lossy(&out_res.stderr);
            let msg = if err.trim().is_empty() {
                String::from_utf8_lossy(&out_res.stdout).trim().to_owned()
            } else {
                err.trim().to_owned()
            };
            fail(&format!("native build failed: {msg}"), json)
        }
        Err(e) => fail(&format!("cannot invoke {}: {e}", self_exe.display()), json),
    }
}

pub fn is_package_path(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) == Some("ucp") {
        return true;
    }
    let Ok(bytes) = fs::read(path) else { return false; };
    ucellc_project::bundle::is_ucp_bytes(&bytes)
}
