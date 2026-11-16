//! Anonymous syntax lifts to ordinary typed helpers and fn_ref captures.
//! Keeping the existing expression AST lets all backends share one lowering.
use super::*;
impl Parser {
    pub(super) fn anonymous(&mut self) -> Result<Expr, Diagnostic> {
        let mut captures = Vec::new();
        let mut values = Vec::new();
        let mut names = HashSet::new();
        if self.eat("[") {
            while !self.at("]") {
                if captures.len() >= 32 {
                    return self.fail("anonymous function exceeds 32 captures");
                }
                let name = self.name()?;
                if !names.insert(name.clone()) {
                    return self.fail("duplicate anonymous capture");
                }
                self.expect(":")?;
                let ty = self.ty()?;
                let value = if self.eat("=") {
                    self.expression(0)?
                } else {
                    Expr::Variable(name.clone())
                };
                captures.push(Parameter { name, ty });
                values.push(value);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("]")?;
        }
        let params = self.params()?;
        for p in &params {
            if !names.insert(p.name.clone()) {
                return self.fail("anonymous parameter shadows a capture");
            }
        }
        let output = if self.eat("->") {
            Some(self.ty()?)
        } else {
            None
        };
        let body = self.block()?;
        captures.extend(params);
        fn uses(t: &Type, name: &str) -> bool {
            t.name == name || t.arguments.iter().any(|t| uses(t, name))
        }
        let generics = self
            .type_scope
            .iter()
            .filter(|(n, _)| {
                captures.iter().any(|p| uses(&p.ty, n))
                    || output.as_ref().is_some_and(|t| uses(t, n))
            })
            .cloned()
            .collect::<Vec<_>>();
        // Stable across Shell submissions and independent of byte offsets. Equality
        // is checked at insertion, so a digest collision cannot alias two bodies.
        let spelling = format!("{captures:?}:{output:?}:{body:?}:{generics:?}");
        let mut a = 0xcbf29ce484222325u64;
        let mut b = 0x84222325cbf29ce4u64;
        for byte in spelling.bytes() {
            a = (a ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            b = (b ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
        let name = format!("__ucell_lambda_{a:016x}{b:016x}");
        if self.lifted.len() >= 128 {
            return self.fail("source exceeds 128 anonymous functions");
        }
        self.lifted.push(Function {
            name: name.clone(),
            type_params: generics.iter().map(|(n, _)| n.clone()).collect(),
            type_bounds: generics.into_iter().map(|(_, b)| b).collect(),
            is_async: false,
            public: false,
            message_id: None,
            params: captures,
            output,
            body,
        });
        values.insert(0, Expr::Variable(name));
        Ok(Expr::Call {
            callee: Box::new(Expr::Variable("fn_ref".into())),
            arguments: values,
        })
    }
}
