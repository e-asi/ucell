//! Serial sessions backed by typed values, never replayed source.
//! A submission executes against private input snapshots and publishes its
//! complete binding set only after validation and successful completion.
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use ucellc_parser::{Expr, Function, Item, Parameter, Program, Statement, TypeDecl};
use ucellc_mir::sum_layout::{Value, ValueShape};
use crate::{Diagnostic, Execution, Options, Result, MAX_SOURCE_BYTES};

const PREFIX: &str = "__ucell_shell_";
const ENTRY: &str = "__ucell_shell_entry";
const RESULT: &str = "__ucell_shell_result";
#[path="shell_callables.rs"]mod callables;
pub const MAX_BINDINGS: usize = 64;
pub const MAX_DEFINITIONS: usize = 128;

#[derive(Clone, Debug)]
pub struct Config {
    pub options: Options,
    pub request_timeout: Duration,
    /// Validate a transcript with symbolic bindings; never execute its MIR.
    pub check_only: bool,
    /// Offline module source root, read only by explicit load/reload calls.
    pub module_root: PathBuf,
}
impl Default for Config {
    fn default() -> Self {
        Self { options: Options::default(), request_timeout: Duration::from_secs(30), check_only: false, module_root: ".".into() }
    }
}
struct Binding { parameter: Parameter, shape: ValueShape }
enum Definition { Function(Function), Type(TypeDecl) }
struct StoredDefinition { declaration: Definition, source: String }
pub struct Session {
    config: Config,
    bindings: Vec<Binding>,
    values: Vec<Value>,
    definitions: BTreeMap<String, StoredDefinition>,
    stored_bytes: usize,
    modules: Option<ucellc_project::shell::Snapshot>,
    callables: ucellc_async_mir::callables::Registry,
    shared:ucellc_async_mir::shared::Registry,
    shared_backend:Option<ucell_nested_vm::shared_session::Backend>,
}
struct Candidate{program:Program,registry:ucellc_async_mir::callables::Registry,shared:ucellc_async_mir::shared::Registry,backend:Option<ucell_nested_vm::shared_session::Compilation>}
impl Candidate{fn effects(&self)->BTreeMap<String,ucell_nested_vm::async_session::EffectSignature>{self.backend.as_ref().map(|b|b.signatures.clone()).unwrap_or_default()}}
fn error<T>(code: &str, message: impl Into<String>) -> Result<T> {
    Err(vec![Diagnostic::new("shell", code, message)])
}
fn entry(parameters: Vec<Parameter>, body: Vec<Statement>) -> Function {
    Function { name: ENTRY.into(), type_params: Vec::new(), type_bounds: Vec::new(),
        is_async: false, public: false, message_id: None, params: parameters, output: None, body }
}
fn empty_program() -> Program {
    Program { module: None, imports: Vec::new(), types: Vec::new(), items: Vec::new() }
}
fn type_name(declaration: &TypeDecl) -> &str {
    match declaration { TypeDecl::Struct(value) => &value.name, TypeDecl::Enum(value) => &value.name }
}
fn clone_expr(value: Expr) -> Expr {
    Expr::Call { callee: Box::new(Expr::Variable("clone".into())), arguments: vec![value] }
}
fn early_return(body: &[Statement]) -> bool {
    body.iter().any(|statement| match statement {
        Statement::Return(_) => true,
        Statement::Block(body)|Statement::While { body, .. }|Statement::For { body, .. } => early_return(body),
        Statement::If { then_body, else_body, .. } => early_return(then_body) || early_return(else_body),
        Statement::Match { arms, .. } => arms.iter().any(|arm| early_return(&arm.body)),
        _ => false,
    })
}
fn source_check(source: &str) -> Result<bool> {
    crate::check_source(source)?;
    let tokens = ucellc_lexer::tokenize(source).expect("checked lexical input");
    for token in &tokens {
        if matches!(&token.kind, ucellc_lexer::Kind::Ident(name) if name.starts_with("__ucell_")) {
            return error("E_RESERVED", "__ucell_ identifiers are reserved for the compiler");
        }
    }
    if matches!(tokens.first().map(|t|&t.kind),Some(ucellc_lexer::Kind::Ident(n))if n=="fn")&&matches!(tokens.get(1).map(|t|&t.kind),Some(ucellc_lexer::Kind::Symbol("("|"["))){return Ok(false);}
    Ok(tokens.first().is_some_and(|token| matches!(&token.kind,
        ucellc_lexer::Kind::Ident(name) if matches!(name.as_str(), "fn"|"pub"|"struct"|"enum"|"actor"|"async"|"module"|"import"))))
}
fn parse(source: &str, declarations: bool) -> Result<Program> {
    let awaits = ucellc_lexer::tokenize(source).expect("checked lexical input").iter()
        .any(|token| matches!(&token.kind, ucellc_lexer::Kind::Ident(name) if name == "await"));
    let prefix = format!("{}fn {ENTRY}(){{\n", if awaits { "async " } else { "" });
    let wrapped = if declarations { source.to_owned() } else { format!("{prefix}{source}\n}}") };
    ucellc_parser::parse(&wrapped).map_err(|errors| errors.into_iter().map(|error| {
        let offset = if declarations { 0 } else { prefix.len() };
        Diagnostic::source("parse", "E_PARSE", error.message, source,
            error.span.start.saturating_sub(offset)..error.span.end.saturating_sub(offset))
    }).collect())
}
fn has_async(program: &Program) -> bool {
    program.items.iter().any(|item| matches!(item, Item::Function(function) if function.is_async))
}
fn specialize(program: &Program) -> Result<Program> {
    if !program.items.iter().any(|i|matches!(i,Item::Function(f)if !f.type_params.is_empty())){return Ok(program.clone());}
    ucellc_mir::monomorphize::specialize(program)
        .map_err(|error| vec![Diagnostic::new("specialize", "E_SPECIALIZE", error.0)])
}
fn async_entry(program: &mut Program) {
    if let Some(Item::Function(function)) = program.items.iter_mut().find(|item|
        matches!(item, Item::Function(function) if function.name == ENTRY)) {
        function.is_async = true;
    }
}
fn verified(program: Program,effects:BTreeMap<String,ucell_nested_vm::async_session::EffectSignature>) -> Result<()> {
    if has_async(&program) {
        let mut program = specialize(&program)?;
        async_entry(&mut program);
        verified_async_session(program, &[],effects)?;
        return Ok(());
    }
    crate::check_specialized(&program)?;
    let functions = ucellc_mir::nested::lower(&program)
        .map_err(|error| vec![Diagnostic::new("lower", "E_MIR", error.0)])?;
    ucell_nested_vm::eval::Program::new(functions)
        .map_err(|error| vec![Diagnostic::new("verify", error.code(), error.to_string())])?;
    Ok(())
}
enum SessionProgram {
    Synchronous(ucell_nested_vm::eval::SessionProgram),
    Asynchronous(ucell_nested_vm::async_session::Program),
}
impl SessionProgram {
    fn run(&self, parameters: &[Value], options: Options,backend:Option<&mut ucell_nested_vm::shared_session::Backend>) -> ucell_nested_vm::eval::SessionOutcome {
        match self {
            Self::Synchronous(program) => program.run(parameters, options),
            Self::Asynchronous(program) => program.run_with_effects(parameters, options,backend.map(|b|b as &mut dyn ucell_nested_vm::async_session::Effects)),
        }
    }
}
fn verified_async_session(program: Program, bindings: &[Parameter],effects:BTreeMap<String,ucell_nested_vm::async_session::EffectSignature>) -> Result<ucell_nested_vm::async_session::Program> {
    let plan = ucellc_async_mir::session::lower(&program, ENTRY, bindings)
        .map_err(|error| vec![Diagnostic::new("lower", "E_SHELL_ASYNC", error.0)])?;
    ucell_nested_vm::async_session::Program::new_with_effects(plan,effects)
        .map_err(|error| vec![Diagnostic::new("verify", error.code(), error.to_string())])
}
fn verified_session(program: Program, bindings: &[Parameter],effects:BTreeMap<String,ucell_nested_vm::async_session::EffectSignature>) -> Result<SessionProgram> {
    if has_async(&program) {
        return verified_async_session(program, bindings,effects).map(SessionProgram::Asynchronous);
    }
    // submit already specialized before inferring the tail and retained types.
    crate::check_specialized(&program)?;
    let plan = ucellc_mir::nested::session::lower(&program, ENTRY, bindings)
        .map_err(|error| vec![Diagnostic::new("lower", "E_MIR", error.0)])?;
    ucell_nested_vm::eval::SessionProgram::new(plan)
        .map(SessionProgram::Synchronous)
        .map_err(|error| vec![Diagnostic::new("verify", error.code(), error.to_string())])
}

impl Session {
    pub fn new(config: Config) -> Result<Self> {
        if config.options.deadline.is_some() || config.request_timeout.is_zero() ||
            Instant::now().checked_add(config.request_timeout).is_none() {
            return error("E_ARGUMENTS", "Shell requires a positive per-submission timeout, not an absolute deadline");
        }
        if config.options.fuel == 0 || config.options.max_depth == 0 || config.options.max_memory_bytes == 0 || config.options.max_output_bytes == 0 {
            return error("E_ARGUMENTS", "Shell budgets must be positive");
        }
        Ok(Self { config, bindings: Vec::new(), values: Vec::new(), definitions: BTreeMap::new(), stored_bytes: 0, modules: None, callables:Default::default(),shared:Default::default(),shared_backend:None })
    }
    pub fn check_only(&self) -> bool { self.config.check_only }
    /// Metadata only: values are not formatted, cloned, or exposed here.
    pub fn bindings(&self) -> Vec<(&str, &ValueShape)> {
        self.bindings.iter().map(|binding| (binding.parameter.name.as_str(), &binding.shape)).collect()
    }
    pub fn definitions(&self) -> Vec<&str> { self.definitions.keys().filter(|n|!n.starts_with("fn __ucell_lambda_")).map(String::as_str).collect() }
    pub fn modules(&self) -> Vec<&str> { self.modules.as_ref().map_or_else(Vec::new, |modules| modules.modules()) }
    pub fn module_imports(&self) -> &[String] { self.modules.as_ref().map_or(&[], |modules| modules.imports()) }
    /// Source-facing type names for reports. Stored types keep their canonical
    /// nominal identity and are never rewritten from this display projection.
    pub fn display_shape(&self, shape: &ValueShape) -> ValueShape {
        self.display_shape_with(shape,&self.callables,&self.shared)
    }
    fn display_shape_with(&self,shape:&ValueShape,registry:&ucellc_async_mir::callables::Registry,shared:&ucellc_async_mir::shared::Registry)->ValueShape{
        let display = |name: &str| registry.display_name(name).or_else(||shared.display_name(name)).or_else(||self.modules.as_ref().and_then(|modules| modules.display_type(name))).unwrap_or_else(|| name.into());
        match shape {
            ValueShape::Array(child, count) => ValueShape::Array(Box::new(self.display_shape_with(child,registry,shared)), *count),
            ValueShape::Slice(child) => ValueShape::Slice(Box::new(self.display_shape_with(child,registry,shared))),
            ValueShape::Vector(child) => ValueShape::Vector(Box::new(self.display_shape_with(child,registry,shared))),
            ValueShape::Map(child) => ValueShape::Map(Box::new(self.display_shape_with(child,registry,shared))),
            ValueShape::Option(child) => ValueShape::Option(Box::new(self.display_shape_with(child,registry,shared))),
            ValueShape::Result(ok, error) => ValueShape::Result(Box::new(self.display_shape_with(ok,registry,shared)), Box::new(self.display_shape_with(error,registry,shared))),
            ValueShape::Struct { name, fields } => ValueShape::Struct { name: display(name), fields: fields.iter()
                .map(|(name, child)| (name.clone(), self.display_shape_with(child,registry,shared))).collect() },
            ValueShape::Enum { name, variants } => ValueShape::Enum { name: display(name), variants: variants.iter()
                .map(|(name, child)| (name.clone(), child.as_ref().map(|child| self.display_shape_with(child,registry,shared)))).collect() },
            _ => shape.clone(),
        }
    }
    pub fn reset(&mut self) { self.shared_backend=None;self.shared=Default::default();self.bindings.clear(); self.values.clear(); self.definitions.clear(); self.stored_bytes = 0; self.modules = None; self.callables=Default::default(); }
    pub fn shared_stats(&self)->ucell_nested_vm::shared_session::ResourceStats{self.shared_backend.as_ref().map(|b|b.stats()).unwrap_or_default()}
    fn collect_shared(&mut self)->Result<()>{
        if let Some(backend)=self.shared_backend.as_mut(){backend.collect(self.bindings.iter().zip(&self.values).map(|(b,v)|(&b.shape,v))).map_err(|e|vec![Diagnostic::new("shell",e.code(),e.to_string())])?;}
        Ok(())
    }
    fn retain_callables(&mut self,mut registry:ucellc_async_mir::callables::Registry){
        let resources=self.shared_backend.as_ref().map(|b|b.state_shapes()).unwrap_or_default();
        registry.retain_shapes(self.bindings.iter().map(|b|&b.shape).chain(resources.iter()));self.callables=registry;
        self.shared.retain_shapes(self.bindings.iter().map(|b|&b.shape).chain(resources.iter()));
    }
    /// Load an additional direct module import, or replace an existing one.
    /// The whole selected source graph is read and checked as one candidate;
    /// successful publication never executes a module's main or any initializer.
    pub fn load_module(&mut self, module: &str) -> Result<Execution> {
        let mut imports = self.module_imports().to_vec();
        if !imports.iter().any(|name| name == module) { imports.push(module.into()); }
        self.replace_modules(&imports)
    }
    pub fn reload_modules(&mut self) -> Result<Execution> {
        let imports = self.module_imports().to_vec();
        if imports.is_empty() { return error("E_SHELL_MODULES", "no modules loaded; use :load MODULE first"); }
        self.replace_modules(&imports)
    }
    fn replace_modules(&mut self, imports: &[String]) -> Result<Execution> {
        // Once a load succeeds, subsequent reloads use that canonical root.
        let root = self.modules.as_ref().map_or(self.config.module_root.as_path(), |modules| modules.root());
        let candidate = ucellc_project::shell::Snapshot::load(root, imports, &|source| {
            source_check(source).map(|_| ()).map_err(|diagnostics| diagnostics.into_iter()
                .map(|diagnostic| format!("{}: {}", diagnostic.code, diagnostic.message)).collect::<Vec<_>>().join("\n"))
        }).map_err(|error| vec![Diagnostic::new("link", "E_SHELL_MODULE", error.0)])?;
        let mut program = self.program();
        program.items.push(Item::Function(entry(self.bindings.iter().map(|b|b.parameter.clone()).collect(), Vec::new())));
        self.restore_parameters(&mut program);
        let program = candidate.link_shell(&program)
            .map_err(|error| vec![Diagnostic::new("link", "E_SHELL_MODULE", error.0)])?;
        let prepared=self.prepare_candidate(program)?;let bindings=self.validate_bindings(&prepared.program)?;let values=self.remap_values(&bindings);
        let effects=prepared.effects();verified(prepared.program,effects)?;self.shared=prepared.shared;self.publish_callables(prepared.registry,bindings,values);
        self.modules = Some(candidate);
        Ok(Execution { outcome: crate::asynchronous::empty_outcome(), result_type: None, checked_only: true })
    }
    fn link(&self, mut program: Program) -> Result<Program> {
        self.restore_parameters(&mut program);
        match &self.modules {
            Some(modules) => modules.link_shell(&program)
                .map_err(|error| vec![Diagnostic::new("link", "E_SHELL_MODULE", error.0)]),
            None => Ok(program),
        }
    }
    fn restore_parameters(&self,program:&mut Program){for item in &mut program.items{if let Item::Function(f)=item{for p in &mut f.params{p.ty=self.callables.restore(&self.shared.restore(&p.ty));}}}}
    fn prepare_candidate(&self,program:Program)->Result<Candidate>{
        let mut prepared=ucellc_async_mir::callables::prepare_registered(&program,&self.callables).map_err(|e|vec![Diagnostic::new("type","E_SHELL_CALLABLE",e.0)])?;
        if ucellc_async_mir::shared::needed(&prepared.program){
            let (program,mut shared)=ucellc_async_mir::shared::expand_registered(&prepared.program).map_err(|e|vec![Diagnostic::new("type","E_SHELL_SHARED",e.0)])?;
            shared.merge(&self.shared);
            let local=ucellc_actor::local_actor::prepare_shared_session(&program).map_err(|e|vec![Diagnostic::new("type","E_SHELL_SHARED",e.0)])?;
            let backend=ucell_nested_vm::shared_session::Compilation::compile(&local).map_err(|e|vec![Diagnostic::new("shell",e.code(),e.to_string())])?;
            if let Some(current)=&self.shared_backend{current.validate(&backend).map_err(|e|vec![Diagnostic::new("shell","E_SHELL_TYPE_CHANGE",e.to_string())])?;}
            let mut program=local.program().clone();
            program.items.retain(|item|matches!(item,Item::Function(f)if !ucellc_async_mir::builtins::is_local_actor(&f.name)||ucellc_async_mir::shared::external(&f.name)));
            return Ok(Candidate{program,registry:prepared.registry,shared,backend:Some(backend)});
        }
        ucellc_actor::local_actor::infer_suspension(&mut prepared.program).map_err(|e|vec![Diagnostic::new("type","E_SHELL_EFFECT",e.0)])?;
        Ok(Candidate{program:prepared.program,registry:prepared.registry,shared:self.shared.clone(),backend:None})
    }
    fn validate_bindings(&self, program: &Program) -> Result<Vec<Binding>> {
        let mut result=vec![];
        for binding in &self.bindings {
            let shape=ValueShape::parse_with_defs(&binding.parameter.ty,&program.types).ok();
            if !shape.as_ref().is_some_and(|shape|callables::compatible(&binding.shape,shape)) {
                return error("E_SHELL_TYPE_CHANGE", format!("definition changes saved binding '{}' type; use :drop {} or :reset before replacing its type",
                    binding.parameter.name, binding.parameter.name));
            }
            result.push(Binding{parameter:binding.parameter.clone(),shape:shape.unwrap()});
        }
        Ok(result)
    }
    fn remap_values(&self,bindings:&[Binding])->Vec<Value>{
        self.values.iter().zip(self.bindings.iter().zip(bindings)).map(|(v,(a,b))|callables::remap(v,&a.shape,&b.shape)).collect()
    }
    fn publish_callables(&mut self,registry:ucellc_async_mir::callables::Registry,bindings:Vec<Binding>,values:Vec<Value>){
        self.bindings=bindings;self.values=values;self.retain_callables(registry);
    }
    fn prune_anonymous(&mut self){
        fn expr(e:&Expr,names:&mut Vec<String>){match e{
            Expr::Variable(n)if ucellc_parser::is_anonymous_name(n)=>names.push(n.clone()),
            Expr::Call{callee,arguments}=>{expr(callee,names);for a in arguments{expr(a,names);}},
            Expr::Unary{operand,..}|Expr::Group(operand)|Expr::Field{base:operand,..}=>expr(operand,names),
            Expr::Binary{left,right,..}|Expr::Index{base:left,index:right}=>{expr(left,names);expr(right,names);},
            Expr::Record{fields,..}=>for(_,e)in fields{expr(e,names);},Expr::Array(v)=>for e in v{expr(e,names);},
            Expr::Slice{base,start,end}=>{expr(base,names);for e in start.iter().chain(end){expr(e,names);}},
            _=>for e in ucellc_parser::comprehension::children(e){expr(e,names);},
        }}
        fn body(b:&[ucellc_parser::Statement],names:&mut Vec<String>){use ucellc_parser::Statement as S;for s in b{match s{
            S::Let{value,..}|S::Expr(value)|S::Return(Some(value))=>expr(value,names),S::Block(b)=>body(b,names),
            S::For{iterable,body:b,..}=>{expr(iterable,names);body(b,names);},S::While{condition,body:b}=>{expr(condition,names);body(b,names);},
            S::If{condition,then_body,else_body}=>{expr(condition,names);body(then_body,names);body(else_body,names);},
            S::Match{scrutinee,arms}=>{expr(scrutinee,names);for a in arms{body(&a.body,names);}},_=>{},
        }}}
        let mut pending=self.callables.targets();for d in self.definitions.values(){if let Definition::Function(f)=&d.declaration{if !ucellc_parser::is_anonymous_name(&f.name){body(&f.body,&mut pending);}}}
        let mut live=BTreeSet::new();while let Some(n)=pending.pop(){if live.insert(n.clone()){if let Some(d)=self.definitions.get(&format!("fn {n}")){if let Definition::Function(f)=&d.declaration{body(&f.body,&mut pending);}}}}
        self.definitions.retain(|_,d|!matches!(&d.declaration,Definition::Function(f)if ucellc_parser::is_anonymous_name(&f.name)&&!live.contains(&f.name)));
    }
    pub fn drop_binding(&mut self, name: &str) -> bool {
        let Some(index) = self.bindings.iter().position(|binding| binding.parameter.name == name) else { return false; };
        self.bindings.remove(index);
        if !self.config.check_only { self.stored_bytes -= value_bytes(&self.values.remove(index)).expect("validated binding size"); }
        // All cell operations have settled before a submission returns.
        self.collect_shared().expect("validated Shared state");self.retain_callables(self.callables.clone());self.prune_anonymous();true
    }
    fn program(&self) -> Program {
        let mut program = empty_program();
        for definition in self.definitions.values() {
            match &definition.declaration {
                Definition::Function(function) => program.items.push(Item::Function(function.clone())),
                Definition::Type(declaration) => program.types.push(declaration.clone()),
            }
        }
        program
    }
    pub fn submit(&mut self, source: &str) -> Result<Execution> {
        let declarations = source_check(source)?;
        let parsed = parse(source, declarations)?;
        if declarations { return self.define(source, parsed); }
        let mut function=None;let mut pending_lambdas=BTreeMap::new();
        for item in parsed.items{match item{
            Item::Function(f)if f.name==ENTRY=>{if function.replace(f).is_some(){return error("E_SHELL_INPUT","duplicate Shell entry");}},
            Item::Function(f)if ucellc_parser::is_anonymous_name(&f.name)=>{let key=format!("fn {}",f.name);if let Some(old)=self.definitions.get(&key){if !matches!(&old.declaration,Definition::Function(old)if *old==f){return error("E_SHELL_DEFINITION","anonymous identity collision");}}else{pending_lambdas.insert(key,StoredDefinition{declaration:Definition::Function(f),source:source.into()});}},
            _=>return error("E_SHELL_INPUT","expected a Shell snippet"),
        }}
        let Some(mut function)=function else{return error("E_SHELL_INPUT","missing Shell entry");};
        if self.definitions.len()+pending_lambdas.len()>MAX_DEFINITIONS{return error("E_SHELL_LIMIT","too many definitions including anonymous helpers");}
        if !parsed.types.is_empty() || parsed.module.is_some() || !parsed.imports.is_empty() || function.name != ENTRY {
            return error("E_SHELL_INPUT", "submit declarations separately from statements");
        }
        if early_return(&function.body) {
            return error("E_SHELL_RETURN", "use a final expression in Shell snippets; return is allowed inside defined functions");
        }
        let source_bytes = self.definitions.values().map(|definition| definition.source.len()).sum::<usize>();
        if source_bytes.saturating_add(source.len()) > MAX_SOURCE_BYTES {
            return error("E_SOURCE_LIMIT", "active declarations and submission exceed 64 KiB");
        }
        let mut combined = self.definitions.values().map(|definition| definition.source.as_str()).collect::<Vec<_>>().join("\n");
        combined.push('\n'); combined.push_str(source);
        crate::check_source(&combined)?;
        function.params = self.bindings.iter().map(|binding| binding.parameter.clone()).collect();
        let mut program = self.program();
        for definition in pending_lambdas.values(){if let Definition::Function(f)=&definition.declaration{program.items.push(Item::Function(f.clone()));}}
        program.items.push(Item::Function(function));
        let program = self.link(program)?;
        let prepared=self.prepare_candidate(program)?;let incoming=self.validate_bindings(&prepared.program)?;let incoming_values=self.remap_values(&incoming);
        let effects=prepared.effects();let candidate_registry=prepared.registry;let mut program = specialize(&prepared.program)?;
        let asynchronous = has_async(&program);
        let inference = if asynchronous {
            async_entry(&mut program);
            let typed = ucellc_async_mir::builtins::inject(&program)
                .map_err(|error| vec![Diagnostic::new("type", "E_BUILTIN", error.0)])?;
            ucellc_hir::infer_async_shell(&typed, ENTRY)
        } else { ucellc_hir::infer_shell(&program, ENTRY) };
        let (output, parameters) = inference
            .map_err(|errors| errors.into_iter().map(|error| Diagnostic::new("type", error.code, error.message)).collect::<Vec<_>>())?;
        if parameters.len() > MAX_BINDINGS { return error("E_SHELL_LIMIT", "Shell retains at most 64 bindings"); }
        let output_shape = output.as_ref().map(|ty| ValueShape::parse_with_defs(ty, &program.types))
            .transpose().map_err(|error| vec![Diagnostic::new("type", "E_SHELL_TYPE", error.0)])?;
        let displayed_output=output_shape.as_ref().map(|s|self.display_shape_with(s,&candidate_registry,&prepared.shared));
        let shapes = parameters.iter().map(|parameter| ValueShape::parse_with_defs(&parameter.ty, &program.types))
            .collect::<std::result::Result<Vec<_>, _>>().map_err(|error| vec![Diagnostic::new("type", "E_SHELL_TYPE", error.0)])?;
        let function = program.items.iter_mut().find_map(|item| match item {
            Item::Function(function) if function.name == ENTRY => Some(function), _ => None,
        }).expect("specialized entry");
        if asynchronous {
            // Segments need exact types for values crossing an await. Infer
            // user root lets first, then write those types into the owned AST.
            for statement in &mut function.body {
                if let Statement::Let { name, ty, .. } = statement {
                    if ty.is_none() {
                        *ty = parameters.iter().find(|parameter| &parameter.name == name).map(|parameter| parameter.ty.clone());
                    }
                }
            }
        }
        // Clone a directly displayed Owned value before capturing the bindings.
        // A helper consuming a binding still requires the user's explicit clone.
        if let Some(ty) = &output {
            let Some(Statement::Expr(value)) = function.body.pop() else {
                return error("E_SHELL_INPUT", "expected a final expression");
            };
            // Awaiting expressions produce a fresh result. Keep their control
            // structure visible to lowering instead of nesting it in clone().
            let value = if asynchronous && ucellc_async_mir::control::has_await(&value) { value } else { clone_expr(value) };
            function.body.push(Statement::Let { name: RESULT.into(), ty: Some(ty.clone()), value });
        }
        // Each retained value is an independently typed local, not a field in
        // a synthetic native struct. These reads also make ordinary ownership
        // checking reject a binding consumed earlier in the submission.
        let captures = parameters.iter().enumerate().map(|(index, parameter)| Parameter {
            name: format!("{PREFIX}binding_{index}"), ty: parameter.ty.clone(),
        }).collect::<Vec<_>>();
        for (parameter, capture) in parameters.iter().zip(&captures) {
            function.body.push(Statement::Let { name: capture.name.clone(), ty: Some(capture.ty.clone()),
                value: clone_expr(Expr::Variable(parameter.name.clone())) });
        }
        function.output = output;
        function.body.push(Statement::Return(output_shape.as_ref().map(|_| Expr::Variable(RESULT.into()))));
        let executable = verified_session(program, &captures,effects)?;
        if self.config.check_only {
            self.bindings = parameters.into_iter().zip(shapes).map(|(parameter, shape)| Binding { parameter, shape }).collect();
            self.shared=prepared.shared;self.retain_callables(candidate_registry);
            self.definitions.extend(pending_lambdas);
            self.prune_anonymous();
            return Ok(Execution { outcome: crate::asynchronous::empty_outcome(), result_type: displayed_output, checked_only: true });
        }
        let mut options = self.config.options.clone();
        options.deadline = Some(Instant::now().checked_add(self.config.request_timeout).ok_or_else(|| vec![
            Diagnostic::new("shell", "E_ARGUMENTS", "per-submission timeout is too large")])?);
        // Old committed values remain alive during execution and count against
        // the memory allowance in addition to VM arguments/registers/results.
        options.max_memory_bytes = options.max_memory_bytes.saturating_sub(self.stored_bytes);
        let deadline = options.deadline;
        if let Some(compilation)=prepared.backend{
            if let Some(backend)=self.shared_backend.as_mut(){backend.install(compilation)}else{ucell_nested_vm::shared_session::Backend::new(compilation).map(|backend|self.shared_backend=Some(backend))}
                .map_err(|e|vec![Diagnostic::new("shell",e.code(),e.to_string())])?;
        }
        self.shared=prepared.shared;
        let resource_bytes=if asynchronous{0}else{self.shared_stats().retained_bytes};
        options.max_memory_bytes=options.max_memory_bytes.saturating_sub(resource_bytes);
        let returned = executable.run(&incoming_values, options,self.shared_backend.as_mut());
        let mut outcome = returned.outcome;
        outcome.stats.peak_memory_bytes = outcome.stats.peak_memory_bytes.saturating_add(self.stored_bytes).saturating_add(resource_bytes);
        if outcome.error.is_none() {
            if returned.bindings.len() != parameters.len() {
                return error("E_SHELL_STATE", "Shell binding count mismatch");
            }
            let mut values = returned.bindings.into_iter();
            let mut candidate = Vec::new();
            let mut candidate_values = Vec::new();
            let mut stored_bytes = 0usize;
            for (parameter, shape) in parameters.into_iter().zip(shapes) {
                let value = values.next().expect("validated result count");
                // The selected session executor already validated this value against the
                // independently typed return slot under its return budget.
                stored_bytes = stored_bytes.checked_add(value_bytes(&value)?).ok_or_else(|| vec![
                    Diagnostic::new("shell", "E_MEMORY", "Shell binding storage overflow")])?;
                candidate.push(Binding { parameter, shape });
                candidate_values.push(value);
            }
            let failure = if self.config.options.cancel.as_ref().is_some_and(|cancel|
                cancel.load(std::sync::atomic::Ordering::Acquire)) {
                Some(ucell_nested_vm::eval::Error::Cancelled)
            } else if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                Some(ucell_nested_vm::eval::Error::DeadlineExceeded)
            } else if stored_bytes.saturating_add(self.shared_stats().retained_bytes) > self.config.options.max_memory_bytes {
                Some(ucell_nested_vm::eval::Error::MemoryExceeded)
            } else { None };
            if let Some(error) = failure {
                outcome.error = Some(error);
                outcome.reply = None;
            } else {
                self.bindings = candidate;
                self.values = candidate_values;
                self.stored_bytes = stored_bytes;
            }
        }
        self.collect_shared()?;
        // Shared effects already committed to a reachable cell also retain
        // their callable recipes, even when the surrounding snippet failed.
        self.retain_callables(candidate_registry);
        self.definitions.extend(pending_lambdas);self.prune_anonymous();
        Ok(Execution { outcome, result_type: displayed_output, checked_only: false })
    }
    fn define(&mut self, source: &str, parsed: Program) -> Result<Execution> {
        if parsed.module.is_some() || !parsed.imports.is_empty() || parsed.items.iter().any(|item|
            !matches!(item, Item::Function(_))) {
            return error("E_SHELL_PROFILE", "submit fn/async fn, structs and enums; load modules with :load, and use run/serve for Actor code");
        }
        let mut additions = BTreeMap::new();
        for declaration in parsed.types {
            let key = format!("type {}", type_name(&declaration));
            if additions.insert(key, StoredDefinition { declaration: Definition::Type(declaration), source: source.into() }).is_some() {
                return error("E_SHELL_DEFINITION", "duplicate type in submission");
            }
        }
        for item in parsed.items {
            let Item::Function(function) = item else { unreachable!() };
            let key = format!("fn {}", function.name);
            if additions.insert(key, StoredDefinition { declaration: Definition::Function(function), source: source.into() }).is_some() {
                return error("E_SHELL_DEFINITION", "duplicate function in submission");
            }
        }
        let keys = self.definitions.keys().chain(additions.keys()).collect::<BTreeSet<_>>();
        if keys.len() > MAX_DEFINITIONS { return error("E_SHELL_LIMIT", "Shell retains at most 128 definitions"); }
        let mut program = empty_program();
        let mut combined = String::new();
        for key in keys {
            let definition = additions.get(key).unwrap_or_else(|| &self.definitions[key]);
            combined.push_str(&definition.source); combined.push('\n');
            if combined.len() > MAX_SOURCE_BYTES { return error("E_SOURCE_LIMIT", "active declaration source exceeds 64 KiB"); }
            match &definition.declaration {
                Definition::Function(function) => program.items.push(Item::Function(function.clone())),
                Definition::Type(declaration) => program.types.push(declaration.clone()),
            }
        }
        crate::check_source(&combined)?;
        program.items.push(Item::Function(entry(self.bindings.iter().map(|b|b.parameter.clone()).collect(), Vec::new())));
        let program = self.link(program)?;
        let prepared=self.prepare_candidate(program)?;let bindings=self.validate_bindings(&prepared.program)?;let values=self.remap_values(&bindings);
        let effects=prepared.effects();verified(prepared.program,effects)?;self.shared=prepared.shared;self.publish_callables(prepared.registry,bindings,values);
        self.definitions.extend(additions);
        self.prune_anonymous();
        Ok(Execution { outcome: crate::asynchronous::empty_outcome(), result_type: None, checked_only: self.config.check_only })
    }
}

// Conservative logical storage of the retained tree, including Vec capacity.
// This is an in-process budget, not an allocator/RSS sandbox.
fn value_bytes(value: &Value) -> Result<usize> {
    let overflow = || vec![Diagnostic::new("shell", "E_MEMORY", "Shell value storage overflow")];
    let mut total = std::mem::size_of::<Value>();
    let mut add = |bytes: usize| -> Result<()> { total = total.checked_add(bytes).ok_or_else(overflow)?; Ok(()) };
    match value {
        Value::Text(text) => add(text.capacity())?, Value::Bytes(bytes) => add(bytes.capacity())?,
        Value::Array(values)|Value::Slice(values)|Value::Record(values)|Value::Vector { elements: values, .. } => {
            let capacity = match value { Value::Vector { capacity, .. } => (*capacity).max(values.capacity()), _ => values.capacity() };
            add(capacity.checked_mul(std::mem::size_of::<Value>()).ok_or_else(overflow)?)?;
            for child in values { add(value_bytes(child)? - std::mem::size_of::<Value>())?; }
        }
        Value::Map(entries) => {
            add(entries.capacity().checked_mul(std::mem::size_of::<(Value, Value)>()).ok_or_else(overflow)?)?;
            for (key, value) in entries { add(value_bytes(key)? + value_bytes(value)? - std::mem::size_of::<(Value, Value)>())?; }
        }
        Value::Some(child)|Value::Ok(child)|Value::Err(child)|Value::Variant { payload: Some(child), .. } => add(value_bytes(child)?)?,
        _ => {},
    }
    Ok(total)
}
