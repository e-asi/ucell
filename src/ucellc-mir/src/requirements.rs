//! Compile-time obligations shared by functions, nominal layouts and impls.
use super::*;
use ucellc_parser::{
    WherePredicate,
    bounds::{self, TraitBound},
};
pub(super) fn constraints(bound: Option<&str>) -> Result<Vec<TraitBound>> {
    bound
        .map(|b| bounds::parse(b).map_err(Error))
        .transpose()
        .map(Option::unwrap_or_default)
}
pub(super) fn substitute_bound(
    bound: Option<&str>,
    bindings: &HashMap<String, String>,
) -> Result<Option<String>> {
    let Some(bound) = bound else { return Ok(None) };
    let mut parts = constraints(Some(bound))?;
    for part in &mut parts {
        for eq in &mut part.equalities {
            eq.ty = substitute(&eq.ty, bindings)?;
        }
    }
    Ok(Some(bounds::format(&parts)))
}
fn resolved(t: &Type, params: &[String], b: &HashMap<String, String>) -> bool {
    if params.contains(&t.name) || projection(&t.name).is_some() {
        return b.contains_key(&t.name);
    }
    t.arguments.iter().all(|a| resolved(a, params, b))
}
impl Registry {
    pub fn validate_requirements(
        &self,
        params: &[String],
        bs: &[Option<String>],
        predicates: &[WherePredicate],
        program: &Program,
    ) -> Result<()> {
        if params.len() != bs.len() || predicates.len() > 32 {
            return fail("invalid where/generic constraint count");
        }
        for bound in bs {
            if !self.valid_bound(bound.as_deref()) {
                return fail("invalid or unknown trait/associated equality constraint");
            }
            for part in constraints(bound.as_deref())? {
                for eq in part.equalities {
                    nominal::validate_signature_type(&eq.ty, params, program)?;
                    self.validate_projections(&eq.ty, params, bs, None)?;
                }
            }
        }
        for p in predicates {
            nominal::validate_signature_type(&p.ty, params, program)?;
            self.validate_projections(&p.ty, params, bs, None)?;
            if !self.valid_bound(Some(&p.bound)) {
                return fail("invalid where constraint");
            }
            for part in constraints(Some(&p.bound))? {
                for eq in part.equalities {
                    nominal::validate_signature_type(&eq.ty, params, program)?;
                    self.validate_projections(&eq.ty, params, bs, None)?;
                }
            }
        }
        Ok(())
    }
    fn infer_equalities(
        &self,
        ty: &Type,
        bound: Option<&str>,
        params: &[String],
        bindings: &mut HashMap<String, String>,
        active: &mut HashSet<String>,
    ) -> Result<()> {
        let vars = params.iter().cloned().collect();
        for part in constraints(bound)? {
            for eq in part.equalities {
                let actual = self.associated(&part.name, ty, &eq.name, active)?;
                bind_formal(&eq.ty, &type_name(&actual)?, &vars, bindings)?;
            }
        }
        Ok(())
    }
    fn infer_inner(
        &self,
        params: &[String],
        bs: &[Option<String>],
        predicates: &[WherePredicate],
        b: &mut HashMap<String, String>,
        active: &mut HashSet<String>,
    ) -> Result<()> {
        // Equality RHS variables may become known from an already-known owner.
        // Each pass must bind another type or dependent projection to progress.
        for _ in 0..=params.len() + predicates.len() + 1 {
            let before = b.clone();
            self.extend_inner(params, bs, b, active)?;
            for (param, bound) in params.iter().zip(bs) {
                if let Some(ty) = b.get(param).cloned() {
                    self.infer_equalities(&concrete(&ty)?, bound.as_deref(), params, b, active)?;
                }
            }
            for predicate in predicates {
                if resolved(&predicate.ty, params, b) {
                    let ty = substitute(&predicate.ty, b)?;
                    for c in constraints(Some(&predicate.bound))? {
                        self.bound_inner(Some(&c.name), &ty, active)?;
                    }
                    self.infer_equalities(&ty, Some(&predicate.bound), params, b, active)?;
                }
            }
            if *b == before {
                return Ok(());
            }
        }
        fail("where/equality inference did not converge")
    }
    pub fn infer_bindings(
        &self,
        params: &[String],
        bs: &[Option<String>],
        predicates: &[WherePredicate],
        b: &mut HashMap<String, String>,
    ) -> Result<()> {
        self.infer_inner(params, bs, predicates, b, &mut HashSet::new())
    }
    pub(super) fn finish_inner(
        &self,
        params: &[String],
        bs: &[Option<String>],
        predicates: &[WherePredicate],
        b: &mut HashMap<String, String>,
        active: &mut HashSet<String>,
    ) -> Result<()> {
        self.infer_inner(params, bs, predicates, b, active)?;
        for (param, bound) in params.iter().zip(bs) {
            let ty = concrete(b.get(param).ok_or_else(|| {
                Error(format!(
                    "unresolved type parameter {param} in where/equality constraint"
                ))
            })?)?;
            let bound = substitute_bound(bound.as_deref(), b)?;
            self.bound_inner(bound.as_deref(), &ty, active)?;
        }
        for predicate in predicates {
            if !resolved(&predicate.ty, params, b) {
                return fail("unresolved where predicate subject");
            }
            let ty = substitute(&predicate.ty, b)?;
            let bound = substitute_bound(Some(&predicate.bound), b)?;
            self.bound_inner(bound.as_deref(), &ty, active)?;
        }
        Ok(())
    }
    pub fn finish_requirements(
        &self,
        params: &[String],
        bs: &[Option<String>],
        predicates: &[WherePredicate],
        b: &mut HashMap<String, String>,
    ) -> Result<()> {
        self.finish_inner(params, bs, predicates, b, &mut HashSet::new())
    }
}
