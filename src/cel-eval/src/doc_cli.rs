//! API documentation generator (`cel doc [DIR] [--out OUT_DIR] [--json]`).
//!
//! Extracts module-level `//!` doc comments and item-level `///` doc comments
//! from `.cer` source files, filters by `export [...].` / `export_all.`
//! visibility, and emits linked Markdown API documentation (`README.md` + `<mod>.md`).
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use celc_parser::{Actor, Function, Item, Program, Type, TypeDecl};
use celc_project::config::ProjectConfig;

pub fn run(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    match run_inner(args, json) {
        Ok(()) => 0,
        Err(msg) => {
            if json {
                let esc = msg.replace('\\', "\\\\").replace('"', "\\\"");
                println!("{{\"ok\":false,\"command\":\"doc\",\"error\":\"{esc}\"}}");
            } else {
                eprintln!("doc error: {msg}");
            }
            1
        }
    }
}

fn parse_args(args: &[String]) -> Result<(PathBuf, Option<PathBuf>), String> {
    let mut dir: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--out" | "-o" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("--out requires a directory path")?));
                i += 1;
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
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

struct ExtractedComments {
    module_doc: String,
    item_docs: HashMap<String, String>,
    by_line: HashMap<u32, String>,
}

/// Extract `//!` module docs and `///` doc comments attached to declarations.
fn extract_comments(source: &str) -> ExtractedComments {
    let mut module_lines: Vec<String> = Vec::new();
    let mut item_docs: HashMap<String, String> = HashMap::new();
    let mut pending: Vec<String> = Vec::new();

    let mut by_line = HashMap::new();
    for (line, raw_line) in source.lines().enumerate() {
        let trimmed = raw_line.trim();
        if let Some(rest) = trimmed.strip_prefix("//!") {
            module_lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_owned());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("///") {
            pending.push(rest.trim_start().to_owned());
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        if !pending.is_empty() {
            if let Some(name) = decl_name_from_line(trimmed) {
                let comment = pending.join("\n");
                by_line.insert(line as u32 + 1, comment.clone());
                item_docs.insert(name, comment);
            }
            pending.clear();
        }
    }
    ExtractedComments {
        module_doc: module_lines.join("\n"),
        item_docs, by_line,
    }
}

fn decl_name_from_line(line: &str) -> Option<String> {
    let rest = line
        .strip_prefix("pub ")
        .unwrap_or(line)
        .trim_start();
    let rest = rest
        .strip_prefix("async ")
        .unwrap_or(rest)
        .trim_start();
    for kw in ["struct ", "enum ", "type ", "actor ", "trait ", "fn ", "const "] {
        if let Some(after) = rest.strip_prefix(kw) {
            return leading_ident(after.trim_start());
        }
    }
    // Bare Erlang-style function declaration: `name<T>(...)` or `name(...)`
    let ident = leading_ident(rest)?;
    let after = rest[ident.len()..].trim_start();
    if after.starts_with('(') || after.starts_with('<') {
        Some(ident)
    } else {
        None
    }
}

fn leading_ident(s: &str) -> Option<String> {
    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        if idx == 0 {
            if !(ch.is_alphabetic() || ch == '_') {
                return None;
            }
        } else if !(ch.is_alphanumeric() || ch == '_') {
            break;
        }
        end = idx + ch.len_utf8();
    }
    if end == 0 { None } else { Some(s[..end].to_owned()) }
}

fn format_type(ty: &Type) -> String {
    if ty.name == celc_parser::TUPLE_TYPE {
        let inner: Vec<String> = ty.arguments.iter().map(format_type).collect();
        return format!("{{{}}}", inner.join(", "));
    }
    if ty.arguments.is_empty() {
        ty.name.clone()
    } else {
        let args: Vec<String> = ty.arguments.iter().map(format_type).collect();
        format!("{}<{}>", ty.name, args.join(", "))
    }
}

fn format_fn_sig(f: &Function) -> String {
    let generics = if f.type_params.is_empty() {
        String::new()
    } else {
        let parts: Vec<String> = f
            .type_params
            .iter()
            .zip(f.type_bounds.iter())
            .map(|(p, b)| match b {
                Some(bound) => format!("{p}: {bound}"),
                None => p.clone(),
            })
            .collect();
        format!("<{}>", parts.join(", "))
    };
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, format_type(&p.ty)))
        .collect();
    let ret = f
        .output
        .as_ref()
        .map(format_type)
        .unwrap_or_else(|| "void".into());
    format!("{}{}({}): {}", celc_parser::call_lowering::base_name(&f.name), generics, params.join(", "), ret)
}

fn render_module_md(mod_name: &str, program: &Program, comments: &ExtractedComments) -> (String, usize, usize) {
    let mut md = format!("# 模块 `{mod_name}`\n\n");
    if !comments.module_doc.is_empty() {
        md.push_str(&comments.module_doc);
        md.push_str("\n\n");
    }

    let pub_types: Vec<&TypeDecl> = program
        .types
        .iter()
        .filter(|t| match t {
            TypeDecl::Struct(s) => s.public,
            TypeDecl::Enum(e) => e.public,
        })
        .collect();

    if !pub_types.is_empty() {
        md.push_str("## 导出类型\n\n");
        for decl in &pub_types {
            match decl {
                TypeDecl::Struct(s) => {
                    let gp = if s.type_params.is_empty() {
                        String::new()
                    } else {
                        format!("<{}>", s.type_params.join(", "))
                    };
                    let fields: Vec<String> = s
                        .fields
                        .iter()
                        .map(|f| format!("{}: {}", f.name, format_type(&f.ty)))
                        .collect();
                    md.push_str(&format!("### `struct {}{gp}`\n\n", s.name));
                    md.push_str(&format!("```cer\nstruct {}{gp} {{ {} }}\n```\n\n", s.name, fields.join(", ")));
                    if let Some(doc) = comments.item_docs.get(&s.name) {
                        md.push_str(doc);
                        md.push_str("\n\n");
                    }
                }
                TypeDecl::Enum(e) => {
                    let gp = if e.type_params.is_empty() {
                        String::new()
                    } else {
                        format!("<{}>", e.type_params.join(", "))
                    };
                    let variants: Vec<String> = e
                        .variants
                        .iter()
                        .map(|v| match &v.payload {
                            Some(ty) => format!("{}({})", v.name, format_type(ty)),
                            None => v.name.clone(),
                        })
                        .collect();
                    md.push_str(&format!("### `enum {}{gp}`\n\n", e.name));
                    md.push_str(&format!("```cer\nenum {}{gp} {{\n    {}\n}}\n```\n\n", e.name, variants.join(",\n    ")));
                    if let Some(doc) = comments.item_docs.get(&e.name) {
                        md.push_str(doc);
                        md.push_str("\n\n");
                    }
                }
            }
        }
    }

    let actors: Vec<&Actor> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Actor(a) => Some(a),
            _ => None,
        })
        .collect();
    if !actors.is_empty() {
        md.push_str("## Actor\n\n");
        for a in &actors {
            let ver = a.state_version.unwrap_or(1);
            md.push_str(&format!("### `actor {}`（version {ver}）\n\n", a.name));
            if let Some(doc) = comments.item_docs.get(&a.name) {
                md.push_str(doc);
                md.push_str("\n\n");
            }
            for h in &a.handlers {
                md.push_str(&format!("- `{}`", format_fn_sig(h)));
                if let Some(hdoc) = comments.item_docs.get(&h.name) {
                    md.push_str(&format!(" — {hdoc}"));
                }
                md.push('\n');
            }
            md.push('\n');
        }
    }

    let pub_fns: Vec<&Function> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Function(f) if f.public && !f.name.starts_with("__cel_") => Some(f),
            _ => None,
        })
        .collect();

    if !pub_fns.is_empty() {
        md.push_str("## 导出函数\n\n");
        for f in &pub_fns {
            let sig = format_fn_sig(f);
            let name = celc_parser::call_lowering::base_name(&f.name);
            md.push_str(&format!("### `{mod_name}:{name}/{}`\n\n", f.params.len()));
            md.push_str(&format!("```cer\n{sig}\n```\n\n"));
            let doc = program.spans.get(&f.name).and_then(|s|comments.by_line.get(&s.decl.line)).or_else(|| comments.item_docs.get(&f.name));
            if let Some(doc) = doc {
                md.push_str(doc);
                md.push_str("\n\n");
            }
        }
    }

    md.truncate(md.trim_end().len());
    md.push('\n');
    (md, pub_types.len(), pub_fns.len())
}

fn collect_cer_files(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    if root.join("cel.config").is_file()
        || root.join("ucell.config").is_file()
        || root.join("rebar.config").is_file()
        || root.join("uMakefile").is_file()
        || root.join("Emakefile").is_file()
    {
        let cfg = ProjectConfig::load(root)?;
        return cfg.discover_modules();
    }
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else { continue; };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !matches!(name, "target" | "cbin" | "ebin" | "dist" | "_build" | ".git") {
                    stack.push(path);
                }
            } else if meta.is_file() && path.extension().and_then(|e| e.to_str()) == Some("cer") {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("module")
                    .to_owned();
                out.insert(stem, path);
            }
        }
    }
    Ok(out)
}

fn run_inner(args: &[String], json: bool) -> Result<(), String> {
    let (dir, out_opt) = parse_args(args)?;
    let files = collect_cer_files(&dir)?;
    if files.is_empty() {
        return Err(format!("no .cer source files found under {}", dir.display()));
    }
    let out_dir = out_opt.unwrap_or_else(|| dir.join("docs").join("api"));
    fs::create_dir_all(&out_dir)
        .map_err(|e| format!("cannot create {}: {e}", out_dir.display()))?;

    let mut index = String::from("# API 文档索引\n\n> 由 `cel doc` 根据源码 `//!` 与 `///` 注释自动生成。\n\n| 模块 | 导出类型 | 导出函数 | 说明 |\n| --- | ---: | ---: | --- |\n");
    let mut module_count = 0usize;
    let mut fn_total = 0usize;

    let mut rendered: BTreeMap<String, (String, usize, usize, String)> = BTreeMap::new();
    for (stem, path) in &files {
        let source = fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let program = celc_parser::parse_file(&source, path)
            .map_err(|errs| format!("{}: {}", path.display(), errs[0].message))?;
        let mod_name = program.module.clone().unwrap_or_else(|| stem.clone());
        let comments = extract_comments(&source);
        let summary = comments
            .module_doc
            .lines()
            .next()
            .unwrap_or("")
            .to_owned();
        let (md, type_cnt, fn_cnt) = render_module_md(&mod_name, &program, &comments);
        rendered.insert(mod_name, (md, type_cnt, fn_cnt, summary));
    }

    for (mod_name, (md, type_cnt, fn_cnt, summary)) in &rendered {
        let file_name = format!("{mod_name}.md");
        let path = out_dir.join(&file_name);
        if !fs::read_to_string(&path).is_ok_and(|old| old.trim_end() == md.trim_end()) {
            fs::write(&path, md).map_err(|e| format!("cannot write {file_name}: {e}"))?;
        }
        index.push_str(&format!(
            "| [`{mod_name}`]({file_name}) | {type_cnt} | {fn_cnt} | {summary} |\n"
        ));
        module_count += 1;
        fn_total += *fn_cnt;
    }

    fs::write(out_dir.join("README.md"), index)
        .map_err(|e| format!("cannot write README.md: {e}"))?;

    if json {
        println!(
            "{{\"ok\":true,\"command\":\"doc\",\"modules\":{module_count},\"functions\":{fn_total},\"outDir\":\"{}\"}}",
            out_dir.display().to_string().replace('\\', "\\\\")
        );
    } else {
        println!(
            "generated API docs for {module_count} modules ({fn_total} exported functions) -> {}",
            out_dir.display()
        );
    }
    Ok(())
}
