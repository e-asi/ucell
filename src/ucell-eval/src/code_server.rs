//! Serialized code management for one VM. An image is published only after verification.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};
use ucell_nested_vm::{eval::Program, owned_async, scheduled_actor::Service};
use ucellc_mir::{nested::Signature, sum_layout::Value};
use ucellc_parser::Item;
use ucellc_project::code_path::{self, CodePath};
#[cfg(test)]
#[path = "code_server_tests.rs"]
mod tests;
type Sources = BTreeMap<String, String>;
type Result<T> = std::result::Result<T, String>;
struct Image {
    executable: Program,
    signatures: HashMap<String, Signature>,
    managed: Option<ucellc_parser::Program>,
    dependencies: Vec<String>,
}
struct Server {
    roots: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    package: Option<Arc<Sources>>,
    linked: Arc<[String]>,
    images: BTreeMap<String, Image>,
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
        elements,
    }
}
pub(crate) fn attach(
    service: &Service,
    path: &CodePath,
    root: Option<PathBuf>,
    linked: Arc<[String]>,
    package: Option<Arc<Sources>>,application:Option<(String,String)>,
) -> crate::observer::Registration {
    attach_live(service, path, root, move || linked.clone(), package,application)
}
pub(crate) fn attach_live(
    service: &Service,
    path: &CodePath,
    root: Option<PathBuf>,
    linked: impl Fn() -> Arc<[String]> + Send + Sync + 'static,
    package: Option<Arc<Sources>>,application:Option<(String,String)>,
) -> crate::observer::Registration {
    let linked=Arc::new(linked);
    let mut inventory=crate::observer::Modules::new(linked.clone());inventory.app=application;
    let inventory=Arc::new(inventory);
    let registration = crate::observer::Registration::with_modules(service,package.clone(),inventory.clone());
    let start_observer = registration.starter();
    let path = path.clone();
    let mut server = None;
    service.set_code_handler(move |operation, args, options| {
        if operation == ucellc_async_mir::builtins::OBSERVER_LISTEN {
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
                linked: Default::default(),
                images: BTreeMap::new(),
            });
        }
        let server = server.as_mut().unwrap();
        server.linked = linked();
        let existing=server.images.len();
        let result=server.request(operation, args, options);
        if result.is_ok() && (operation=="std::code::load_file" || server.images.len()!=existing){
            inventory.update(server.images.values().flat_map(|i|i.dependencies.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect());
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
    fn compile(&self, name: &str) -> Result<Image> {
        let (mut ast, exports, dependencies) =
            code_path::library(&self.dirs, self.package.as_deref(), name).map_err(|e| e.0)?;
        let managed = if ast.items.iter().any(|i| {
            matches!(
                i,
                Item::Actor(_) | Item::Function(ucellc_parser::Function { is_async: true, .. })
            )
        }) || ucellc_actor::local_actor::uses_operations(&ast, false)
        {
            // A library need not define main. Check it through the managed compiler without starting an Actor.
            let dummy = ucellc_parser::parse("fn __ucell_code_check(){}")
                .map_err(|_| "invalid module check entry")?;
            ast.items.extend(dummy.items);
            let runtime = crate::Runtime {
                check_only: true,
                ..Default::default()
            };
            crate::asynchronous::check_library(ast.clone(), "__ucell_code_check", &runtime)
                .map_err(diagnostics)?;
            // Metadata functions are pure and can be called without a scheduler or live Actor.
            let mut reflection = ucellc_parser::parse("").map_err(|_| "invalid reflection image")?;
            reflection.items.extend(ast.items.iter().filter(|item| matches!(item, Item::Function(f)
                if ucellc_parser::call_lowering::base_name(&f.name) == "module_info" && f.params.len() <= 1)).cloned());
            Some(std::mem::replace(&mut ast, reflection))
        } else { None };
        let ast = crate::prepare(ast, crate::Mode::Program, false).map_err(diagnostics)?;
        let mir = ucellc_mir::nested::lower(&ast).map_err(|e| e.0)?;
        let signatures = mir
            .iter()
            .filter(|f| exports.contains(&f.name))
            .map(|f| (f.name.clone(), f.signature.clone()))
            .collect();
        let executable = Program::new(mir).map_err(|e| e.to_string())?;
        Ok(Image {
            executable,
            signatures,
            managed,
            dependencies,
        })
    }
    fn request(
        &mut self,
        op: &str,
        args: &[Value],
        options: owned_async::Options,
    ) -> Result<Value> {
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
                .chain(self.images.values().flat_map(|i| &i.dependencies))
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
                            .any(|i| i.dependencies.iter().any(|s| s == name)),
                ))
            }
            "std::code::ensure_loaded"
                if self.linked.iter().any(|s| s == name)
                    || self
                        .images
                        .values()
                        .any(|i| i.dependencies.iter().any(|s| s == name)) =>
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
            self.images.insert(name.to_owned(), image);
        }
        if op != "std::code::apply" {
            return Ok(Value::Text(name.to_owned()));
        }
        let [_, Value::Text(function), Value::Vector { elements, .. }] = args else {
            return Err("apply expects module, function and literal arguments".into());
        };
        let image = &self.images[name];
        if image.managed.is_some() && function != "module_info" {
            return Err("dynamic apply requires a synchronous module".into());
        }
        let program = &image.executable;
        // An overloaded declaration keeps its source name at the apply boundary.
        let overloaded = format!("{function}__ucell_arity_{}", elements.len());
        let symbol = if image.signatures.contains_key(&overloaded) { &overloaded } else { function };
        let sig = image.signatures.get(symbol).ok_or("function is private, generic or missing")?;
        if elements.len() != sig.parameters.len() {
            return Err("incorrect argument count".into());
        }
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
                max_output_bytes: 0,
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
