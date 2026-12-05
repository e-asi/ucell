//! Structured views of canonical constraint spellings stored in the AST.
use super::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitBound {
    pub name: String,
    pub equalities: Vec<Parameter>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WherePredicate {
    pub ty: Type,
    pub bound: String,
}
pub fn type_text(t: &Type) -> String {
    if t.arguments.is_empty() {
        return t.name.clone();
    }
    format!(
        "{}<{}>",
        t.name,
        t.arguments
            .iter()
            .map(type_text)
            .collect::<Vec<_>>()
            .join(",")
    )
}
pub fn format(bounds: &[TraitBound]) -> String {
    bounds
        .iter()
        .map(|b| {
            if b.equalities.is_empty() {
                b.name.clone()
            } else {
                format!(
                    "{}<{}>",
                    b.name,
                    b.equalities
                        .iter()
                        .map(|p| format!("{}={}", p.name, type_text(&p.ty)))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}
pub fn parse(source: &str) -> Result<Vec<TraitBound>, String> {
    if source.len() > 8192 {
        return Err("constraint spelling exceeds 8192 bytes".into());
    }
    let tokens = tokenize(source).map_err(|e| format!("{e:?}"))?;
    let mut p = Parser::new(tokens);
    let result = p.constraint_list().map_err(|e| e.message)?;
    if !p.eof() {
        return Err("unexpected tokens in trait constraints".into());
    }
    Ok(result)
}
impl Parser<'_> {
    pub(super) fn constraint_list(&mut self) -> Result<Vec<TraitBound>, Diagnostic> {
        let mut bounds = vec![];
        loop {
            let name = self.qualified_name()?;
            if bounds.iter().any(|b: &TraitBound| b.name == name) || bounds.len() >= 8 {
                return self.fail("duplicate trait constraint or more than 8 constraints");
            }
            let mut equalities = vec![];
            if self.eat("<") {
                loop {
                    let name = self.name()?;
                    if equalities.iter().any(|p: &Parameter| p.name == name)
                        || equalities.len() >= 32
                    {
                        return self
                            .fail("duplicate associated equality or more than 32 equalities");
                    }
                    self.expect("=")?;
                    let ty = self.ty()?;
                    equalities.push(Parameter { name, ty });
                    if !self.eat(",") {
                        break;
                    }
                    if self.at(">") {
                        break;
                    }
                }
                self.type_close()?;
            }
            bounds.push(TraitBound { name, equalities });
            if !self.eat("+") {
                break;
            }
        }
        Ok(bounds)
    }
    /// Parameter predicates normalize into the existing inline constraints;
    /// projection/aggregate predicates remain explicit for later proof.
    pub(super) fn where_clause(
        &mut self,
        params: &[String],
        bounds: &mut [Option<String>],
    ) -> Result<Vec<WherePredicate>, Diagnostic> {
        let mut predicates = vec![];
        if !self.eat("where") {
            return Ok(predicates);
        }
        let mut count = 0;
        loop {
            count += 1;
            if count > 32 {
                return self.fail("where clause exceeds 32 predicates");
            }
            let ty = self.ty()?;
            self.expect(":")?;
            let required = self.constraint_list()?;
            if ty.arguments.is_empty() && params.contains(&ty.name) {
                let index = params.iter().position(|p| p == &ty.name).unwrap();
                let mut all = bounds[index]
                    .as_deref()
                    .map(parse)
                    .transpose()
                    .map_err(|message| Diagnostic {
                        span: self.current().span.clone(),
                        message,
                    })?
                    .unwrap_or_default();
                for b in required {
                    if let Some(old) = all.iter_mut().find(|o| o.name == b.name) {
                        for eq in b.equalities {
                            if old.equalities.iter().any(|e| e.name == eq.name) {
                                return self.fail(
                                    "duplicate associated equality across inline/where constraints",
                                );
                            }
                            old.equalities.push(eq);
                        }
                    } else {
                        all.push(b);
                    }
                }
                if all.len() > 8 {
                    return self.fail("more than 8 constraints for a type parameter");
                }
                bounds[index] = Some(format(&all));
            } else {
                predicates.push(WherePredicate {
                    ty,
                    bound: format(&required),
                });
            }
            if !self.eat(",") {
                break;
            }
            if self.at("{") {
                break;
            }
        }
        Ok(predicates)
    }
}
