//! Dependency fetcher (`ucell get-deps`) and auto-fetch before compilation.
//! Supports local path dependencies and Git dependencies (default/branch/tag/rev),
//! transitive `ucell.config` resolution, and deterministic `ucell.lock` generation.
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use crate::config::{DepSpec, GitRef, ProjectConfig};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepsReport {
    pub deps_dir: PathBuf,
    pub fetched: usize,
    pub updated: usize,
    pub cached: usize,
    pub local: usize,
    pub lock_file: Option<PathBuf>,
    pub names: Vec<String>,
}

/// Ensure all declared (and transitive) dependencies are present without
/// forcing network updates on already-fetched dependencies.
pub fn ensure_deps(cfg: &ProjectConfig) -> Result<DepsReport, String> {
    fetch_deps(cfg, false)
}

/// Fetch all direct and transitive dependencies into `<root>/_build/deps/<name>`.
/// When `update` is true, existing Git checkouts are refreshed from their remotes.
pub fn fetch_deps(cfg: &ProjectConfig, update: bool) -> Result<DepsReport, String> {
    let deps_dir = cfg.deps_dir();
    let mut queue: VecDeque<(String, DepSpec, PathBuf)> = VecDeque::new();
    for (name, spec) in &cfg.deps {
        queue.push_back((name.clone(), spec.clone(), cfg.root.clone()));
    }

    let mut visited: HashSet<String> = HashSet::new();
    let existing_lock = load_lock_file(&cfg.root.join("ucell.lock"))?;
    let mut locked: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut fetched = 0usize;
    let mut updated = 0usize;
    let mut cached = 0usize;
    let mut local = 0usize;
    let mut names = Vec::new();

    while let Some((name, spec, owner_root)) = queue.pop_front() {
        if !visited.insert(name.clone()) {
            continue;
        }
        if visited.len() > 64 {
            return Err("dependency graph exceeds 64 dependencies".into());
        }
        names.push(name.clone());

        let dep_root = match spec {
            DepSpec::Path(rel) => {
                let target = owner_root.join(&rel);
                if !target.is_dir() {
                    return Err(format!(
                        "local dependency `{name}` not found at {}",
                        target.display()
                    ));
                }
                local += 1;
                target
            }
            DepSpec::Git { url, git_ref } => {
                fs::create_dir_all(&deps_dir)
                    .map_err(|e| format!("cannot create {}: {e}", deps_dir.display()))?;
                let target = deps_dir.join(&name);
                let pinned = if !update { existing_lock.get(&name) } else { None };
                if let Some((locked_url, _)) = pinned {
                    if locked_url != &url {
                        return Err(format!(
                            "dependency `{name}` URL changed from locked `{locked_url}` to `{url}`; run with update to refresh ucell.lock"
                        ));
                    }
                }
                if target.is_dir() {
                    if update {
                        run_git(&target, &["fetch", "--all", "--tags"])?;
                        checkout_ref(&target, &git_ref)?;
                        updated += 1;
                    } else {
                        if let Some((_, locked_rev)) = pinned {
                            let cur = git_head_rev(&target)?;
                            if &cur != locked_rev {
                                run_git(&target, &["checkout", "--detach", locked_rev])?;
                            }
                        }
                        cached += 1;
                    }
                } else {
                    clone_git(&url, &target, &git_ref)?;
                    if let Some((_, locked_rev)) = pinned {
                        run_git(&target, &["checkout", "--detach", locked_rev])?;
                    }
                    fetched += 1;
                }
                let rev = git_head_rev(&target)?;
                locked.insert(name.clone(), (url, rev));
                target
            }
        };

        // Load transitive dependencies if the dependency has its own ucell.config / rebar.config.
        let has_config = ["ucell.config", "rebar.config", "uMakefile", "Emakefile"]
            .iter()
            .any(|f| dep_root.join(f).is_file());
        if has_config {
            let sub_cfg = ProjectConfig::load(&dep_root)
                .map_err(|e| format!("invalid config in dependency `{name}`: {e}"))?;
            for (sub_name, sub_spec) in sub_cfg.deps {
                if !visited.contains(&sub_name) {
                    queue.push_back((sub_name, sub_spec, dep_root.clone()));
                }
            }
        }
    }

    let lock_file = if !locked.is_empty() {
        let path = cfg.root.join("ucell.lock");
        let mut content = String::from("%% Auto-generated by ucell get-deps\n{ucell_lock, 1, [\n");
        for (idx, (name, (url, rev))) in locked.iter().enumerate() {
            let comma = if idx + 1 < locked.len() { "," } else { "" };
            let url_esc = url.replace('\\', "\\\\").replace('"', "\\\"");
            content.push_str(&format!("  {{{name}, {{git, \"{url_esc}\", \"{rev}\"}}}}{comma}\n"));
        }
        content.push_str("]}.\n");
        fs::write(&path, content)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Some(path)
    } else {
        None
    };

    Ok(DepsReport {
        deps_dir,
        fetched,
        updated,
        cached,
        local,
        lock_file,
        names,
    })
}

fn clone_git(url: &str, target: &Path, git_ref: &GitRef) -> Result<(), String> {
    let mut cmd = Command::new("git");
    cmd.arg("clone").arg("--quiet");
    match git_ref {
        GitRef::Branch(b) | GitRef::Tag(b) => {
            cmd.arg("--branch").arg(b);
        }
        GitRef::Default | GitRef::Rev(_) => {}
    }
    cmd.arg(url).arg(target);
    let out = cmd
        .output()
        .map_err(|e| format!("failed to run git clone for {url}: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git clone {url} failed: {}", stderr.trim()));
    }
    if let GitRef::Rev(rev) = git_ref {
        run_git(target, &["checkout", "--quiet", rev])?;
    }
    Ok(())
}

fn checkout_ref(target: &Path, git_ref: &GitRef) -> Result<(), String> {
    match git_ref {
        GitRef::Default => Ok(()),
        GitRef::Branch(b) => run_git(target, &["checkout", "--quiet", b]),
        GitRef::Tag(t) => run_git(target, &["checkout", "--quiet", t]),
        GitRef::Rev(r) => run_git(target, &["checkout", "--quiet", r]),
    }
}

fn run_git(dir: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run git {:?} in {}: {e}", args, dir.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git {:?} failed: {}", args, stderr.trim()));
    }
    Ok(())
}

fn git_head_rev(dir: &Path) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .map_err(|e| format!("failed to read git HEAD in {}: {e}", dir.display()))?;
    if !out.status.success() {
        return Err(format!("git rev-parse HEAD failed in {}", dir.display()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn load_lock_file(path: &Path) -> Result<BTreeMap<String, (String, String)>, String> {
    let mut out = BTreeMap::new();
    if !path.is_file() {
        return Ok(out);
    }
    let text = fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') || !trimmed.contains("{git,") {
            continue;
        }
        let body = trimmed.trim_start_matches('{').trim_end_matches(',').trim_end_matches('}');
        let Some((name_part, rest)) = body.split_once(',') else { continue };
        let name = name_part.trim();
        let Some(git_pos) = rest.find("{git,") else { continue };
        let after_git = &rest[git_pos + 5..];
        let mut quotes = after_git.split('"');
        let _ = quotes.next();
        let Some(url_raw) = quotes.next() else { continue };
        let _ = quotes.next();
        let Some(rev) = quotes.next() else { continue };
        if !name.is_empty() && !rev.is_empty() {
            let url = url_raw.replace("\\\"", "\"").replace("\\\\", "\\");
            out.insert(name.to_owned(), (url, rev.to_owned()));
        }
    }
    Ok(out)
}
