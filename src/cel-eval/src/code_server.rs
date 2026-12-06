//! Serialized code management for one VM. An image is published only after verification.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
    sync::{atomic::Ordering, Arc},
};
use cel_nested_vm::{eval::Program, owned_async, scheduled_actor::Service};
use celc_mir::{nested::Signature, sum_layout::Value};
use celc_parser::Item;
use celc_project::code_path::{self, CodePath};
#[cfg(test)]
#[path = "code_server_tests.rs"]
mod tests;
type Sources = BTreeMap<String, String>;
type Result<T> = std::result::Result<T, String>;

const MAX_DYNAMIC_SOURCE_BYTES: usize = 256 * 1024;
const MAX_EVAL_SOURCE_BYTES: usize = 64 * 1024;
const MAX_APPLY_OUTPUT_BYTES: usize = 64 * 1024;

struct Image {
    executable: Program,
    signatures: HashMap<String, Signature>,
    exports: Vec<String>,
    managed: Option<celc_parser::Program>,
    dependencies: Vec<String>,
}
impl Image {
    fn resolve_symbol(&self, function: &str, arity: usize) -> Option<(&str, &Signature)> {
        let overloaded = format!("{function}__cel_arity_{arity}");
        if let Some((key, sig)) = self.signatures.get_key_value(&overloaded) {
            return Some((key.as_str(), sig));
        }
        self.signatures
            .get_key_value(function)
            .filter(|(_, sig)| sig.parameters.len() == arity)
            .map(|(key, sig)| (key.as_str(), sig))
    }
}
struct ModuleSlot {
    current: Arc<Image>,
    old: Option<Arc<Image>>,
    generation: u64,
}
struct Server {
    roots: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    package: Option<Arc<Sources>>,
    dynamic_sources: Sources,
    linked: Arc<[String]>,
    images: BTreeMap<String, ModuleSlot>,
}
fn diagnostics(errors: Vec<crate::Diagnostic>) -> String {
    errors
        .into_iter()
        .map(|e| format!("{}: {}", e.code, e.message))
        .collect::<Vec<_>>()
        .join("\n")
}
fn strings(iter: impl Iterator<Item = String>) -> Value {
    let elements = iter.map(Value::Text).collect::<Vec<_>>();
    Value::Vector {
        capacity: elements.len(),
        elements: elements.into(),
    }
}
pub(crate) fn attach(
    service: &Service,
    path: &CodePath,
    root: Option<PathBuf>,
    linked: Arc<[String]>,
    package: Option<Arc<Sources>>,
    application: Option<(String, String)>,
) -> crate::observer::Registration {
    attach_live(service, path, root, move || linked.clone(), package, application)
}
pub(crate) fn attach_live(
    service: &Service,
    path: &CodePath,
    root: Option<PathBuf>,
    linked: impl Fn() -> Arc<[String]> + Send + Sync + 'static,
    package: Option<Arc<Sources>>,
    application: Option<(String, String)>,
) -> crate::observer::Registration {
    let linked = Arc::new(linked);
    let mut inventory = crate::observer::Modules::new(linked.clone());
    inventory.app = application;
    let inventory = Arc::new(inventory);
    let registration =
        crate::observer::Registration::with_modules(service, package.clone(), inventory.clone());
    let start_observer = registration.starter();
    let path = path.clone();
    let mut server = None;
    service.set_code_handler(move |operation, args, options| {
        if operation == celc_async_mir::builtins::OBSERVER_LISTEN {
            let [Value::U64(port)] = args else {
                return Err("Observer expects a port".into());
            };
            let port =
                u16::try_from(*port).map_err(|_| "Observer port must be between 0 and 65535")?;
            return start_observer(port).map(Value::Text);
        }
        if server.is_none() {
            let dirs = path.directories(root.as_deref()).map_err(|e| e.0)?;
            server = Some(Server {
                roots: dirs.clone(),
                dirs,
                package: package.clone(),
                dynamic_sources: BTreeMap::new(),
                linked: Default::default(),
                images: BTreeMap::new(),
            });
        }
        let server = server.as_mut().unwrap();
        server.linked = linked();
        let existing = server.images.len();
        let result = server.request(operation, args, options);
        if result.is_ok()
            && (matches!(operation, "std::code::load_file" | "std::code::load_source")
                || server.images.len() != existing)
        {
            inventory.update(
                server
                    .images
                    .values()
                    .flat_map(|slot| slot.current.dependencies.iter().cloned())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
            );
        }
        result
    });
    registration
}
impl Server {
    fn location(&self, name: &str) -> Result<String> {
        if code_path::bundled(name) {
            return Ok(format!("builtin:{name}"));
        }
        if self.dynamic_sources.contains_key(name) {
            return Ok(format!("dynamic:{name}"));
        }
        if self
            .package
            .as_ref()
            .is_some_and(|pkg| pkg.contains_key(name))
        {
            return Ok(format!("package:{name}"));
        }
        code_path::which(&self.dirs, name)
            .map_err(|e| e.0)?
            .map(|p| p.display().to_string())
            .ok_or_else(|| format!("module not found: {name}"))
    }
    fn build_image(
        &self,
        mut ast: celc_parser::Program,
        exports_set: std::collections::HashSet<String>,
        dependencies: Vec<String>,
    ) -> Result<Image> {
        let managed = if ast.items.iter().any(|i| {
            matches!(
                i,
                Item::Actor(_)
                    | Item::Function(celc_parser::Function { is_async: true, .. })
            )
        }) || celc_actor::local_actor::uses_operations(&ast, false)
        {
            // A library need not define main. Check it through the managed compiler without starting an Actor.
            let dummy = celc_parser::parse("fn __cel_code_check(){}")
                .map_err(|_| "invalid module check entry")?;
            ast.items.extend(dummy.items);
            let runtime = crate::Runtime {
                check_only: true,
                ..Default::default()
            };
            crate::asynchronous::check_library(ast.clone(), "__cel_code_check", &runtime)
                .map_err(diagnostics)?;
            // Metadata functions are pure and can be called without a scheduler or live Actor.
            let mut reflection =
                celc_parser::parse("").map_err(|_| "invalid reflection image")?;
            reflection.items.extend(
                ast.items
                    .iter()
                    .filter(|item| {
                        matches!(item, Item::Function(f)
                            if celc_parser::call_lowering::base_name(&f.name) == "module_info" && f.params.len() <= 1)
                    })
                    .cloned(),
            );
            Some(std::mem::replace(&mut ast, reflection))
        } else {
            None
        };
        let ast = crate::prepare(ast, crate::Mode::Program, false).map_err(diagnostics)?;
        let mir = celc_mir::nested::lower(&ast).map_err(|e| e.0)?;
        let signatures: HashMap<String, Signature> = mir
            .iter()
            .filter(|f| exports_set.contains(&f.name))
            .map(|f| (f.name.clone(), f.signature.clone()))
            .collect();
        let exports: Vec<String> = signatures
            .iter()
            .map(|(sym, sig)| {
                format!(
                    "{}/{}",
                    celc_parser::call_lowering::base_name(sym),
                    sig.parameters.len()
                )
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let executable = Program::new(mir).map_err(|e| e.to_string())?;
        Ok(Image {
            executable,
            signatures,
            exports,
            managed,
            dependencies,
        })
    }
    fn merged_sources(&self, extra: Option<(&str, &str)>) -> Option<Sources> {
        if self.package.is_none() && self.dynamic_sources.is_empty() && extra.is_none() {
            return None;
        }
        let mut sources = self
            .package
            .as_deref()
            .cloned()
            .unwrap_or_default();
        for (k, v) in &self.dynamic_sources {
            sources.insert(k.clone(), v.clone());
        }
        if let Some((name, src)) = extra {
            sources.insert(name.to_owned(), src.to_owned());
        }
        Some(sources)
    }
    fn compile(&self, name: &str) -> Result<Image> {
        let overlay = self.merged_sources(None);
        let (ast, exports, dependencies) =
            code_path::library(&self.dirs, overlay.as_ref(), name).map_err(|e| e.0)?;
        self.build_image(ast, exports, dependencies)
    }
    fn compile_source(&self, name: &str, source: &str) -> Result<Image> {
        if source.len() > MAX_DYNAMIC_SOURCE_BYTES {
            return Err(format!(
                "dynamic module source exceeds {}KiB limit",
                MAX_DYNAMIC_SOURCE_BYTES / 1024
            ));
        }
        if name.is_empty() || code_path::bundled(name) {
            return Err(format!("invalid or reserved module name: {name}"));
        }
        let overlay = self.merged_sources(Some((name, source))).unwrap();
        let (ast, exports, dependencies) =
            code_path::library(&self.dirs, Some(&overlay), name).map_err(|e| e.0)?;
        self.build_image(ast, exports, dependencies)
    }
    fn publish_image(&mut self, name: &str, image: Image) {
        let next = Arc::new(image);
        match self.images.get_mut(name) {
            Some(slot) => {
                slot.old = Some(Arc::clone(&slot.current));
                slot.current = next;
                slot.generation = slot.generation.saturating_add(1);
            }
            None => {
                self.images.insert(
                    name.to_owned(),
                    ModuleSlot {
                        current: next,
                        old: None,
                        generation: 1,
                    },
                );
            }
        }
    }
    fn eval_snippet(&self, source: &str, options: owned_async::Options) -> Result<Value> {
        if source.len() > MAX_EVAL_SOURCE_BYTES {
            return Err(format!(
                "eval source exceeds {}KiB limit",
                MAX_EVAL_SOURCE_BYTES / 1024
            ));
        }
        if options
            .cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
        {
            return Err("eval cancelled".into());
        }
        if options
            .deadline
            .is_some_and(|d| std::time::Instant::now() >= d)
        {
            return Err("eval deadline exceeded".into());
        }
        crate::check_source(source).map_err(diagnostics)?;
        let wrapped = format!("{}{source}\n}}", crate::SNIPPET_PREFIX);
        let offset = crate::SNIPPET_PREFIX.len();
        let context = celc_parser::SourceContext {
            file: "<eval>",
            synthetic_prefix_bytes: offset,
            snippet: true,
        };
        let (ast, _) = celc_parser::parse_source(&wrapped, context, &[], &Default::default())
            .map_err(|errors| {
                errors
                    .into_iter()
                    .map(|e| format!("E_PARSE: {}", e.message))
                    .collect::<Vec<_>>()
                    .join("\n")
            })?;
        if ast.items.iter().any(|item| {
            matches!(
                item,
                Item::Actor(_) | Item::Function(celc_parser::Function { is_async: true, .. })
            )
        }) || celc_actor::local_actor::uses_operations(&ast, false)
        {
            return Err("eval supports pure synchronous expressions only".into());
        }
        let (ast, _) = celc_project::link_standard_snippet(ast).map_err(|e| e.0)?;
        let ast = crate::prepare(ast, crate::Mode::Snippet, false).map_err(diagnostics)?;
        let functions = celc_mir::nested::lower(&ast).map_err(|e| e.0)?;
        let result_shape = functions
            .iter()
            .find(|f| f.name == crate::SNIPPET_ENTRY)
            .and_then(|f| f.signature.result.clone());
        let program = Program::new(functions).map_err(|e| e.to_string())?;
        let outcome = program.run(
            crate::SNIPPET_ENTRY,
            &[],
            crate::Options {
                fuel: options
                    .shared
                    .as_ref()
                    .map_or(options.fuel, |b| options.fuel.min(b.fuel_available())),
                max_depth: options.max_depth,
                max_memory_bytes: options.max_memory_bytes,
                max_output_bytes: options.max_output_bytes.min(MAX_APPLY_OUTPUT_BYTES),
                cancel: options.cancel,
                deadline: options.deadline,
            },
        );
        if let Some(b) = options.shared {
            b.charge(outcome.stats.fuel_used)
                .map_err(|e| format!("{e:?}"))?;
        }
        if let Some(error) = outcome.error {
            return Err(error.to_string());
        }
        match (result_shape.as_ref(), outcome.reply.as_ref()) {
            (Some(shape), Some(value)) => crate::cli::json_result(shape, value).map(Value::Text),
            (None, None) => Ok(Value::Text("null".into())),
            _ => Err("invalid eval return value".into()),
        }
    }
    fn request(
        &mut self,
        op: &str,
        args: &[Value],
        options: owned_async::Options,
    ) -> Result<Value> {
        if op == "std::code::eval" {
            let [Value::Text(source)] = args else {
                return Err("eval expects source string".into());
            };
            return self.eval_snippet(source, options);
        }
        if matches!(
            op,
            "std::code::add_patha" | "std::code::add_pathz" | "std::code::del_path"
        ) {
            let [Value::Text(path)] = args else {
                return Err("expected directory".into());
            };
            let path = std::path::Path::new(path);
            let dir = if path.is_absolute() {
                path.canonicalize().ok()
            } else {
                self.roots
                    .iter()
                    .find_map(|root| root.join(path).canonicalize().ok().filter(|p| p.is_dir()))
            }
            .filter(|p| p.is_dir() && self.roots.iter().any(|root| p.starts_with(root)))
            .ok_or("directory is outside the configured code roots or missing")?;
            let before = self.dirs.len();
            self.dirs.retain(|p| p != &dir);
            match op {
                "std::code::add_patha" => self.dirs.insert(0, dir),
                "std::code::add_pathz" => self.dirs.push(dir),
                _ => return Ok(Value::Bool(before != self.dirs.len())),
            }
            return Ok(Value::Bool(true));
        }
        if op == "std::code::get_path" {
            return Ok(strings(self.dirs.iter().map(|p| p.display().to_string())));
        }
        if op == "std::code::all_loaded" {
            let names = self
                .linked
                .iter()
                .chain(
                    self.images
                        .values()
                        .flat_map(|slot| &slot.current.dependencies),
                )
                .collect::<BTreeSet<_>>();
            return Ok(strings(names.into_iter().cloned()));
        }
        let Some(Value::Text(module)) = args.first() else {
            return Err("expected module name".into());
        };
        let name = code_path::canonical(module);
        match op {
            "std::code::which" => return self.location(name).map(Value::Text),
            "std::code::is_loaded" => {
                return Ok(Value::Bool(
                    self.linked.iter().any(|s| s == name)
                        || self
                            .images
                            .values()
                            .any(|slot| slot.current.dependencies.iter().any(|s| s == name)),
                ))
            }
            "std::code::function_exported" => {
                let [_, Value::Text(function), Value::U64(arity)] = args else {
                    return Err("function_exported expects module, function and arity".into());
                };
                let arity = usize::try_from(*arity).unwrap_or(usize::MAX);
                let found = self
                    .images
                    .get(name)
                    .is_some_and(|slot| slot.current.resolve_symbol(function, arity).is_some());
                return Ok(Value::Bool(found));
            }
            "std::code::exports" => {
                let Some(slot) = self.images.get(name) else {
                    return Err(format!("module not loaded: {name}"));
                };
                return Ok(strings(slot.current.exports.iter().cloned()));
            }
            "std::code::soft_purge" => {
                let Some(slot) = self.images.get_mut(name) else {
                    return Ok(Value::Bool(true));
                };
                if let Some(old) = slot.old.as_ref() {
                    if Arc::strong_count(old) > 1 {
                        return Ok(Value::Bool(false));
                    }
                    slot.old = None;
                }
                return Ok(Value::Bool(true));
            }
            "std::code::load_source" => {
                let [_, Value::Text(source)] = args else {
                    return Err("load_source expects module name and source string".into());
                };
                let image = self.compile_source(name, source)?;
                if options
                    .deadline
                    .is_some_and(|d| std::time::Instant::now() >= d)
                {
                    return Err("module load expired".into());
                }
                self.dynamic_sources.insert(name.to_owned(), source.clone());
                self.publish_image(name, image);
                return Ok(Value::Text(name.to_owned()));
            }
            "std::code::ensure_loaded"
                if self.linked.iter().any(|s| s == name)
                    || self
                        .images
                        .values()
                        .any(|slot| slot.current.dependencies.iter().any(|s| s == name)) =>
            {
                return Ok(Value::Text(name.to_owned()))
            }
            "std::code::ensure_loaded" | "std::code::load_file" | "std::code::apply" => {}
            _ => return Err("unknown code operation".into()),
        }
        if op == "std::code::load_file" || !self.images.contains_key(name) {
            let image = self.compile(name)?;
            if options
                .deadline
                .is_some_and(|d| std::time::Instant::now() >= d)
            {
                return Err("module load expired".into());
            }
            self.publish_image(name, image);
        }
        if op != "std::code::apply" {
            return Ok(Value::Text(name.to_owned()));
        }
        let [_, Value::Text(function), Value::Vector { elements, .. }] = args else {
            return Err("apply expects module, function and literal arguments".into());
        };
        let image = Arc::clone(&self.images[name].current);
        if image.managed.is_some() && function != "module_info" {
            return Err("dynamic apply requires a synchronous module".into());
        }
        let program = &image.executable;
        let (symbol, sig) = image
            .resolve_symbol(function, elements.len())
            .ok_or("function is private, generic, missing or arity differs")?;
        let args = elements
            .iter()
            .zip(&sig.parameters)
            .map(|(source, shape)| match source {
                Value::Text(s) => crate::asynchronous::constant(s, shape).map_err(diagnostics),
                _ => Err("expected constant argument".into()),
            })
            .collect::<Result<Vec<_>>>()?;
        let outcome = program.run(
            symbol,
            &args,
            crate::Options {
                fuel: options
                    .shared
                    .as_ref()
                    .map_or(options.fuel, |b| options.fuel.min(b.fuel_available())),
                max_depth: options.max_depth,
                max_memory_bytes: options.max_memory_bytes,
                max_output_bytes: options
                    .max_output_bytes
                    .max(MAX_APPLY_OUTPUT_BYTES)
                    .min(MAX_APPLY_OUTPUT_BYTES),
                cancel: options.cancel,
                deadline: options.deadline,
            },
        );
        if let Some(b) = options.shared {
            b.charge(outcome.stats.fuel_used)
                .map_err(|e| format!("{e:?}"))?;
        }
        if let Some(error) = outcome.error {
            return Err(error.to_string());
        }
        match (sig.result.as_ref(), outcome.reply.as_ref()) {
            (Some(shape), Some(value)) => crate::cli::json_result(shape, value).map(Value::Text),
            (None, None) => Ok(Value::Text("null".into())),
            _ => Err("invalid return value".into()),
        }
    }
}
