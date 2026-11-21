//! Session metadata owns types and reference recipes, never replayable values
//! or user expressions. Roots are compile-only constraints for retained targets.
use super::*;
use std::collections::HashSet;
use ucellc_mir::sum_layout::ValueShape as S;
#[derive(Clone)]
struct Root {
    target: String,
    captures: Vec<Type>,
    signature: Type,
}
#[derive(Clone, Default)]
pub struct Registry {
    roots: Vec<Root>,
    signatures: Vec<Type>,
    nominals:ucellc_mir::monomorphize::nominal::Registry,
}
pub struct Prepared {
    pub program: Program,
    pub registry: Registry,
}
impl Registry {
    pub fn targets(&self)->Vec<String>{self.roots.iter().map(|r|r.target.clone()).collect()}
    pub fn restore(&self, t: &Type) -> Type {
        let restored=self.nominals.restore(t);let t=&restored;
        if let Some(signature) = self.signatures.iter().find(|s| identity(s) == t.name) {
            return Type{name:signature.name.clone(),arguments:signature.arguments.iter().map(|t|self.restore(t)).collect()};
        }
        Type {
            name: t.name.clone(),
            arguments: t.arguments.iter().map(|t| self.restore(t)).collect(),
        }
    }
    pub fn display_name(&self, name: &str) -> Option<String> {
        fn show(t: &Type) -> String {
            if t.arguments.is_empty() {
                t.name.clone()
            } else {
                format!(
                    "{}<{}>",
                    t.name,
                    t.arguments.iter().map(show).collect::<Vec<_>>().join(",")
                )
            }
        }
        self.signatures
            .iter()
            .find(|s| identity(s) == name)
            .map(|t|show(&self.restore(t))).or_else(||self.nominals.display_name(name))
    }
    pub fn retain_shapes<'a>(&mut self, shapes: impl IntoIterator<Item = &'a S>,
        type_owner: impl Fn(&str) -> Option<&str>, nominal_roots: impl IntoIterator<Item = String>) {
        fn scan(s: &S, names: &mut HashSet<String>) {
            match s {
                S::Struct { name, fields } => {
                    names.insert(name.clone());
                    for (_, s) in fields {
                        scan(s, names);
                    }
                }
                S::Enum { name, variants } => {
                    names.insert(name.clone());
                    for (_, s) in variants {
                        if let Some(s) = s {
                            scan(s, names);
                        }
                    }
                }
                S::Array(s, _) | S::Slice(s) | S::Vector(s) | S::Map(s) | S::Option(s) => {
                    scan(s, names)
                }
                S::Result(a, b) => {
                    scan(a, names);
                    scan(b, names);
                }
                _ => {}
            }
        }
        let mut active = HashSet::new();
        for s in shapes {
            scan(s, &mut active);
        }
        let owners = active.iter().filter_map(|name| type_owner(name).map(str::to_owned)).collect::<Vec<_>>();
        active.extend(owners);
        active.extend(nominal_roots);
        self.roots
            .retain(|r| active.contains(&identity(&r.signature)));
        self.signatures.retain(|s| active.contains(&identity(s)));
        fn referenced(t:&Type,names:&mut HashSet<String>){names.insert(t.name.clone());for a in &t.arguments{referenced(a,names);}}
        for s in &self.signatures{referenced(s,&mut active);}for r in &self.roots{for t in &r.captures{referenced(t,&mut active);}}
        self.nominals.retain_names(&active);
    }
}
pub fn prepare_registered(source: &Program, registry: &Registry) -> Result<Prepared> {
    if source.items.iter().any(|i|matches!(i,Item::Function(f)if f.name.starts_with("__ucell_mono_"))){return fail("reserved generic specialization symbol prefix");}
    let mut program = source.clone();
    // Shell entry parameters carry previously lowered nominal function types.
    // Recover source Fn trees before inference; stored values remain untouched.
    for item in &mut program.items {
        if let Item::Function(f) = item {
            for p in &mut f.params {
                p.ty = registry.restore(&p.ty);
            }
        }
    }
    for (i, root) in registry.roots.iter().enumerate() {
        let params = root
            .captures
            .iter()
            .enumerate()
            .map(|(i, t)| Parameter {
                name: format!("__ucell_keep_capture{i}"),
                ty: registry.restore(t),
            })
            .collect::<Vec<_>>();
        let mut args = vec![Expr::Variable(root.target.clone())];
        args.extend(params.iter().map(|p| Expr::Variable(p.name.clone())));
        program.items.push(Item::Function(Function {
            name: format!("__ucell_keep_callable_root{i}"),
            params,
            output: Some(registry.restore(&root.signature)),
            body: vec![Statement::Return(Some(Expr::Call {
                callee: Box::new(Expr::Variable("fn_ref".into())),
                arguments: args,
            }))],
            type_params: vec![],
            type_bounds: vec![],where_clause:vec![],
            is_async: false,
            public: false,
            message_id: None,
        }));
    }
    let (program, groups,mut nominals) = lower(&program, false)?;
    nominals.merge(&registry.nominals).map_err(|e|Error(e.0))?;
    let mut roots = vec![];
    for (signature, targets) in groups.0.values() {
        for target in targets.values() {
            let original = source
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Function(f)
                        if !f.type_params.is_empty()
                            && target
                                .name
                                .starts_with(&format!("__ucell_mono_{}__", f.name)) =>
                    {
                        Some(f.name.clone())
                    }
                    _ => None,
                })
                .max_by_key(String::len)
                .unwrap_or_else(|| target.name.clone());
            roots.push(Root {
                target: original,
                captures: target.captures.clone(),
                signature: signature.clone(),
            });
        }
    }
    Ok(Prepared {
        program,
        registry: Registry {
            roots,
            signatures: groups.0.values().map(|(t, _)| t.clone()).collect(),
            nominals,
        },
    })
}
