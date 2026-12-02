//! Shared synchronous compilation for the compiler and runtime commands.
use std::fs;
use std::path::{Path, PathBuf};

use ucellc_parser::Program;

pub mod native_link;

pub fn parse_program_text(source: &str, path: &Path) -> Result<Program, String> {
    ucellc_parser::parse_file(source, path).map_err(|errors| {
        errors
            .iter()
            .map(|error| {
                format!(
                    "{}..{}: {}",
                    error.span.start, error.span.end, error.message
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

pub fn parsed_program(path: &Path) -> Result<Program, String> {
    let source =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    parse_program_text(&source, path)
}

pub fn check_program(parsed: Program) -> Result<Program, String> {
    if parsed.items.iter().all(|item| matches!(item, ucellc_parser::Item::Function(f) if !f.is_async)) {
        return ucell_eval::prepare_native_program(parsed).map_err(|diagnostics| {
            diagnostics.into_iter().map(|d| format!("{}: {}", d.code, d.message))
                .collect::<Vec<_>>().join("\n")
        });
    }
    let ast = ucellc_mir::monomorphize::specialize(&parsed)
        .map_err(|error| format!("generic specialization: {}", error.0))?;
    let mut diagnostics: Vec<_> = ucellc_hir::check(&ast)
        .into_iter()
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    diagnostics.extend(
        ucellc_effects::check(&ast)
            .into_iter()
            .map(|d| format!("{}: {}", d.code, d.message)),
    );
    diagnostics.extend(
        ucellc_ownership::check(&ast)
            .into_iter()
            .map(|d| format!("{}: {}", d.code, d.message)),
    );
    if diagnostics.is_empty() {
        Ok(ast)
    } else {
        Err(diagnostics.join("\n"))
    }
}

pub fn program(path: &Path) -> Result<Program, String> {
    let linked = ucellc_project::link_standard_imports(parsed_program(path)?)
        .map_err(|error| format!("module import/link: {}", error.0))?;
    check_program(linked)
}

pub fn project_program(root: &Path, entry: &str) -> Result<Program, String> {
    let mut cfg = ucellc_project::config::ProjectConfig::load(root)?;
    if cfg.config_source.is_some() {
        cfg.entry = entry.to_owned();
        ucellc_project::deps::ensure_deps(&cfg)?;
        return check_program(ucellc_project::bundle::link_project_for_native(&cfg)?);
    }
    let linked = ucellc_project::load(root, entry)
        .map_err(|error| format!("module import/link: {}", error.0))?;
    check_program(linked)
}

pub const BUILD_USAGE: &str =
    "  cel build FILE.cer [OUTPUT]\n  cel build-project ROOT_DIR ENTRY_MODULE OUTPUT\n  cel emit-mir FILE.cer\n  cel emit-llvm FILE.cer [OUTPUT.ll]";

pub fn synchronous_mir(ast: &Program) -> Result<String, String> {
    let scalar = Program {
        aliases: Vec::new(),
        traits: Vec::new(),
        impls: Vec::new(),
        types: ast.types.clone(),
        module: ast.module.clone(),
        imports: ast.imports.clone(),
        items: ast
            .items
            .iter()
            .filter(|item| matches!(item, ucellc_parser::Item::Function(f) if !f.is_async))
            .cloned()
            .collect(),
        spans: ast.spans.clone(),
    };
    if scalar.items.is_empty() {
        return Err("no synchronous functions".into());
    }
    if ucellc_mir::needs_recursive_values(&scalar) {
        return ucellc_mir::nested::lower(&scalar)
            .map_err(|e| e.0)
            .map(|functions| functions.iter().map(|f| format!("{f:#?}\n")).collect());
    }
    let tagged = scalar.items.iter().any(|item| {
        matches!(
            item,
            ucellc_parser::Item::Function(f)
                if f.output
                    .as_ref()
                    .is_some_and(|t| matches!(t.name.as_str(), "Option" | "Result"))
                    || f.params
                        .iter()
                        .any(|p| matches!(p.ty.name.as_str(), "Option" | "Result"))
        )
    });
    if tagged {
        ucellc_mir::tagged::lower(&scalar)
            .map_err(|e| e.0)
            .map(|functions| functions.iter().map(|f| format!("{f:#?}\n")).collect())
    } else {
        ucellc_mir::lower_functions(&scalar)
            .map_err(|e| e.message)
            .map(|functions| functions.iter().map(|f| format!("{f:#?}\n")).collect())
    }
}

pub fn emit_cli(args: &[String]) -> Result<(), String> {
    match args {
        [command, input] if command == "emit-mir" => {
            let ast = program(Path::new(input))?;
            print!("{}", synchronous_mir(&ast)?);
            Ok(())
        }
        [command, input, rest @ ..] if command == "emit-llvm" && rest.len() <= 1 => {
            let input = Path::new(input);
            let ast = program(input)?;
            let ir = ucellc_llvm::emit_ir(&ast).map_err(|e| e.0)?;
            if let Some(output) = rest.first() {
                fs::write(output, ir).map_err(|e| format!("{output}: {e}"))?;
                println!("emitted {output}");
            } else {
                print!("{ir}");
            }
            Ok(())
        }
        _ => Err(format!("Usage:\n{BUILD_USAGE}")),
    }
}

pub fn build_file(input: &Path, output: &Path) -> Result<(), String> {
    native_link::build_program(&program(input)?, output)
}

pub fn build_cli(args: &[String]) -> Result<(), String> {
    match args {
        [_, help] if help == "--help" => {
            println!("Usage:\n{BUILD_USAGE}\nBuild a synchronous native executable with clang.");
        }
        [command, input, rest @ ..] if command == "build" && rest.len() <= 1 => {
            let input = Path::new(input);
            let output = rest
                .first()
                .map(PathBuf::from)
                .unwrap_or_else(|| input.with_extension(if cfg!(windows) { "exe" } else { "out" }));
            build_file(input, &output)?;
            println!("compiled {}", output.display());
        }
        [command, root, entry, output] if command == "build-project" => {
            let output = Path::new(output);
            native_link::build_program(&project_program(Path::new(root), entry)?, output)?;
            println!("linked {entry} -> {}", output.display());
        }
        _ => return Err(format!("Usage:\n{BUILD_USAGE}")),
    }
    Ok(())
}
