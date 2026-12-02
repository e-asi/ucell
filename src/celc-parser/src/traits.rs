use super::*;
impl Parser<'_> {
    pub(super) fn trait_bounds(&mut self) -> Result<String, Diagnostic> {
        Ok(bounds::format(&self.constraint_list()?))
    }
    pub(super) fn trait_decl(&mut self) -> Result<TraitDecl, Diagnostic> {
        let name = self.name()?;
        let mut requirements = [if self.eat(":") {
            Some(self.trait_bounds()?)
        } else {
            None
        }];
        let where_clause = self.where_clause(&["Self".into()], &mut requirements)?;
        let supertraits = requirements[0].take();
        self.expect("{")?;
        let mut methods = Vec::new();
        let mut associated_types = Vec::new();
        let mut names = HashSet::new();
        while !self.at("}") && !self.eof() {
            if self.eat("type") {
                let name = self.name()?;
                if name == "Self" || !names.insert(name.clone()) || associated_types.len() >= 32 {
                    return self.fail(
                        "duplicate/reserved associated type or more than 32 associated types",
                    );
                }
                let bound = if self.eat(":") {
                    Some(self.trait_bounds()?)
                } else {
                    None
                };
                self.expect(";")?;
                associated_types.push(AssociatedType { name, bound });
                continue;
            }
            self.eat("fn");
            let method = self.name()?;
            if self.at("<") {
                return self
                    .fail("trait methods use Self; independent method generics are not supported");
            }
            let params = self.params()?;
            let output = self.return_type()?;
            let previous = self.type_scope.clone();
            self.type_scope.push(("Self".into(), Some(name.clone())));
            let previous_where = self.where_scope.clone();
            self.where_scope.extend(where_clause.clone());
            let (has_default, body) = if self.eat(";") {
                (false, vec![])
            } else {
                let previous_function = self.macros.function.replace((method.clone(), params.len()));
                let body = self.block_tail(if output.is_some() { BlockTail::Return } else { BlockTail::Discard });
                self.macros.function = previous_function;
                (true, body?)
            };
            self.type_scope = previous;
            self.where_scope = previous_where;
            if !names.insert(method.clone()) || methods.len() >= 64 {
                return self.fail("duplicate trait method or more than 64 methods");
            }
            methods.push(TraitMethod {
                has_default,
                function: Function {
                    name: method,
                    type_params: vec![],
                    type_bounds: vec![],
                    where_clause: vec![],
                    is_async: false,
                    public: true,
                    message_id: None,
                    params,
                    output,
                    body,
                },
            });
        }
        self.expect("}")?;
        if methods.is_empty()
            && associated_types.is_empty()
            && supertraits.is_none()
            && where_clause.is_empty()
        {
            return self.fail("trait requires at least one method or associated type");
        }
        Ok(TraitDecl {
            name,
            supertraits,
            where_clause,
            associated_types,
            methods,
        })
    }
    pub(super) fn impl_decl(&mut self) -> Result<ImplDecl, Diagnostic> {
        let (type_params, mut type_bounds) = self.generic_params()?;
        let start = self.pos;
        let owner = self.qualified_name()?;
        let trait_name = if self.eat("for") {
            owner
        } else {
            self.pos = start;
            String::new()
        };
        let inherent = trait_name.is_empty();
        let for_type = self.ty()?;
        let where_clause = self.where_clause(&type_params, &mut type_bounds)?;
        self.expect("{")?;
        let previous = self.type_scope.clone();
        self.type_scope
            .extend(type_params.iter().cloned().zip(type_bounds.iter().cloned()));
        self.type_scope
            .push(("Self".into(), (!inherent).then(|| trait_name.clone())));
        let previous_where = self.where_scope.clone();
        self.where_scope.extend(where_clause.clone());
        let mut methods = Vec::new();
        let mut associated_types = Vec::new();
        let mut names = HashSet::new();
        while !self.at("}") && !self.eof() {
            if self.eat("type") {
                if inherent {
                    return self.fail("associated type definitions require a trait impl");
                }
                let name = self.name()?;
                if name == "Self" || !names.insert(name.clone()) || associated_types.len() >= 32 {
                    return self.fail(
                        "duplicate/reserved associated type or more than 32 associated types",
                    );
                }
                self.expect("=")?;
                let ty = self.ty()?;
                self.expect(";")?;
                associated_types.push(Parameter { name, ty });
                continue;
            }
            let is_async = self.eat("async");
            self.eat("fn");
            let f = self.function_with_receiver(true, is_async, false, inherent,false)?;
            if !f.type_params.is_empty() || !f.where_clause.is_empty() {
                return self
                    .fail("impl methods inherit impl type parameters and where constraints");
            }
            if !names.insert(f.name.clone()) || methods.len() >= 64 {
                return self.fail("duplicate impl method or more than 64 methods");
            }
            methods.push(f);
        }
        self.expect("}")?;
        self.type_scope = previous;
        self.where_scope = previous_where;
        if inherent && methods.is_empty() {
            return self.fail("inherent impl requires at least one method");
        }
        Ok(ImplDecl {
            trait_name,
            for_type,
            type_params,
            type_bounds,
            where_clause,
            associated_types,
            methods,
        })
    }
}
