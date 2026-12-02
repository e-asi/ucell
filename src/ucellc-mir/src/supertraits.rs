//! Bounded trait inheritance, preserving declaring owners through diamonds.
use super::*;
use ucellc_parser::bounds;
impl Registry {
    fn declaration(&self, name: &str) -> Result<&TraitDecl> {
        self.traits
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| Error(format!("unknown supertrait {name}")))
    }
    pub(super) fn hierarchy(&self, name: &str) -> Result<Vec<&TraitDecl>> {
        fn visit<'a>(
            r: &'a Registry,
            name: &str,
            active: &mut HashSet<String>,
            seen: &mut HashSet<String>,
            out: &mut Vec<&'a TraitDecl>,
        ) -> Result<()> {
            if matches!(name, "Scalar" | "Integer" | "Bool") {
                return Ok(());
            }
            if active.len() >= 32 || active.contains(name) {
                return fail("cyclic supertrait hierarchy or inheritance depth exceeds 32");
            }
            if !seen.insert(name.into()) {
                return Ok(());
            }
            let t = r.declaration(name)?;
            active.insert(name.into());
            out.push(t);
            for parent in requirements::constraints(t.supertraits.as_deref())? {
                visit(r, &parent.name, active, seen, out)?;
            }
            active.remove(name);
            Ok(())
        }
        let mut out = vec![];
        visit(
            self,
            name,
            &mut HashSet::new(),
            &mut HashSet::new(),
            &mut out,
        )?;
        Ok(out)
    }
    pub(super) fn validate_hierarchy(&self, p: &Program) -> Result<()> {
        for t in &p.traits {
            let scope = ["Self".into()];
            let bs = [Some(t.name.clone())];
            self.hierarchy(&t.name)?;
            if !self.valid_bound(t.supertraits.as_deref()) {
                return fail("invalid supertrait or inherited associated equality");
            }
            for c in requirements::constraints(t.supertraits.as_deref())? {
                for eq in c.equalities {
                    nominal::validate_signature_type(&eq.ty, &scope, p)?;
                    self.validate_projections(&eq.ty, &scope, &bs, None)?;
                }
            }
            self.validate_requirements(&scope, &bs, &t.where_clause, p)?;
            for a in &t.associated_types {
                for ancestor in self.hierarchy(&t.name)?.iter().skip(1) {
                    if ancestor.associated_types.iter().any(|v| v.name == a.name) {
                        return fail(
                            "associated type cannot redeclare an inherited associated type",
                        );
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn associated_names(&self, name: &str) -> Result<HashSet<String>> {
        Ok(self
            .hierarchy(name)?
            .iter()
            .flat_map(|t| t.associated_types.iter().map(|a| a.name.clone()))
            .collect())
    }
    pub(super) fn method_owner(&self, owner: &str, method: &str) -> Result<Option<&TraitDecl>> {
        if !self.contains(owner) {
            return Ok(None);
        }
        fn collect<'a>(
            r: &'a Registry,
            owner: &str,
            method: &str,
            seen: &mut HashSet<String>,
            found: &mut Vec<&'a TraitDecl>,
        ) -> Result<()> {
            if matches!(owner, "Scalar" | "Integer" | "Bool") || !seen.insert(owner.into()) {
                return Ok(());
            }
            let t = r.declaration(owner)?;
            if t.methods.iter().any(|m| m.function.name == method) {
                found.push(t);
                return Ok(());
            }
            for parent in requirements::constraints(t.supertraits.as_deref())? {
                collect(r, &parent.name, method, seen, found)?;
            }
            Ok(())
        }
        self.hierarchy(owner)?;
        let mut found = vec![];
        collect(self, owner, method, &mut HashSet::new(), &mut found)?;
        if found.len() > 1 {
            return fail(format!(
                "ambiguous inherited method {owner}::{method}; qualify its declaring trait"
            ));
        }
        Ok(found.into_iter().next())
    }
    pub(super) fn inherited_bindings(&self, i: &ImplDecl) -> Result<HashMap<String, String>> {
        let mut bindings = associated::impl_bindings(i)?;
        for item in self.associated_names(&i.trait_name)? {
            let key = format!("Self::{item}");
            if bindings.contains_key(&key) {
                continue;
            }
            // Ambiguous inherited names are only errors when referenced.
            let Ok(owner) = self.association_owner(Some(&i.trait_name), &item) else {
                continue;
            };
            if let Ok(ty) = self.symbolic_associated(
                owner,
                &i.for_type,
                &item,
                &i.type_params,
                &mut HashSet::new(),
            ) {
                bindings.insert(key, type_name(&ty)?);
            }
        }
        // Own aliases can refer to an inherited member. Resolve them again
        // with the inherited substitutions in scope before lifting methods.
        for _ in 0..=i.associated_types.len() {
            let before = bindings.clone();
            for a in &i.associated_types {
                bindings.insert(
                    format!("Self::{}", a.name),
                    type_name(&substitute(&a.ty, &bindings)?)?,
                );
            }
            if before == bindings {
                break;
            }
        }
        for _ in 0..=bindings.len() {
            let before = bindings.clone();
            for (key, value) in &before {
                if key != "Self" {
                    bindings.insert(
                        key.clone(),
                        type_name(&substitute(&concrete(value)?, &before)?)?,
                    );
                }
            }
            if before == bindings {
                break;
            }
        }
        Ok(bindings)
    }
    fn symbolic_associated(
        &self,
        owner: &str,
        ty: &Type,
        item: &str,
        outer: &[String],
        active: &mut HashSet<String>,
    ) -> Result<Type> {
        if ty.arguments.is_empty() && outer.contains(&ty.name) {
            return Ok(Type {
                name: format!("{}::{item}", ty.name),
                arguments: vec![],
            });
        }
        let key = format!("{owner}:{}:{item}", type_name(ty)?);
        if active.len() >= 32 || !active.insert(key.clone()) {
            return fail("recursive symbolic inherited associated type");
        }
        let vars_for = |i: &ImplDecl| i.type_params.iter().cloned().collect::<HashSet<_>>();
        let mut found = None;
        for parent in self
            .implementations
            .iter()
            .filter(|p| p.trait_name == owner)
        {
            let mut b = HashMap::new();
            if bind_formal(&parent.for_type, &type_name(ty)?, &vars_for(parent), &mut b).is_ok()
                && found.replace((parent, b)).is_some() {
                    return fail("ambiguous symbolic inherited associated type");
                }
        }
        let (parent, mut b) = found.ok_or_else(|| {
            Error(
                "inherited associated type needs a matching parent impl or a type-parameter owner"
                    .into(),
            )
        })?;
        b.insert("Self".into(), type_name(ty)?);
        let aliases = associated::impl_bindings(parent)?;
        let raw = aliases
            .get(&format!("Self::{item}"))
            .ok_or_else(|| Error("missing parent associated type".into()))?;
        struct Resolution<'a> {
            registry: &'a Registry,
            parent: &'a ImplDecl,
            receiver: &'a Type,
            bindings: &'a HashMap<String, String>,
            outer: &'a [String],
        }
        impl Resolution<'_> {
            fn resolve(&self, t: &Type, active: &mut HashSet<String>, depth: usize) -> Result<Type> {
                if depth > crate::sum_layout::max_type_depth() {
                    return fail("symbolic inherited type nesting exceeds configured depth budget");
                }
                if let Some((base, item)) = projection(&t.name) {
                    if base == "Self" {
                        let owner = self
                            .registry
                            .association_owner(Some(&self.parent.trait_name), item)?;
                        return self.registry.symbolic_associated(
                            owner,
                            self.receiver,
                            item,
                            self.outer,
                            active,
                        );
                    }
                    let actual = concrete(
                        self.bindings
                            .get(base)
                            .ok_or_else(|| Error("unbound symbolic associated owner".into()))?,
                    )?;
                    let constraint = self
                        .parent
                        .type_params
                        .iter()
                        .position(|p| p == base)
                        .and_then(|j| self.parent.type_bounds[j].as_deref());
                    let owner = self.registry.association_owner(constraint, item)?;
                    return self
                        .registry
                        .symbolic_associated(owner, &actual, item, self.outer, active);
                }
                if let Some(value) = self.bindings.get(&t.name) {
                    return concrete(value);
                }
                Ok(Type {
                    name: t.name.clone(),
                    arguments: t
                        .arguments
                        .iter()
                        .map(|a| self.resolve(a, active, depth + 1))
                        .collect::<Result<_>>()?,
                })
            }
        }
        let context = Resolution {
            registry: self,
            parent,
            receiver: ty,
            bindings: &b,
            outer,
        };
        let result = context.resolve(&concrete(raw)?, active, 0)?;
        active.remove(&key);
        Ok(result)
    }
    pub(super) fn add_implicit_self_bound(
        &self,
        i: &ImplDecl,
        bs: &mut [Option<String>],
    ) -> Result<()> {
        if i.for_type.arguments.is_empty() {
            if let Some(index) = i.type_params.iter().position(|p| p == &i.for_type.name) {
                let mut parts = requirements::constraints(bs[index].as_deref())?;
                if !parts.iter().any(|b| b.name == i.trait_name) {
                    parts.push(bounds::TraitBound {
                        name: i.trait_name.clone(),
                        equalities: vec![],
                    });
                }
                bs[index] = Some(bounds::format(&parts));
            }
        }
        Ok(())
    }
}
