//! Process-local shared cells use ordinary private Actors. No borrowed pointer
//! or lock survives suspension; operations commit in the cell's mailbox order.
use crate::control::hints::{child, plain, Hints};
use crate::{fail, Error, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use ucellc_parser::{
    self as ast, Expr as E, Function, Item, Program, Statement as S, Type, TypeDecl,
};
const PREFIX: &str = "__ucell_shared_";
pub fn operation(name: &str) -> bool {
    matches!(
        name,
        "shared_new" | "shared_get" | "shared_set" | "shared_swap" | "shared_add" | "shared_close"
    )
}
/// Validate original source before specialization can erase template names.
/// Trusted generated Shared output uses the staged Actor entry point instead.
pub fn validate_source(program:&Program)->Result<()>{
 for declaration in &program.types{let name=match declaration{TypeDecl::Struct(s)=>&s.name,TypeDecl::Enum(e)=>&e.name};
  if name=="Shared"||name.starts_with(PREFIX){return fail("reserved Shared type identifier");}
 }
 for item in &program.items{match item{
  Item::Function(f)if f.name.starts_with(PREFIX)||operation(&f.name)=>return fail("reserved Shared function identifier"),
  Item::Actor(a)if a.name.starts_with(PREFIX)=>return fail("reserved Shared Actor identifier"),_=>{},
 }}Ok(())
}
pub fn external(name:&str)->bool{name.starts_with("__ucell_local_op_")&&(name.contains("__ucell_shared_actor_")||name=="__ucell_local_op_ref_cancel_request_0")}
#[derive(Clone,Default)]
pub struct Registry{payloads:Vec<Type>}
impl Registry{
 pub fn restore(&self,t:&Type)->Type{if let Some(payload)=self.payloads.iter().find(|p|format!("{PREFIX}ref_{}",id(p))==t.name){return Type{name:"Shared".into(),arguments:vec![payload.clone()]};}Type{name:t.name.clone(),arguments:t.arguments.iter().map(|t|self.restore(t)).collect()}}
 pub fn display_name(&self,name:&str)->Option<String>{fn show(t:&Type)->String{if t.arguments.is_empty(){t.name.clone()}else{format!("{}<{}>",t.name,t.arguments.iter().map(show).collect::<Vec<_>>().join(","))}}self.payloads.iter().find(|p|format!("{PREFIX}ref_{}",id(p))==name).map(|p|format!("Shared<{}>",show(p)))}
 pub fn merge(&mut self,other:&Self){for p in &other.payloads{if !self.payloads.contains(p){self.payloads.push(p.clone());}}}
 pub fn retain_shapes<'a>(&mut self,shapes:impl IntoIterator<Item=&'a ucellc_mir::sum_layout::ValueShape>){
  use ucellc_mir::sum_layout::ValueShape as S;
  fn scan(s:&S,names:&mut HashSet<String>){match s{
   S::Struct{name,fields}=>{names.insert(name.clone());for(_,s)in fields{scan(s,names);}},
   S::Enum{name,variants}=>{names.insert(name.clone());for(_,s)in variants{if let Some(s)=s{scan(s,names);}}},
   S::Array(s,_)|S::Slice(s)|S::Vector(s)|S::Map(s)|S::Option(s)=>scan(s,names),S::Result(a,b)=>{scan(a,names);scan(b,names);},_=>{},
  }}
  fn dependencies(t:&Type,names:&mut HashSet<String>){if t.name=="Shared"&&t.arguments.len()==1{names.insert(format!("{PREFIX}ref_{}",id(&t.arguments[0])));}for t in &t.arguments{dependencies(t,names);}}
  let mut names=HashSet::new();for s in shapes{scan(s,&mut names);}
  loop{let old=names.len();for t in &self.payloads{if names.contains(&format!("{PREFIX}ref_{}",id(t))){dependencies(t,&mut names);}}if names.len()==old{break;}}
  self.payloads.retain(|t|names.contains(&format!("{PREFIX}ref_{}",id(t))));
 }
}
pub fn needed(program: &Program) -> bool {
    fn ty(t: &Type) -> bool {
        t.name == "Shared" || t.arguments.iter().any(ty)
    }
    fn expr(e: &E) -> bool {
        match e {
            E::Call { callee, arguments } => {
                matches!(bare(callee),E::Variable(n)if operation(n))
                    || expr(callee)
                    || arguments.iter().any(expr)
            }
            E::Unary { operand, .. } | E::Group(operand) | E::Field { base: operand, .. } => {
                expr(operand)
            }
            E::Binary { left, right, .. }
            | E::Index {
                base: left,
                index: right,
            } => expr(left) || expr(right),
            E::Record { fields, .. } => fields.iter().any(|(_, e)| expr(e)),
            E::Array(v) => v.iter().any(expr),
            E::Slice { base, start, end } => expr(base) || start.iter().chain(end).any(|e| expr(e)),
            _ => ast::comprehension::children(e).into_iter().any(expr),
        }
    }
    fn body(b: &[S]) -> bool {
        b.iter().any(|s| match s {
            S::Let { ty: t, value, .. } => t.as_ref().is_some_and(ty) || expr(value),
            S::Expr(e) | S::Return(Some(e)) => expr(e),
            S::Block(b) => body(b),
            S::For {
                iterable, body: b, ..
            } => expr(iterable) || body(b),
            S::While { condition, body: b } => expr(condition) || body(b),
            S::If {
                condition,
                then_body,
                else_body,
            } => expr(condition) || body(then_body) || body(else_body),
            S::Match { scrutinee, arms } => expr(scrutinee) || arms.iter().any(|a| body(&a.body)),
            _ => false,
        })
    }
    fn function(f: &Function) -> bool {
        f.params.iter().any(|p| ty(&p.ty)) || f.output.as_ref().is_some_and(ty) || body(&f.body)
    }
    program.types.iter().any(|d| match d {
        TypeDecl::Struct(s) => s.fields.iter().any(|p| ty(&p.ty)),
        TypeDecl::Enum(e) => e
            .variants
            .iter()
            .any(|v| v.payload.as_ref().is_some_and(ty)),
    }) || program.items.iter().any(|i| match i {
        Item::Function(f) => function(f),
        Item::Actor(a) => {
            a.params.iter().any(|p| ty(&p.ty))
                || a.state.iter().any(|s| ty(&s.ty) || expr(&s.initial))
                || a.handlers.iter().any(function)
        }
    })
}
fn bare(e: &E) -> &E {
    if let E::Group(e) = e {
        bare(e)
    } else {
        e
    }
}
fn normalize(t: &Type) -> Type {
    Type {
        name: if matches!(t.name.as_str(), "string" | "Text") {
            "String".into()
        } else {
            t.name.clone()
        },
        arguments: t.arguments.iter().map(normalize).collect(),
    }
}
fn key(t: &Type) -> String {
    format!(
        "{}<{}>",
        t.name,
        t.arguments.iter().map(key).collect::<Vec<_>>().join(",")
    )
}
fn id(t: &Type) -> String {
    let hash = Sha256::digest(key(&normalize(t)).as_bytes());
    hash[..10].iter().map(|b| format!("{b:02x}")).collect()
}
fn result(t: Type) -> Type {
    Type {
        name: "Result".into(),
        arguments: vec![t, plain("String")],
    }
}
fn payload(t: Option<&Type>) -> Option<Type> {
    let t = t?;
    if t.name == "Shared" && t.arguments.len() == 1 {
        Some(t.arguments[0].clone())
    } else if t.name == "Result" {
        payload(t.arguments.first())
    } else {
        None
    }
}
#[derive(Default)]
struct Cells(BTreeMap<String, Type>);
impl Cells {
    fn add(&mut self, t: &Type, variables: &[String]) -> Result<()> {
        if t.name == "Shared" {
            if t.arguments.len() != 1 {
                return fail("Shared requires one payload type");
            }
            fn variable(t: &Type, v: &[String]) -> bool {
                v.contains(&t.name) || t.arguments.iter().any(|t| variable(t, v))
            }
            if variable(&t.arguments[0], variables) {
                return fail(
                    "instantiate generic Shared payloads before cell expansion",
                );
            }
            let t = normalize(&t.arguments[0]);
            self.0.insert(key(&t), t);
            if self.0.len() > 32 {
                return fail("source exceeds 32 concrete Shared payloads");
            }
        }
        for t in &t.arguments {
            self.add(t, variables)?;
        }
        Ok(())
    }
    fn mapped(t: &Type) -> Type {
        if t.name == "Shared" {
            plain(&format!("{PREFIX}ref_{}", id(&t.arguments[0])))
        } else {
            Type {
                name: t.name.clone(),
                arguments: t.arguments.iter().map(Cells::mapped).collect(),
            }
        }
    }
}
struct Rewrite<'a> {
    cells: Cells,
    hints: Hints<'a>,
}
impl Rewrite<'_> {
    fn expr(&mut self, e: &E, expected: Option<&Type>) -> Result<E> {
        if let E::Call { callee, arguments } = e {
            if let E::Variable(name) = bare(callee) {
                if operation(name) {
                    let t=if name=="shared_new"{payload(expected).or_else(||arguments.first().and_then(|v|self.hints.ty(v,None)))}else{arguments.first().and_then(|v|payload(self.hints.ty(v,None).as_ref()))}
     .ok_or_else(||Error(format!("{name} requires an inferable Shared<T> receiver or a declared Shared<T> result")))?;
                    if name == "shared_add" && !matches!(t.name.as_str(), "u64" | "i64") {
                        return fail("shared_add requires Shared<u64> or Shared<i64>");
                    }
                    self.cells.add(
                        &Type {
                            name: "Shared".into(),
                            arguments: vec![t.clone()],
                        },
                        &[],
                    )?;
                    let mut args = vec![];
                    for (i, arg) in arguments.iter().enumerate() {
                        let hint = if name == "shared_new" || i == 1 {
                            Some(&t)
                        } else {
                            None
                        };
                        args.push(self.expr(arg, hint)?);
                    }
                    return Ok(E::Call {
                        callee: Box::new(E::Variable(format!(
                            "{PREFIX}{}_{}",
                            name.trim_start_matches("shared_"),
                            id(&t)
                        ))),
                        arguments: args,
                    });
                }
            }
            let hints = if let E::Variable(n) = bare(callee) {
                if n == "fn_ref" {
                    if let Some(E::Variable(target)) = arguments.first() {
                        let mut hints = vec![None];
                        hints.extend(self.hints.arguments(target, None, &arguments[1..]));
                        hints
                    } else {
                        vec![]
                    }
                } else {
                    self.hints.arguments(n, expected, arguments)
                }
            } else {
                self.hints
                    .ty(callee, None)
                    .filter(|t| t.name == "Fn")
                    .map(|t| {
                        t.arguments.split_last().map(|(_,args)|args.iter().cloned().map(Some).collect()).unwrap_or_default()
                    })
                    .unwrap_or_default()
            };
            return Ok(E::Call {
                callee: Box::new(self.expr(callee, None)?),
                arguments: arguments
                    .iter()
                    .enumerate()
                    .map(|(i, e)| self.expr(e, hints.get(i).and_then(Option::as_ref)))
                    .collect::<Result<_>>()?,
            });
        }
        if let E::Comprehension { output, qualifiers } = e {
            let old = self.hints.locals.clone();
            let mut next = vec![];
            for q in qualifiers {
                next.push(match q {
                    ast::Qualifier::Generate { name, iterable } => {
                        let t = child(self.hints.ty(iterable, None).as_ref(), 0);
                        let iterable = self.expr(iterable, None)?;
                        if let Some(t) = t {
                            self.hints.locals.insert(name.clone(), t);
                        }
                        ast::Qualifier::Generate {
                            name: name.clone(),
                            iterable,
                        }
                    }
                    ast::Qualifier::BinaryGenerate { name, iterable } => {
                        let iterable = self.expr(iterable, None)?;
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
                        let t = self.hints.ty(iterable, None);
                        let iterable = self.expr(iterable, None)?;
                        if let Some(t) = child(t.as_ref(), 0) {
                            self.hints.locals.insert(key.clone(), t);
                        }
                        if let Some(t) = child(t.as_ref(), 1) {
                            self.hints.locals.insert(value.clone(), t);
                        }
                        ast::Qualifier::MapGenerate {
                            key: key.clone(),
                            value: value.clone(),
                            iterable,
                        }
                    }
                    ast::Qualifier::Filter(e) => {
                        ast::Qualifier::Filter(self.expr(e, Some(&plain("bool")))?)
                    }
                });
            }
            let output = match output {
                ast::ComprehensionOutput::List(e) => ast::ComprehensionOutput::List(Box::new(
                    self.expr(e, child(expected, 0).as_ref())?,
                )),
                ast::ComprehensionOutput::Map { key, value } => ast::ComprehensionOutput::Map {
                    key: Box::new(self.expr(key, child(expected, 0).as_ref())?),
                    value: Box::new(self.expr(value, child(expected, 1).as_ref())?),
                },
                ast::ComprehensionOutput::Binary(v) => ast::ComprehensionOutput::Binary(
                    v.iter()
                        .map(|e| self.expr(e, Some(&plain("u64"))))
                        .collect::<Result<_>>()?,
                ),
            };
            self.hints.locals = old;
            return Ok(E::Comprehension {
                output,
                qualifiers: next,
            });
        }
        Ok(match e {
            E::Unary { operator, operand } => {
                let hint = if operator == "try" {
                    expected.cloned().map(result)
                } else {
                    expected.cloned()
                };
                E::Unary {
                    operator: operator.clone(),
                    operand: Box::new(self.expr(operand, hint.as_ref())?),
                }
            }
            E::Group(e) => E::Group(Box::new(self.expr(e, expected)?)),
            E::Binary {
                operator,
                left,
                right,
            } => {
                let hint = if matches!(operator.as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
                    self.hints.ty(left, None)
                } else {
                    expected.cloned()
                };
                E::Binary {
                    operator: operator.clone(),
                    left: Box::new(self.expr(left, None)?),
                    right: Box::new(self.expr(right, hint.as_ref())?),
                }
            }
            E::Record { name, fields } => E::Record {
                name: name.clone(),
                fields: fields
                    .iter()
                    .map(|(n, e)| {
                        let hint = self.hints.field(name, n);
                        Ok((n.clone(), self.expr(e, hint.as_ref())?))
                    })
                    .collect::<Result<_>>()?,
            },
            E::Array(v) => E::Array(
                v.iter()
                    .map(|e| self.expr(e, child(expected, 0).as_ref()))
                    .collect::<Result<_>>()?,
            ),
            E::MapLiteral(v) => E::MapLiteral(
                v.iter()
                    .map(|(k, v)| {
                        Ok((
                            self.expr(k, child(expected, 0).as_ref())?,
                            self.expr(v, child(expected, 1).as_ref())?,
                        ))
                    })
                    .collect::<Result<_>>()?,
            ),
            E::BinaryLiteral(v) => E::BinaryLiteral(
                v.iter()
                    .map(|e| self.expr(e, Some(&plain("u64"))))
                    .collect::<Result<_>>()?,
            ),
            E::Field { base, name } => E::Field {
                base: Box::new(self.expr(base, None)?),
                name: name.clone(),
            },
            E::Index { base, index } => E::Index {
                base: Box::new(self.expr(base, None)?),
                index: Box::new(self.expr(index, Some(&plain("u64")))?),
            },
            E::Slice { base, start, end } => E::Slice {
                base: Box::new(self.expr(base, None)?),
                start: start
                    .as_ref()
                    .map(|e| self.expr(e, None).map(Box::new))
                    .transpose()?,
                end: end
                    .as_ref()
                    .map(|e| self.expr(e, None).map(Box::new))
                    .transpose()?,
            },
            _ => e.clone(),
        })
    }
    fn scoped(&mut self, b: &[S], variables: &[String]) -> Result<Vec<S>> {
        let old = self.hints.locals.clone();
        let result = self.body(b, variables);
        self.hints.locals = old;
        result
    }
    fn body(&mut self, b: &[S], variables: &[String]) -> Result<Vec<S>> {
        b.iter()
            .map(|s| {
                Ok(match s {
                    S::Let { name, ty, value } => {
                        if let Some(t) = ty {
                            self.cells.add(t, variables)?;
                        }
                        let inferred = ty.clone().or_else(|| self.hints.ty(value, None));
                        let value = self.expr(value, inferred.as_ref())?;
                        if let Some(t) = inferred {
                            self.hints.locals.insert(name.clone(), t);
                        }
                        S::Let {
                            name: name.clone(),
                            ty: ty.as_ref().map(Cells::mapped),
                            value,
                        }
                    }
                    S::Expr(e) => S::Expr(self.expr(e, None)?),
                    S::Return(e) => {
                        let t = self.hints.result.clone();
                        S::Return(e.as_ref().map(|e| self.expr(e, t.as_ref())).transpose()?)
                    }
                    S::Block(b) => S::Block(self.scoped(b, variables)?),
                    S::If {
                        condition,
                        then_body,
                        else_body,
                    } => S::If {
                        condition: self.expr(condition, Some(&plain("bool")))?,
                        then_body: self.scoped(then_body, variables)?,
                        else_body: self.scoped(else_body, variables)?,
                    },
                    S::While { condition, body } => S::While {
                        condition: self.expr(condition, Some(&plain("bool")))?,
                        body: self.scoped(body, variables)?,
                    },
                    S::For {
                        name,
                        iterable,
                        body,
                    } => {
                        let t = child(self.hints.ty(iterable, None).as_ref(), 0);
                        let iterable = self.expr(iterable, None)?;
                        let old = self.hints.locals.clone();
                        if let Some(t) = t {
                            self.hints.locals.insert(name.clone(), t);
                        }
                        let body = self.body(body, variables)?;
                        self.hints.locals = old;
                        S::For {
                            name: name.clone(),
                            iterable,
                            body,
                        }
                    }
                    S::Match { scrutinee, arms } => {
                        let t = self.hints.ty(scrutinee, None);
                        let scrutinee = self.expr(scrutinee, None)?;
                        let old = self.hints.locals.clone();
                        let mut next = vec![];
                        for a in arms {
                            self.hints.locals = old.clone();
                            if let Some(t) = &t {
                                if matches!(t.name.as_str(), "Option" | "Result")
                                    || self
                                        .hints
                                        .program
                                        .types
                                        .iter()
                                        .any(|d| matches!(d,TypeDecl::Enum(e)if e.name==t.name))
                                {
                                    if let Some(p) = crate::control::matching::binding(
                                        t,
                                        &a.pattern,
                                        &self.hints.program.types,
                                    )? {
                                        self.hints.locals.insert(p.name, p.ty);
                                    }
                                }
                            }
                            next.push(ast::MatchArm {
                                pattern: a.pattern.clone(),
                                body: self.body(&a.body, variables)?,
                            });
                        }
                        self.hints.locals = old;
                        S::Match {
                            scrutinee,
                            arms: next,
                        }
                    }
                    _ => s.clone(),
                })
            })
            .collect()
    }
    fn function(&mut self, f: &Function) -> Result<Function> {
        let fields = std::mem::take(&mut self.hints.actor_fields);
        self.hints = Hints::new(self.hints.program, f);
        self.hints.actor_fields = fields;
        let mut out = f.clone();
        for p in &f.params {
            self.cells.add(&p.ty, &f.type_params)?;
        }
        if let Some(t) = &f.output {
            self.cells.add(t, &f.type_params)?;
        }
        out.body = self.body(&f.body, &f.type_params)?;
        for p in &mut out.params {
            p.ty = Cells::mapped(&p.ty);
        }
        out.output = f.output.as_ref().map(Cells::mapped);
        Ok(out)
    }
}
fn generated(t: &Type) -> Result<Program> {
    let n = id(t);
    let actor = format!("{PREFIX}actor_{n}");
    let reference = format!("{PREFIX}ref_{n}");
    let helper = |op: &str| format!("{PREFIX}{op}_{n}");
    // Interpolate compiler-owned identifiers only. The actual payload type is
    // substituted structurally after parsing the fixed scaffold.
    let mut source = format!(
        r#"struct {reference}{{target:ActorRef<{actor}>}}
 actor {actor}{{state{{value:Option<__SharedPayload>=None}}
 on Write(next:__SharedPayload)->bool{{state.value=Some(next);return true;}}
 on Read()->Option<__SharedPayload>{{return clone(state.value);}}
 on Swap(next:__SharedPayload)->Option<__SharedPayload>{{old=clone(state.value);state.value=Some(next);return old;}}
 "#
    );
    if matches!(t.name.as_str(), "u64" | "i64") {
        let guard = if t.name == "u64" {
            r#"if delta>18446744073709551615-current -> return Err("shared_add overflow"); end "#
        } else {
            r#"if delta>0 andalso current>9223372036854775807-delta -> return Err("shared_add overflow"); end if delta<0 andalso current<(-9223372036854775808)-delta -> return Err("shared_add overflow"); end "#
        };
        source.push_str(&format!(r#"on Add(delta:__SharedPayload)->Result<__SharedPayload,String>{{case clone(state.value) of Some(current) -> begin {guard}next:__SharedPayload=current+delta;state.value=Some(next);return Ok(next); end; None -> begin return Err("shared cell is not initialized"); end end}}"#));
    }
    source.push_str("}\n");
    let exchange = |method: &str, params: &str, args: &str, reply: &str, unwrap: bool| -> String {
        let returned = if method == "Add" {
            "return value;".into()
        } else if unwrap {
            r#"case value of Some(item) -> begin return Ok(item); end; None -> begin return Err("shared cell is not initialized"); end end"#.to_owned()
        } else {
            "return Ok(value);".into()
        };
        format!(
            r#"fn {}(cell:{reference}{params})->Result<{reply},String>{{
   case try_request(cell.target,{actor}::{method}({args})) of Err(error) -> begin return Err(error); end; Ok(pending) -> begin
    case receive(pending,{actor}::{method},1000) of Err(error) -> begin cancel_request(pending);return Err(error); end; Ok(response) -> begin case response of Some(value) -> begin {returned} end; None -> begin cancel_request(pending);return Err("shared operation timed out"); end end end end
   end end
  }}"#,
            helper(match method {
                "Read" => "get",
                "Write" => "set",
                "Swap" => "swap",
                _ => "add",
            })
        )
    };
    source.push_str(&exchange(
        "Write",
        ",next:__SharedPayload",
        "next",
        "bool",
        false,
    ));
    source.push_str(&exchange("Read", "", "", "__SharedPayload", true));
    source.push_str(&exchange(
        "Swap",
        ",next:__SharedPayload",
        "next",
        "__SharedPayload",
        true,
    ));
    if matches!(t.name.as_str(), "u64" | "i64") {
        source.push_str(&exchange(
            "Add",
            ",delta:__SharedPayload",
            "delta",
            "__SharedPayload",
            true,
        ));
    }
    source.push_str(&format!(r#"fn {}(value:__SharedPayload)->Result<{reference},String>{{
  cell:{reference}={reference}{{target:spawn({actor})}};
  case {}(cell,value) of Ok(done) -> begin return Ok(cell); end; Err(error) -> begin stop(cell.target,{actor});return Err(error); end end
 }}fn {}(cell:{reference}){{stop(cell.target,{actor});}}"#,helper("new"),helper("set"),helper("close")));
    let mut program =
        ast::parse(&source).map_err(|e| Error(format!("internal Shared scaffold: {e:?}")))?;
    let replacement = Cells::mapped(t);
    fn ty(t: &mut Type, replacement: &Type) {
        if t.name == "__SharedPayload" {
            *t = replacement.clone();
        } else {
            for t in &mut t.arguments {
                ty(t, replacement);
            }
        }
    }
    fn body(b: &mut [S], replacement: &Type) {
        for s in b {
            match s {
                S::Let { ty: Some(t), .. } => ty(t, replacement),
                S::Block(b) | S::For { body: b, .. } | S::While { body: b, .. } => {
                    body(b, replacement)
                }
                S::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    body(then_body, replacement);
                    body(else_body, replacement);
                }
                S::Match { arms, .. } => {
                    for a in arms {
                        body(&mut a.body, replacement);
                    }
                }
                _ => {}
            }
        }
    }
    fn function(f: &mut Function, replacement: &Type) {
        for p in &mut f.params {
            ty(&mut p.ty, replacement);
        }
        if let Some(t) = &mut f.output {
            ty(t, replacement);
        }
        body(&mut f.body, replacement);
    }
    for item in &mut program.items {
        match item {
            Item::Function(f) => function(f, &replacement),
            Item::Actor(a) => {
                for s in &mut a.state {
                    ty(&mut s.ty, &replacement);
                }
                for f in &mut a.handlers {
                    function(f, &replacement);
                }
            }
        }
    }
    Ok(program)
}
pub fn expand(program: &Program) -> Result<Program> {
 Ok(expand_registered(program)?.0)
}
pub fn expand_registered(program:&Program)->Result<(Program,Registry)>{
    if !needed(program) {
        return Ok((program.clone(),Registry::default()));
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
        cells: Cells::default(),
        hints: Hints::new(program, &dummy),
    };
    let mut out = program.clone();
    for d in &program.types {
        let (name, types) = match d {
            TypeDecl::Struct(s) => (&s.name, s.fields.iter().map(|p| &p.ty).collect::<Vec<_>>()),
            TypeDecl::Enum(e) => (
                &e.name,
                e.variants
                    .iter()
                    .filter_map(|v| v.payload.as_ref())
                    .collect(),
            ),
        };
        if name == "Shared" || name.starts_with(PREFIX) {
            return fail("reserved Shared type identifier");
        }
        for t in types {
            rewrite.cells.add(t, &[])?;
        }
    }
    for item in &mut out.items {
        rewrite.hints.actor_fields.clear();
        match item {
            Item::Function(f) => {
                if f.name.starts_with(PREFIX) || operation(&f.name) {
                    return fail("reserved Shared function identifier");
                }
                *f = rewrite.function(f)?;
            }
            Item::Actor(a) => {
                if a.name.starts_with(PREFIX) {
                    return fail("reserved Shared Actor identifier");
                }
                rewrite.hints.actor_fields = a
                    .state
                    .iter()
                    .map(|s| (s.name.clone(), s.ty.clone()))
                    .collect();
                for p in &mut a.params {
                    rewrite.cells.add(&p.ty, &[])?;
                    p.ty = Cells::mapped(&p.ty);
                }
                for s in &mut a.state {
                    rewrite.cells.add(&s.ty, &[])?;
                    s.initial = rewrite.expr(&s.initial, Some(&s.ty))?;
                    s.ty = Cells::mapped(&s.ty);
                }
                for f in &mut a.handlers {
                    *f = rewrite.function(f)?;
                }
            }
        }
    }
    for d in &mut out.types {
        match d {
            TypeDecl::Struct(s) => {
                for p in &mut s.fields {
                    p.ty = Cells::mapped(&p.ty);
                }
            }
            TypeDecl::Enum(e) => {
                for v in &mut e.variants {
                    v.payload = v.payload.as_ref().map(Cells::mapped);
                }
            }
        }
    }
    let mut names = HashSet::new();
    for t in rewrite.cells.0.values() {
        let added = generated(t)?;
        for i in added.items {
            let name = match &i {
                Item::Function(f) => &f.name,
                Item::Actor(a) => &a.name,
            };
            if !names.insert(name.clone()) {
                return fail("Shared generated identity collision");
            }
            out.items.push(i);
        }
        out.types.extend(added.types);
    }
    Ok((out,Registry{payloads:rewrite.cells.0.into_values().collect()}))
}
