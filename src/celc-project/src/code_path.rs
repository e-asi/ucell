//! Ordered module search directories for a VM or shell instance.
use super::{filename, Error, Result};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Default)]
pub struct CodePath {
    pub prepend: Vec<PathBuf>,
    pub append: Vec<PathBuf>,
}

impl CodePath {
    pub fn directories(&self, primary: Option<&Path>) -> Result<Vec<PathBuf>> {
        let mut dirs = Vec::new();
        for dir in self
            .prepend
            .iter()
            .rev()
            .map(PathBuf::as_path)
            .chain(primary)
            .chain(self.append.iter().map(PathBuf::as_path))
        {
            let actual = dir
                .canonicalize()
                .map_err(|e| Error(format!("code path {}: {e}", dir.display())))?;
            if !actual.is_dir() {
                return Err(Error(format!("not a code directory: {}", dir.display())));
            }
            if !dirs.contains(&actual) {
                dirs.push(actual);
            }
        }
        Ok(dirs)
    }
}

/// First matching entry wins, including a broken or forbidden entry.
pub fn which(directories: &[PathBuf], module: &str) -> Result<Option<PathBuf>> {
    if !super::valid_module(module) {
        return Err(Error("invalid module name".into()));
    }
    for dir in directories {
        for target in [
            filename(dir, module)?,
            dir.join(format!("{module}.ccm")),
            dir.join(format!("{module}.ucm")),
        ] {
            match fs::symlink_metadata(&target) {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(Error(format!("{}: {e}", target.display()))),
                Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
                    return Err(Error(format!("invalid module file: {}", target.display())))
                }
                _ => {}
            }
            let actual = target.canonicalize().map_err(|e| Error(e.to_string()))?;
            if !actual.starts_with(dir) {
                return Err(Error("module attempts to escape code path".into()));
            }
            return Ok(Some(actual));
        }
    }
    Ok(None)
}

pub(super) fn read_module(path: &Path, module: &str, limit: u64, directories: &[PathBuf]) -> Result<(String, Option<String>)> {
    use std::io::Read;
    let meta = fs::symlink_metadata(path).map_err(|e| Error(format!("cannot stat module {module}: {e}")))?;
    let actual = path.canonicalize().map_err(|e| Error(e.to_string()))?;
    if !meta.is_file() || meta.file_type().is_symlink() || !directories.iter().any(|dir| actual.starts_with(dir)) {
        return Err(Error(format!("invalid file or module attempts to escape code path: {module}")));
    }
    if actual.extension().is_some_and(|ext| ext == "ccm" || ext == "ucm") {
        return super::bundle::read_ucm(&actual, module, limit).map_err(Error);
    }
    if meta.len() > limit { return Err(Error(format!("module {module} exceeds {} KiB source size limit", limit / 1024))); }
    let mut source = String::new();
    fs::File::open(&actual).and_then(|f| f.take(limit.saturating_add(1)).read_to_string(&mut source))
        .map_err(|e| Error(format!("cannot read module {module}: {e}")))?;
    Ok((source, None))
}

pub fn canonical(name: &str) -> &str {
    super::canonical_standard_name(name).unwrap_or(name)
}
pub fn bundled(name: &str) -> bool {
    super::standard_module(name).is_some()
}
pub fn aliases(canonical_name: &str) -> &'static [&'static str] {
    super::standard_aliases(canonical_name)
}

/// Load and link a library without requiring an application entry point.
pub fn library(
    directories: &[PathBuf],
    package: Option<&std::collections::BTreeMap<String, String>>,
    module: &str,
) -> Result<(
    celc_parser::Program,
    std::collections::HashSet<String>,
    Vec<String>,
)> {
    let module = canonical(module);
    let mut loader = super::Loader {
        root: None,
        directories: directories.to_vec(),
        in_memory: package,
        visiting: Default::default(),
        loaded: Default::default(),
        modules: Vec::new(),
        exported_macros: Default::default(),
        needs_module_info: true,
    };
    loader.visit(module)?;
    let root = &loader
        .modules
        .last()
        .ok_or_else(|| Error("empty module".into()))?
        .program;
    let exports = root
        .items
        .iter()
        .filter_map(|item| match item {
            celc_parser::Item::Function(f)
                if super::public_function(module, f) =>
            {
                Some(f.name.clone())
            }
            _ => None,
        })
        .collect();
    let program = super::link_modules(&loader.modules, module, false, Some(module))?;
    Ok((
        program,
        exports,
        loader.modules.into_iter().map(|m| m.name).collect(),
    ))
}

pub fn referenced(program: &celc_parser::Program) -> Vec<String> {
    super::discovery::referenced_modules(program)
        .into_iter()
        .filter(|name| super::valid_module(name))
        .collect()
}
