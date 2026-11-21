//! Closed-world, typed named-function values. Defunctionalization happens
//! before effect inference, so selected targets use the ordinary implicit
//! suspension and native continuation protocol. No code pointer enters a frame.
use crate::control::hints::{child, plain, Hints};
use crate::{fail, Error, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use ucellc_parser::{
    self as ast, Expr, Function, Item, Parameter, Program, Statement, Type, TypeDecl, VOID_TYPE,
};

const PREFIX: &str = "__ucell_callable_";
#[path = "callable_registry.rs"]
mod registry;
pub use registry::{prepare_registered, Prepared, Registry};
fn bare(e: &Expr) -> &Expr {
    if let Expr::Group(e) = e {
        bare(e)
    } else {
        e
    }
}
fn key(t: &Type) -> String {
    format!(
        "{}<{}>",
        match t.name.as_str() {
            "string" | "Text" => "String",
            // Keep the existing identity of callable layouts in stored state.
            VOID_TYPE => "unit",
            name => name,
        },
        t.arguments.iter().map(key).collect::<Vec<_>>().join(",")
    )
}
fn signature(f: &Function) -> Type {
    Type {
        name: "Fn".into(),
        arguments: f
            .params
            .iter()
            .map(|p| p.ty.clone())
            .chain(std::iter::once(
                f.output.clone().unwrap_or_else(|| plain(VOID_TYPE)),
            ))
            .collect(),
    }
}
fn concrete(t: &Type, parameters: &[String]) -> Result<()> {
    fn variable(t: &Type, parameters: &[String]) -> bool {
        parameters.contains(&t.name) || t.arguments.iter().any(|t| variable(t, parameters))
    }
    if t.name == "Fn" && variable(t, parameters) {
        return fail("Fn signatures must be concrete; use a concrete higher-order wrapper before taking a function reference");
    }
    for t in &t.arguments {
        concrete(t, parameters)?;
    }
    Ok(())
}
fn identity(t: &Type) -> String {
    let hash = Sha256::digest(key(t).as_bytes());
    format!(
        "{PREFIX}{}",
        hash[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}
fn function<'a>(p: &'a Program, name: &str) -> Result<&'a Function> {
    let f = p
        .items
        .iter()
        .find_map(|i| match i {
            Item::Function(f) if f.name == name => Some(f),
            _ => None,
        })
        .ok_or_else(|| Error(format!("fn_ref requires a declared named function: {name}")))?;
    if !f.type_params.is_empty() {
        return fail("fn_ref of a generic template requires a concrete wrapper function");
    }
    Ok(f)
}
#[derive(Clone)]
struct Target {
    name: String,
    captures: Vec<Type>,
    variant: String,
}
fn target_key(name: &str, count: usize) -> String {
    format!("{name}#{count}")
}
fn residual(f: &Function, count: usize) -> Result<Type> {
    if count > f.params.len() {
        return fail("fn_ref has more captures than the function has parameters");
    }
    let mut ty = signature(f);
    ty.arguments.drain(..count);
    Ok(ty)
}
#[derive(Clone, Default)]
struct Groups(BTreeMap<String, (Type, BTreeMap<String, Target>)>);
impl Groups {
    fn ty(&mut self, t: &Type) -> Result<()> {
        if t.name.starts_with(PREFIX) {
            return fail("callable compiler identifiers are reserved");
        }
        for arg in &t.arguments {
            self.ty(arg)?;
        }
        if t.name == "Fn" {
            let Some((output, parameters)) = t.arguments.split_last() else {
                return fail("Fn requires parameter types followed by a return type; Fn<void> has no parameters");
            };
            if parameters.iter().any(|ty| ty.name == VOID_TYPE) {
                return fail("void can only be used as a return type");
            }
            if output.name == VOID_TYPE && !output.arguments.is_empty() {
                return fail("void takes no type arguments");
            }
            if self.0.len() >= 128 && !self.0.contains_key(&key(t)) {
                return fail("program exceeds 128 callable signatures");
            }
            self.0
                .entry(key(t))
                .or_insert_with(|| (t.clone(), BTreeMap::new()));
        }
        Ok(())
    }
    fn expr(&mut self, e: &Expr, p: &Program) -> Result<()> {
        if let Expr::Case { scrutinee, arms } = e {
            self.expr(scrutinee, p)?;
            for arm in arms { self.body(&arm.body, p)?; }
            return Ok(());
        }
        if let Expr::Call { callee, arguments } = e {
            if matches!(bare(callee),Expr::Variable(n) if n=="fn_ref") {
                let Some((target, captures)) = arguments.split_first() else {
                    return fail(
                        "fn_ref expects a named function followed by optional captured arguments",
                    );
                };
                let Expr::Variable(name) = bare(target) else {
                    return fail("fn_ref expects a named function, without calling it");
                };
                let f = function(p, name)?;
                let ty = residual(f, captures.len())?;
                self.ty(&ty)?;
                let targets = &mut self.0.get_mut(&key(&ty)).unwrap().1;
                if targets.len() >= 64 && !targets.contains_key(name) {
                    return fail("callable signature exceeds 64 named targets");
                }
                // Variant identity is derived from its target, never a pointer
                // or a traversal ordinal. Layout changes remain schema checked.
                let captures = f.params[..captures.len()]
                    .iter()
                    .map(|p| p.ty.clone())
                    .collect::<Vec<_>>();
                let target_key = target_key(name, captures.len());
                let hash = Sha256::digest(
                    format!(
                        "{target_key}:{}",
                        captures.iter().map(key).collect::<Vec<_>>().join(",")
                    )
                    .as_bytes(),
                );
                let variant = format!(
                    "Target{}",
                    hash[..10]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                );
                targets.insert(
                    target_key,
                    Target {
                        name: name.clone(),
                        captures,
                        variant,
                    },
                );
            }
        }
        if matches!(e,Expr::Variable(n)if n.starts_with(PREFIX)) {
            return fail("callable compiler identifiers are reserved");
        }
        for e in children(e) {
            self.expr(e, p)?;
        }
        Ok(())
    }
    fn body(&mut self, body: &[Statement], p: &Program) -> Result<()> {
        for s in body {
            match s {
                Statement::Let { name, ty, value } => {
                    reserved(name)?;
                    if let Some(t) = ty {
                        self.ty(t)?;
                    }
                    self.expr(value, p)?;
                }
                Statement::Return(Some(e)) | Statement::Expr(e) => self.expr(e, p)?,
                Statement::Block(b) => self.body(b, p)?,
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    self.expr(condition, p)?;
                    self.body(then_body, p)?;
                    self.body(else_body, p)?;
                }
                Statement::While { condition, body } => {
                    self.expr(condition, p)?;
                    self.body(body, p)?;
                }
                Statement::For {
                    name,
                    iterable,
                    body,
                } => {
                    reserved(name)?;
                    self.expr(iterable, p)?;
                    self.body(body, p)?;
                }
                Statement::Match { scrutinee, arms } => {
                    self.expr(scrutinee, p)?;
                    for a in arms {
                        if let ast::Pattern::Variant {
                            binding: Some(n), ..
                        } = &a.pattern
                        {
                            reserved(n)?;
                        }
                        self.body(&a.body, p)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn mapped(t: &Type) -> Type {
        if t.name == "Fn" {
            plain(&identity(t))
        } else {
            Type {
                name: t.name.clone(),
                arguments: t.arguments.iter().map(Groups::mapped).collect(),
            }
        }
    }
}
fn reserved(n: &str) -> Result<()> {
    if n.starts_with(PREFIX) || matches!(n, "Fn" | "fn_ref") {
        fail("reserved callable identifier")
    } else {
        Ok(())
    }
}
fn children(e: &Expr) -> Vec<&Expr> {
    match e {
        Expr::Call { callee, arguments } => {
            std::iter::once(callee.as_ref()).chain(arguments).collect()
        }
        Expr::Unary { operand, .. } | Expr::Group(operand) | Expr::Field { base: operand, .. } => {
            vec![operand]
        }
        Expr::Binary { left, right, .. }
        | Expr::Index {
            base: left,
            index: right,
        } => vec![left, right],
        Expr::Slice { base, start, end } => std::iter::once(base.as_ref())
            .chain(start.iter().chain(end).map(Box::as_ref))
            .collect(),
        Expr::Record { fields, .. } => fields.iter().map(|(_, v)| v).collect(),
        Expr::Array(v) => v.iter().collect(),
        _ => ast::comprehension::children(e),
    }
}
struct Rewrite<'a> {
    groups: &'a Groups,
    hints: Hints<'a>,
}
impl Rewrite<'_> {
    fn expr(&mut self, e: &Expr) -> Result<Expr> {
        if let Expr::Case { scrutinee, arms } = e {
            let ty = self.hints.ty(scrutinee, None);
            let scrutinee = Box::new(self.expr(scrutinee)?);
            return Ok(Expr::Case { scrutinee, arms: self.arms(arms, ty.as_ref())? });
        }
        if let Expr::Call { callee, arguments } = e {
            if matches!(bare(callee),Expr::Variable(n)if n=="fn_ref") {
                let Expr::Variable(target) = bare(&arguments[0]) else {
                    unreachable!()
                };
                let ty = residual(function(self.hints.program, target)?, arguments.len() - 1)?;
                let target = &self.groups.0[&key(&ty)].1[&target_key(target, arguments.len() - 1)];
                let variant = format!("{}::{}", identity(&ty), target.variant);
                if target.captures.is_empty() {
                    return Ok(Expr::Variable(variant));
                }
                let fields = arguments[1..]
                    .iter()
                    .enumerate()
                    .map(|(i, e)| Ok((format!("capture{i}"), self.expr(e)?)))
                    .collect::<Result<_>>()?;
                return Ok(Expr::Call {
                    callee: Box::new(Expr::Variable(variant)),
                    arguments: vec![Expr::Record {
                        name: format!("{}_{}_env", identity(&ty), target.variant),
                        fields,
                    }],
                });
            }
            let ty = self.hints.ty(callee, None);
            if let Some(ty) = ty.filter(|t| t.name == "Fn") {
                // Fn is reusable: invocation reads its immutable environment.
                // Creation still moves Owned captures; users clone explicitly
                // when the original source binding must remain available.
                let mut values = vec![Expr::Call {
                    callee: Box::new(Expr::Variable("clone".into())),
                    arguments: vec![self.expr(callee)?],
                }];
                values.extend(
                    arguments
                        .iter()
                        .map(|e| self.expr(e))
                        .collect::<Result<Vec<_>>>()?,
                );
                return Ok(Expr::Call {
                    callee: Box::new(Expr::Variable(format!("{}_invoke", identity(&ty)))),
                    arguments: values,
                });
            }
            return Ok(Expr::Call {
                callee: Box::new(self.expr(callee)?),
                arguments: arguments
                    .iter()
                    .map(|e| self.expr(e))
                    .collect::<Result<_>>()?,
            });
        }
        if let Expr::Comprehension { output, qualifiers } = e {
            let old = self.hints.locals.clone();
            let mut rewritten = vec![];
            for q in qualifiers {
                rewritten.push(match q {
                    ast::Qualifier::Generate { name, iterable } => {
                        let ty = child(self.hints.ty(iterable, None).as_ref(), 0);
                        let iterable = self.expr(iterable)?;
                        if let Some(t) = ty {
                            self.hints.locals.insert(name.clone(), t);
                        }
                        ast::Qualifier::Generate {
                            name: name.clone(),
                            iterable,
                        }
                    }
                    ast::Qualifier::BinaryGenerate { name, iterable } => {
                        let iterable = self.expr(iterable)?;
                        self.hints.locals.insert(name.clone(), plain("u64"));
                        ast::Qualifier::BinaryGenerate {
                            name: name.clone(),
                            iterable,
                        }
                    }
                    ast::Qualifier::MapGenerate {
                        key,
                        value,
                        iterable,
                    } => {
                        let ty = self.hints.ty(iterable, None);
                        let iterable = self.expr(iterable)?;
                        if let Some(t) = child(ty.as_ref(), 0) {
                            self.hints.locals.insert(key.clone(), t);
                        }
                        if let Some(t) = child(ty.as_ref(), 1) {
                            self.hints.locals.insert(value.clone(), t);
                        }
                        ast::Qualifier::MapGenerate {
                            key: key.clone(),
                            value: value.clone(),
                            iterable,
                        }
                    }
                    ast::Qualifier::Filter(e) => ast::Qualifier::Filter(self.expr(e)?),
                });
            }
            let output = match output {
                ast::ComprehensionOutput::List(e) => {
                    ast::ComprehensionOutput::List(Box::new(self.expr(e)?))
                }
                ast::ComprehensionOutput::Map { key, value } => ast::ComprehensionOutput::Map {
                    key: Box::new(self.expr(key)?),
                    value: Box::new(self.expr(value)?),
                },
                ast::ComprehensionOutput::Binary(v) => ast::ComprehensionOutput::Binary(
                    v.iter().map(|e| self.expr(e)).collect::<Result<_>>()?,
                ),
            };
            self.hints.locals = old;
            return Ok(Expr::Comprehension {
                output,
                qualifiers: rewritten,
            });
        }
        if let Some(e) = ast::comprehension::map_children(e, &mut |e| self.expr(e)) {
            return e;
        }
        Ok(match e {
            Expr::Unary { operator, operand } => Expr::Unary {
                operator: operator.clone(),
                operand: Box::new(self.expr(operand)?),
            },
            Expr::Binary {
                operator,
                left,
                right,
            } => Expr::Binary {
                operator: operator.clone(),
                left: Box::new(self.expr(left)?),
                right: Box::new(self.expr(right)?),
            },
            Expr::Group(e) => Expr::Group(Box::new(self.expr(e)?)),
            Expr::Field { base, name } => Expr::Field {
                base: Box::new(self.expr(base)?),
                name: name.clone(),
            },
            Expr::Index { base, index } => Expr::Index {
                base: Box::new(self.expr(base)?),
                index: Box::new(self.expr(index)?),
            },
            Expr::Slice { base, start, end } => Expr::Slice {
                base: Box::new(self.expr(base)?),
                start: start
                    .as_ref()
                    .map(|e| self.expr(e).map(Box::new))
                    .transpose()?,
                end: end
                    .as_ref()
                    .map(|e| self.expr(e).map(Box::new))
                    .transpose()?,
            },
            Expr::Array(v) => Expr::Array(v.iter().map(|e| self.expr(e)).collect::<Result<_>>()?),
            Expr::Record { name, fields } => Expr::Record {
                name: name.clone(),
                fields: fields
                    .iter()
                    .map(|(n, e)| Ok((n.clone(), self.expr(e)?)))
                    .collect::<Result<_>>()?,
            },
            _ => e.clone(),
        })
    }
    fn scoped(&mut self, b: &[Statement]) -> Result<Vec<Statement>> {
        let old = self.hints.locals.clone();
        let result = self.body(b);
        self.hints.locals = old;
        result
    }
    fn body(&mut self, b: &[Statement]) -> Result<Vec<Statement>> {
        b.iter()
            .map(|s| {
                Ok(match s {
                    Statement::Let { name, ty, value } => {
                        let inferred = ty.clone().or_else(|| self.hints.ty(value, None));
                        let value = self.expr(value)?;
                        if let Some(t) = &inferred {
                            self.hints.locals.insert(name.clone(), t.clone());
                        }
                        Statement::Let {
                            name: name.clone(),
                            ty: ty.as_ref().map(Groups::mapped),
                            value,
                        }
                    }
                    Statement::Return(e) => {
                        Statement::Return(e.as_ref().map(|e| self.expr(e)).transpose()?)
                    }
                    Statement::Expr(e) => Statement::Expr(self.expr(e)?),
                    Statement::Block(b) => Statement::Block(self.scoped(b)?),
                    Statement::If {
                        condition,
                        then_body,
                        else_body,
                    } => Statement::If {
                        condition: self.expr(condition)?,
                        then_body: self.scoped(then_body)?,
                        else_body: self.scoped(else_body)?,
                    },
                    Statement::While { condition, body } => Statement::While {
                        condition: self.expr(condition)?,
                        body: self.scoped(body)?,
                    },
                    Statement::For {
                        name,
                        iterable,
                        body,
                    } => {
                        let ty = child(self.hints.ty(iterable, None).as_ref(), 0);
                        let iterable = self.expr(iterable)?;
                        let old = self.hints.locals.clone();
                        if let Some(t) = ty {
                            self.hints.locals.insert(name.clone(), t);
                        }
                        let body = self.body(body)?;
                        self.hints.locals = old;
                        Statement::For {
                            name: name.clone(),
                            iterable,
                            body,
                        }
                    }
                    Statement::Match { scrutinee, arms } => {
                        let ty = self.hints.ty(scrutinee, None);
                        let scrutinee = self.expr(scrutinee)?;
                        Statement::Match {
                            scrutinee,
                            arms: self.arms(arms, ty.as_ref())?,
                        }
                    }
                    _ => s.clone(),
                })
            })
            .collect()
    }
    fn arms(&mut self, arms: &[ast::MatchArm], ty: Option<&Type>) -> Result<Vec<ast::MatchArm>> {
        let outer = self.hints.locals.clone();
        let mut result = Vec::with_capacity(arms.len());
        for arm in arms {
            self.hints.locals = outer.clone();
            if let Some(ty) = ty {
                if matches!(ty.name.as_str(), "Option" | "Result") ||
                    self.hints.program.types.iter().any(|t| matches!(t, TypeDecl::Enum(e) if e.name == ty.name))
                {
                    if let Some(p) = crate::control::matching::binding(ty, &arm.pattern, &self.hints.program.types)? {
                        self.hints.locals.insert(p.name, p.ty);
                    }
                }
            }
            result.push(ast::MatchArm { pattern: arm.pattern.clone(), body: self.body(&arm.body)? });
        }
        self.hints.locals = outer;
        Ok(result)
    }
    fn function(&mut self, f: &Function) -> Result<Function> {
        let actor_fields = std::mem::take(&mut self.hints.actor_fields);
        self.hints = Hints::new(self.hints.program, f);
        self.hints.actor_fields = actor_fields;
        let mut result = f.clone();
        result.body = self.body(&f.body)?;
        for p in &mut result.params {
            p.ty = Groups::mapped(&p.ty);
        }
        result.output = f.output.as_ref().map(Groups::mapped);
        Ok(result)
    }
}
pub fn prepare(program: &Program) -> Result<Program> {
    Ok(prepare_registered(program, &Registry::default())?.program)
}

/// Prepare a closed synchronous program using the same function-value
/// lowering as managed execution, without a Shell session registry.
pub fn prepare_synchronous(program: &Program) -> Result<Program> {
    let (program, _, _) = lower(program, true)?;
    Ok(program)
}

fn lower(program: &Program, synchronous: bool) -> Result<(Program, Groups,ucellc_mir::monomorphize::nominal::Registry)> {
    let mut nominals=ucellc_mir::monomorphize::nominal::Registry::default();
    let specialized = if ucellc_mir::monomorphize::nominal::needed(program)||program.items.iter().any(|i| matches!(i,Item::Function(f)if !f.type_params.is_empty())){
        // Builtin declarations are inference metadata here. Real effect
        // lowering injects them later; no stub body is emitted or executed.
        let typed=crate::builtins::inject(program)?;
        let mut specialized=if ucellc_mir::monomorphize::nominal::needed(&typed){let(p,r)=ucellc_mir::monomorphize::nominal::prepare_registered(&typed).map_err(|e|Error(e.0))?;nominals=r;p}else{ucellc_mir::monomorphize::specialize(&typed).map_err(|e|Error(e.0))?};
        specialized.items.retain(|item|!matches!(item,Item::Function(f)if crate::builtins::is_builtin(&f.name)));
        Some(specialized)
    } else if synchronous {
        Some(ucellc_mir::monomorphize::specialize(program).map_err(|e| Error(e.0))?)
    } else {
        None
    };
    let program = specialized.as_ref().unwrap_or(program);
    let mut groups = Groups::default();
    for d in &program.types {
        match d {
            TypeDecl::Struct(s) => {
                reserved(&s.name)?;
                for p in &s.fields {
                    groups.ty(&p.ty)?;
                }
            }
            TypeDecl::Enum(e) => {
                reserved(&e.name)?;
                for v in &e.variants {
                    if let Some(t) = &v.payload {
                        groups.ty(t)?;
                    }
                }
            }
        }
    }
    for item in &program.items {
        let funcs = match item {
            Item::Function(f) => vec![f],
            Item::Actor(a) => {
                reserved(&a.name)?;
                for p in &a.params {
                    groups.ty(&p.ty)?;
                }
                for s in &a.state {
                    groups.ty(&s.ty)?;
                    groups.expr(&s.initial, program)?;
                }
                for upgrade in &a.upgrades {
                    groups.body(&upgrade.body, program)?;
                }
                a.handlers.iter().collect()
            }
        };
        for f in funcs {
            reserved(&f.name)?;
            for p in &f.params {
                reserved(&p.name)?;
                concrete(&p.ty, &f.type_params)?;
                groups.ty(&p.ty)?;
            }
            if let Some(t) = &f.output {
                concrete(t, &f.type_params)?;
                groups.ty(t)?;
            }
            groups.body(&f.body, program)?;
        }
    }
    if groups.0.is_empty() {
        return Ok((program.clone(), groups,nominals));
    }
    if groups.0.values().map(|(_, targets)| targets.len()).sum::<usize>() > 256 {
        return fail("callable registry exceeds 256 target recipes");
    }
    let dummy = Function {
        name: String::new(),
        params: vec![],
        output: None,
        body: vec![],
        type_params: vec![],
        type_bounds: vec![],where_clause:vec![],
        is_async: false,
        public: false,
        message_id: None,
    };
    let mut rewrite = Rewrite {
        groups: &groups,
        hints: Hints::new(program, &dummy),
    };
    let mut result = program.clone();
    for d in &mut result.types {
        match d {
            TypeDecl::Struct(s) => {
                for p in &mut s.fields {
                    p.ty = Groups::mapped(&p.ty);
                }
            }
            TypeDecl::Enum(e) => {
                for v in &mut e.variants {
                    v.payload = v.payload.as_ref().map(Groups::mapped);
                }
            }
        }
    }
    for item in &mut result.items {
        rewrite.hints.actor_fields.clear();
        match item {
            Item::Function(f) => *f = rewrite.function(f)?,
            Item::Actor(a) => {
                rewrite.hints.actor_fields = a
                    .state
                    .iter()
                    .map(|s| (s.name.clone(), s.ty.clone()))
                    .collect();
                for p in &mut a.params {
                    p.ty = Groups::mapped(&p.ty);
                }
                for s in &mut a.state {
                    s.initial = rewrite.expr(&s.initial)?;
                    s.ty = Groups::mapped(&s.ty);
                }
                for f in &mut a.handlers {
                    *f = rewrite.function(f)?;
                }
                for u in &mut a.upgrades {
                    u.body = rewrite.scoped(&u.body)?;
                }
            }
        }
    }
    for (ty, targets) in groups.0.values() {
        let name = identity(ty);
        let mapped = ty
            .arguments
            .iter()
            .map(Groups::mapped)
            .collect::<Vec<_>>();
        let (output, arguments) = mapped.split_last().unwrap();
        let output = (output.name != VOID_TYPE).then(|| output.clone());
        for target in targets.values() {
            if !target.captures.is_empty() {
                result.types.push(TypeDecl::Struct(ast::StructDecl {type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],
                    name: format!("{name}_{}_env", target.variant),
                    public: false,
                    fields: target
                        .captures
                        .iter()
                        .enumerate()
                        .map(|(i, t)| Parameter {
                            name: format!("capture{i}"),
                            ty: Groups::mapped(t),
                        })
                        .collect(),
                }));
            }
        }
        result.types.push(TypeDecl::Enum(ast::EnumDecl {type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],
            name: name.clone(),
            public: false,
            variants: if targets.is_empty() {
                vec![ast::EnumVariant {
                    name: "Unbound".into(),
                    payload: None,
                }]
            } else {
                targets
                    .values()
                    .map(|target| ast::EnumVariant {
                        name: target.variant.clone(),
                        payload: (!target.captures.is_empty())
                            .then(|| plain(&format!("{name}_{}_env", target.variant))),
                    })
                    .collect()
            },
        }));
        let mut params = vec![Parameter {
            name: "target".into(),
            ty: plain(&name),
        }];
        params.extend(arguments.iter().enumerate().map(|(i, t)| Parameter {
            name: format!("arg{i}"),
            ty: t.clone(),
        }));
        let mut arms = targets.values().map(|target| {
                let mut arguments = target
                    .captures
                    .iter()
                    .enumerate()
                    .map(|(i, _)| Expr::Call {
                        callee: Box::new(Expr::Variable("clone".into())),
                        arguments: vec![Expr::Field {
                            base: Box::new(Expr::Variable("environment".into())),
                            name: format!("capture{i}"),
                        }],
                    })
                    .collect::<Vec<_>>();
                arguments.extend(params[1..].iter().map(|p| Expr::Variable(p.name.clone())));
                let call = Expr::Call {
                    callee: Box::new(Expr::Variable(target.name.clone())),
                    arguments,
                };
                ast::MatchArm {
                    pattern: ast::Pattern::Variant {
                        name: format!("{name}::{}", target.variant),
                        binding: (!target.captures.is_empty()).then(|| "environment".into()),
                    },
                    body: if output.is_some() {
                        vec![Statement::Return(Some(call))]
                    } else {
                        vec![Statement::Expr(call), Statement::Return(None)]
                    },
                }
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            // A type may be declared before any value inhabits it (especially
            // in an interactive session). The private placeholder is never a
            // source constructor; a forged host value fails before invocation.
            let call = Expr::Call {
                callee: Box::new(Expr::Variable(format!("{name}_invoke"))),
                arguments: params
                    .iter()
                    .map(|p| Expr::Variable(p.name.clone()))
                    .collect(),
            };
            let mut body = vec![Statement::Expr(Expr::Call {
                callee: Box::new(Expr::Variable("assert".into())),
                arguments: vec![Expr::Boolean(false)],
            })];
            if output.is_some() {
                body.push(Statement::Return(Some(call)));
            } else {
                body.push(Statement::Expr(call));
                body.push(Statement::Return(None));
            }
            arms.push(ast::MatchArm {
                pattern: ast::Pattern::Variant {
                    name: format!("{name}::Unbound"),
                    binding: None,
                },
                body,
            });
        }
        result.items.push(Item::Function(Function {
            name: format!("{name}_invoke"),
            params,
            output,
            body: vec![Statement::Match {
                scrutinee: Expr::Variable("target".into()),
                arms,
            }],
            type_params: vec![],
            type_bounds: vec![],where_clause:vec![],
            is_async: false,
            public: false,
            message_id: None,
        }));
    }
    Ok((result, groups,nominals))
}
