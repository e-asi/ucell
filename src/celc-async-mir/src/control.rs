//! Shared lexical async CFG. Backends choose their own carried-value protocol.
//! No source continuation is duplicated, and loop back edges do not grow the
//! async call stack. Whole-source HIR/effect/ownership checks precede this pass.
use std::collections::{HashMap, HashSet};
use celc_parser::{self as ast, Expr, Item, Parameter, Statement, Type};
use super::{Error, Result, fail};
#[path = "control_inputs.rs"]
mod inputs;
#[path="expression_hints.rs"]pub(crate) mod hints;
#[path="control_propagation.rs"]mod propagation;
#[path="expression_places.rs"]mod places;
#[path="control_match.rs"]
pub(crate) mod matching;

pub const MAX_SEGMENTS: usize = 65_536;
const PREFIX: &str = "__cel_async_control_";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge { pub target: usize, pub slots: Vec<usize> }

pub(crate) struct Segment {
    pub parameters: Vec<Parameter>, pub body: Vec<Statement>, pub exit: Exit,
}
pub(crate) enum Exit {
    Match { scrutinee:Expr, arms:Vec<MatchTarget> },
    Complete,
    Await { callee: String, arguments: Vec<(Parameter, Expr)>, result: Option<Type>,
        carry: Vec<Parameter>, bind_result: bool, next: usize },
    Jump { next: usize, carry: Vec<Parameter> },
    Branch { condition: Expr, yes: Edge, no: Edge, carry: Vec<Parameter> },
}
enum End {
    Match { scrutinee:Expr, arms:Vec<(ast::Pattern,usize)> },
    Complete,
    Await { callee: String, arguments: Vec<(Parameter, Expr)>, result: Option<Type>,
        binding: Option<Parameter>, next: usize },
    Jump(usize), Branch { condition: Expr, yes: usize, no: usize },
}
struct Node { parameters: Vec<Parameter>, available: Vec<Parameter>, body: Vec<Statement>, end: End }
pub(crate) struct MatchTarget{pub pattern:ast::Pattern,pub target:usize,pub parameters:Vec<Parameter>}
impl End {
    fn targets(&self) -> Vec<usize> { match self {
        Self::Complete => vec![], Self::Await { next, .. } | Self::Jump(next) => vec![*next],
        Self::Branch { yes, no, .. } => vec![*yes, *no],
        Self::Match{arms,..}=>arms.iter().map(|(_,target)|*target).collect(),
    } }
    fn remap(&mut self, map: &[usize]) { match self {
        Self::Complete => {}, Self::Await { next, .. } | Self::Jump(next) => *next = map[*next],
        Self::Branch { yes, no, .. } => { *yes = map[*yes]; *no = map[*no]; },
            Self::Match{arms,..}=>for(_,target)in arms{*target=map[*target];},
    } }
}
/// Syntax-only suspension detection, shared with Actor return rewriting.
pub fn has_await(expr: &Expr) -> bool {
    match expr {
        Expr::Case { scrutinee, arms } => has_await(scrutinee) || arms.iter().any(|arm| arm.body.iter().any(statement_await)),
        Expr::Unary { operator, operand } => operator == "await" || has_await(operand),
        _ => children(expr).into_iter().any(has_await),
    }
}
fn children(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::Unary { operand, .. } | Expr::Group(operand) | Expr::Field { base: operand, .. }
        | Expr::Typed { expression: operand, .. } => vec![operand],
        Expr::Binary { left, right, .. } | Expr::Index { base: left, index: right } => vec![left, right],
        Expr::Call { callee, arguments } => std::iter::once(callee.as_ref()).chain(arguments).collect(),
        Expr::Record { fields, .. } => fields.iter().map(|(_, value)| value).collect(),
        Expr::Array(values) => values.iter().collect(),
        Expr::Slice { base, start, end } => std::iter::once(base.as_ref()).chain(start.iter().chain(end).map(Box::as_ref)).collect(),
        Expr::MapLiteral(_) | Expr::BinaryLiteral(_) | Expr::Comprehension { .. } => ast::comprehension::children(expr),
        _ => vec![],
    }
}
fn bodies(statement: &Statement) -> Vec<&Statement> {
    match statement {
        Statement::Block(body) | Statement::While { body, .. } | Statement::For { body, .. } => body.iter().collect(),
        Statement::If { then_body, else_body, .. } => then_body.iter().chain(else_body).collect(),
        Statement::Match { arms, .. } => arms.iter().flat_map(|arm| &arm.body).collect(),
        _ => vec![],
    }
}
fn expressions(statement: &Statement) -> Vec<&Expr> {
    match statement {
        Statement::Let { value, .. } | Statement::Expr(value) => vec![value],
        Statement::Return(value) => value.iter().collect(),
        Statement::If { condition, .. } | Statement::While { condition, .. } => vec![condition],
        Statement::For { iterable, .. } => vec![iterable], Statement::Match { scrutinee, .. } => vec![scrutinee],
        _ => vec![],
    }
}
pub fn statement_await(statement: &Statement) -> bool {
    expressions(statement).into_iter().any(has_await) || bodies(statement).into_iter().any(statement_await)
}
pub(crate) fn returns(statement: &Statement) -> bool {
    matches!(statement, Statement::Return(_))
        || expressions(statement).into_iter().any(expr_has_return)
        || bodies(statement).into_iter().any(returns)
}
fn rewrite_sync_loop_returns(body: &[Statement], early: &str) -> Option<Vec<Statement>> {
    let mut out = Vec::with_capacity(body.len());
    for stmt in body {
        // Conservatively bail out if any expression embeds a Case containing a Return.
        if expressions(stmt).into_iter().any(expr_has_return) {
            return None;
        }
        match stmt {
            Statement::While { .. } | Statement::For { .. } => {
                // Keep nested loops out of the single-break rewrite if they contain returns.
                if returns(stmt) { return None; }
                out.push(stmt.clone());
            }
            Statement::Return(Some(expr)) => {
                out.push(Statement::Expr(Expr::Binary {
                    operator: "=".into(),
                    left: Box::new(Expr::Variable(early.into())),
                    right: Box::new(Expr::Call {
                        callee: Box::new(Expr::Variable("Some".into())),
                        arguments: vec![expr.clone()],
                    }),
                }));
                out.push(Statement::Break);
            }
            Statement::Return(None) => return None,
            Statement::Block(inner) => out.push(Statement::Block(rewrite_sync_loop_returns(inner, early)?)),
            Statement::If { condition, then_body, else_body } => out.push(Statement::If {
                condition: condition.clone(),
                then_body: rewrite_sync_loop_returns(then_body, early)?,
                else_body: rewrite_sync_loop_returns(else_body, early)?,
            }),
            Statement::Match { scrutinee, arms } => {
                let mut new_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    new_arms.push(ast::MatchArm {
                        pattern: arm.pattern.clone(),
                        body: rewrite_sync_loop_returns(&arm.body, early)?,
                    });
                }
                out.push(Statement::Match { scrutinee: scrutinee.clone(), arms: new_arms });
            }
            _ => out.push(stmt.clone()),
        }
    }
    Some(out)
}
// A terminal Err arm may suspend during cleanup. Leave the match and success
// work in the loop and pass the error to the cleanup segment after breaking.
struct LoopError<'a> {
    outer: &'a [Parameter],
    types: &'a [ast::TypeDecl],
    early: &'a str,
    locals: Vec<Parameter>,
    exit: Option<(Parameter, Vec<Statement>)>,
}
impl LoopError<'_> {
    fn rewrite(&mut self, body: &mut [Statement]) -> Option<()> {
        let depth = self.locals.len();
        for statement in body {
            if let Statement::Let { name, ty: Some(ty), .. } = statement {
                self.locals.push(Parameter { name: name.clone(), ty: ty.clone() });
            }
            if !statement_await(statement) { continue; }
            match statement {
                Statement::Block(body) => self.rewrite(body)?,
                Statement::Match { scrutinee, arms } => self.outline_arm(scrutinee, arms)?,
                _ => return None,
            }
        }
        self.locals.truncate(depth);
        Some(())
    }

    fn outline_arm(&mut self, scrutinee: &Expr, arms: &mut [ast::MatchArm]) -> Option<()> {
        if self.exit.is_some() { return None; }
        let Expr::Variable(input) = bare(scrutinee) else { return None; };
        let ty = &self.locals.iter().rev().chain(self.outer.iter().rev()).find(|local| local.name == *input)?.ty;
        if ty.name != "Result" || arms.len() != 2 { return None; }
        let arm = arms.iter_mut().find(|arm|
            matches!(&arm.pattern, ast::Pattern::Variant { name, .. } if name == "Err"))?;
        let error = matching::binding(ty, &arm.pattern, self.types).ok()??;
        if self.outer.iter().any(|local| local.name == error.name) { return None; }
        let (Statement::Return(_), cleanup) = arm.body.split_last()? else { return None; };
        if cleanup.iter().any(|statement| escapes(statement, 0)) || ast::block_has_return(cleanup) {
            return None;
        }
        let mut used = HashSet::new();
        let bound = HashSet::from([error.name.clone()]);
        for statement in &arm.body { opaque_reads(statement, &mut used, &bound); }
        if self.locals.iter().any(|local| used.contains(&local.name)) { return None; }
        let save = Statement::Expr(Expr::Binary {
            operator: "=".into(),
            left: Box::new(Expr::Variable(self.early.into())),
            right: Box::new(Expr::Call {
                callee: Box::new(Expr::Variable("Some".into())),
                arguments: vec![Expr::Variable(error.name.clone())],
            }),
        });
        let cleanup = std::mem::replace(&mut arm.body, vec![save, Statement::Break]);
        self.exit = Some((error, cleanup));
        Some(())
    }
}
fn outline_loop_error(
    body: &[Statement], outer: &[Parameter], types: &[ast::TypeDecl], early: &str,
) -> Option<(Vec<Statement>, Parameter, Vec<Statement>)> {
    let mut body = body.to_vec();
    let mut rewrite = LoopError { outer, types, early, locals: Vec::new(), exit: None };
    rewrite.rewrite(&mut body)?;
    let (error, cleanup) = rewrite.exit?;
    if ast::block_has_return(&body) || body.iter().any(statement_await) { return None; }
    Some((body, error, cleanup))
}
fn expr_has_return(expr: &Expr) -> bool {
    match expr {
        Expr::Case { scrutinee, arms } => {
            expr_has_return(scrutinee) || arms.iter().any(|arm| arm.body.iter().any(returns))
        }
        _ => children(expr).into_iter().any(expr_has_return),
    }
}
fn escapes(statement: &Statement, loops: usize) -> bool {
    match statement {
        Statement::Return(_) => true,
        Statement::Break | Statement::Continue => loops == 0,
        Statement::While { body, .. } | Statement::For { body, .. } => body.iter().any(|statement| escapes(statement, loops + 1)),
        _ => bodies(statement).into_iter().any(|statement| escapes(statement, loops)),
    }
}
pub(crate) fn needed(source: &ast::Function) -> bool {
    if propagation::needed(&source.body){return true;}
    source.body.iter().enumerate().any(|(index, statement)| {
        (!bodies(statement).is_empty() && statement_await(statement)) ||
        expressions(statement).into_iter().any(inputs::needs_expression) ||
        (matches!(statement, Statement::If { .. } | Statement::While { .. } | Statement::For { .. } | Statement::Match{..}) &&
            expressions(statement).into_iter().any(has_await)) ||
        (returns(statement) && source.body[index + 1..].iter().any(statement_await))
    })
}
/// Expand source propagation before an Actor adapter changes its return ABI.
/// Callers must validate source types and ownership before this transformation.
pub fn expand_propagation(program:&ast::Program,function:&ast::Function)->Result<ast::Function>{propagation::expand(program,function)}
pub fn has_propagation(body:&[Statement])->bool{propagation::needed(body)}
fn bare(expr: &Expr) -> &Expr { if let Expr::Group(value) = expr { bare(value) } else { expr } }
fn await_call(expr: &Expr) -> Result<Option<(String, Vec<Expr>)>> {
    let Expr::Unary { operator, operand } = bare(expr) else { return Ok(None); };
    if operator != "await" { return Ok(None); }
    let Expr::Call { callee, arguments } = bare(operand) else { return fail("await requires a named call"); };
    let Expr::Variable(callee) = bare(callee) else { return fail("await requires a named call"); };
    if arguments.iter().any(has_await) { return fail("await inside call arguments is not supported"); }
    Ok(Some((callee.clone(), arguments.clone())))
}
#[derive(Clone, Copy)]
struct Loop { exit: usize, header: usize }
struct Builder<'a> { keep_sync_tails: bool, nodes: Vec<Node>, functions: HashMap<&'a str, &'a ast::Function>, types:&'a [ast::TypeDecl], awaits: usize, result: Option<Type> }
impl Builder<'_> {
    fn node(&mut self, parameters: Vec<Parameter>) -> Result<usize> {
        if self.nodes.len() == MAX_SEGMENTS { return fail(format!("async control flow exceeds {MAX_SEGMENTS} segments")); }
        let index = self.nodes.len();
        self.nodes.push(Node { available: parameters.clone(), parameters, body: vec![], end: End::Complete });
        Ok(index)
    }
    fn sequence(&mut self, source: &[Statement], env: Vec<Parameter>, end: Option<usize>, loop_: Option<Loop>) -> Result<usize> {
        let entry = self.node(env.clone())?;
        self.sequence_into(entry, source, env, end, loop_)?;
        Ok(entry)
    }
    fn sequence_into(&mut self, mut entry: usize, mut source: &[Statement], mut env: Vec<Parameter>, end: Option<usize>, loop_: Option<Loop>) -> Result<()> {
        'seq: loop {
        let sync_tail = if self.keep_sync_tails && loop_.is_none() && matches!(source.last(), Some(Statement::Return(_))) {
            // An explicit final return gives the entire suffix the source ABI, including
            // early returns inside its loops. A surrounding loop could own break/continue.
            Some(source.iter().rposition(statement_await).map_or(0, |index| index + 1))
        } else { None };
        for (index, statement) in source.iter().enumerate() {
            if sync_tail == Some(index) {
                self.nodes[entry].body.extend_from_slice(&source[index..]);
                self.nodes[entry].available = env;
                return Ok(());
            }
            match statement {
                Statement::If { condition, then_body, else_body } if statement_await(statement) || escapes(statement, 0) => {
                    if has_await(condition) { return fail("await in a condition is not supported"); }
                    let join = self.node(env.clone())?;
                    let yes = self.sequence(then_body, env.clone(), Some(join), loop_)?;
                    let no = self.sequence(else_body, env.clone(), Some(join), loop_)?;
                    self.nodes[entry].available = env.clone();
                    self.nodes[entry].end = End::Branch { condition: condition.clone(), yes, no };
                    entry = join;
                    source = &source[index + 1..];
                    continue 'seq;
                }
                Statement::While { condition, body } if statement_await(statement) || escapes(statement, 0) => {
                    if has_await(condition) { return fail("await in a loop condition is not supported"); }
                    if self.keep_sync_tails && loop_.is_none() && !expr_has_return(condition) {
                        let early = format!("{PREFIX}early{}", self.nodes.len());
                        let exit = if statement_await(statement) {
                            outline_loop_error(body, &env, self.types, &early)
                        } else {
                            self.result.clone().filter(|ty| ty.name != celc_parser::VOID_TYPE).and_then(|ty| {
                                let body = rewrite_sync_loop_returns(body, &early)?;
                                let name = format!("{PREFIX}ret{}", self.nodes.len());
                                let ret = Statement::Return(Some(Expr::Variable(name.clone())));
                                Some((body, Parameter { name, ty }, vec![ret]))
                            })
                        };
                        if let Some((body, binding, exit)) = exit {
                            let opt_ty = Type { name: "Option".into(), arguments: vec![binding.ty.clone()] };
                            self.nodes[entry].body.push(Statement::Let {
                                name: early.clone(), ty: Some(opt_ty.clone()), value: Expr::Variable("None".into()),
                            });
                            self.nodes[entry].body.push(Statement::While { condition: condition.clone(), body });
                            let join = self.node(env.clone())?;
                            let binding_name = binding.name.clone();
                            let mut exit_env = env.clone();
                            exit_env.push(binding);
                            let exit = self.sequence(&exit, exit_env, None, None)?;
                            self.nodes[entry].available = env.clone();
                            self.nodes[entry].available.push(Parameter { name: early.clone(), ty: opt_ty });
                            self.nodes[entry].end = End::Match {
                                scrutinee: Expr::Variable(early),
                                arms: vec![
                                    (ast::Pattern::Variant { name: "Some".into(), binding: Some(binding_name) }, exit),
                                    (ast::Pattern::Variant { name: "None".into(), binding: None }, join),
                                ],
                            };
                            entry = join;
                            source = &source[index + 1..];
                            continue 'seq;
                        }
                    }
                    let exit = self.node(env.clone())?;
                    let header = self.node(env.clone())?;
                    let yes = self.sequence(body, env.clone(), Some(header), Some(Loop { exit, header }))?;
                    self.nodes[header].end = End::Branch { condition: condition.clone(), yes, no: exit };
                    self.nodes[entry].available = env.clone();
                    self.nodes[entry].end = End::Jump(header);
                    entry = exit;
                    source = &source[index + 1..];
                    continue 'seq;
                }
                Statement::Block(body) if statement_await(statement) || escapes(statement, 0) => {
                    let join = self.node(env.clone())?;
                    let target = self.sequence(body, env.clone(), Some(join), loop_)?;
                    self.nodes[entry].available = env.clone(); self.nodes[entry].end = End::Jump(target);
                    entry = join;
                    source = &source[index + 1..];
                    continue 'seq;
                }
                Statement::Break | Statement::Continue => {
                    let loop_ = loop_.ok_or_else(|| Error("async loop control outside a loop".into()))?;
                    self.nodes[entry].available = env;
                    self.nodes[entry].end = End::Jump(if matches!(statement, Statement::Break) { loop_.exit } else { loop_.header });
                    return Ok(());
                }
                Statement::Match {scrutinee,arms} if statement_await(statement) || escapes(statement, 0) => {
                    let Expr::Variable(name)=bare(scrutinee) else{return fail("async match input was not normalized");};
                    let ty=env.iter().find(|parameter|&parameter.name==name).ok_or_else(||Error("async match input type is missing".into()))?.ty.clone();
                    let join=self.node(env.clone())?;
                    let mut targets=vec![];
                    for arm in arms{
                        let mut inner=env.clone();
                        if let Some(parameter)=matching::binding(&ty,&arm.pattern,self.types)?{inner.push(parameter);}
                        targets.push((arm.pattern.clone(),self.sequence(&arm.body,inner,Some(join),loop_)?));
                    }
                    self.nodes[entry].available=env.clone();
                    self.nodes[entry].end=End::Match{scrutinee:scrutinee.clone(),arms:targets};
                    entry = join;
                    source = &source[index + 1..];
                    continue 'seq;
                }
                _ => {},
            }
            let (call, binding, returning) = match statement {
                Statement::Let { name, ty, value } => (await_call(value)?,
                    Some(Parameter { name: name.clone(), ty: ty.clone().ok_or_else(|| Error("async local type is missing".into()))? }), false),
                Statement::Expr(value) => (await_call(value)?, None, false),
                Statement::Return(Some(value)) => (await_call(value)?, self.result.clone().map(|ty|
                    Parameter { name: format!("{PREFIX}reply{}", self.awaits), ty }), true),
                _ => (None, None, false),
            };
            if let Some((callee, arguments)) = call {
                self.awaits += 1;
                let target = self.functions.get(callee.as_str()).copied().ok_or_else(|| Error(format!("await needs a declared signature for {callee}")))?;
                if !target.is_async || !target.type_params.is_empty() || target.params.len() != arguments.len() {
                    return fail("await requires a concrete matching async signature");
                }
                let binding = binding.filter(|binding| binding.name != "_");
                if binding.as_ref().is_some_and(|binding| target.output.as_ref().map(celc_hir::Ty::from_ast) != Some(celc_hir::Ty::from_ast(&binding.ty))) {
                    return fail(format!("await {callee} result annotation {:?} differs from callee result {:?}",binding.as_ref().map(|b|&b.ty),target.output));
                }
                let mut resume = env.clone();
                if let Some(binding) = &binding { resume.push(binding.clone()); }
                if returning {
                    let continuation = vec![Statement::Return(binding.as_ref().map(|binding| Expr::Variable(binding.name.clone())))];
                    let next = self.sequence(&continuation, resume, None, loop_)?;
                    self.nodes[entry].available = env;
                    self.nodes[entry].end = End::Await { callee, arguments: target.params.iter().cloned().zip(arguments).collect(),
                        result: target.output.clone(), binding, next };
                    return Ok(());
                }
                let next = self.node(resume.clone())?;
                self.nodes[entry].available = env;
                self.nodes[entry].end = End::Await { callee, arguments: target.params.iter().cloned().zip(arguments).collect(),
                    result: target.output.clone(), binding, next };
                entry = next;
                source = &source[index + 1..];
                env = resume;
                continue 'seq;
            }
            if expressions(statement).into_iter().any(has_await) { return fail("await must initialize a local or be an expression/return statement"); }
            self.nodes[entry].body.push(statement.clone());
            if let Statement::Let { name, ty: Some(ty), .. } = statement {
                if name != "_" { env.push(Parameter { name: name.clone(), ty: ty.clone() }); }
            }
            if matches!(statement, Statement::Return(_)) {
                self.nodes[entry].available = env; return Ok(());
            }
        }
        self.nodes[entry].available = env;
        self.nodes[entry].end = if let Some(end) = end { End::Jump(end) } else {
            self.nodes[entry].body.push(Statement::Return(None)); End::Complete
        };
        return Ok(());
        }
    }
}
// Only a standalone assignment to a whole local kills its previous value. Field/index
// writes read the original root, and opaque synchronous control is conservative.
fn reads(expr: &Expr, used: &mut HashSet<String>, defined: &mut HashSet<String>) {
    match expr {
        Expr::Variable(name) => { if !defined.contains(name) { used.insert(name.clone()); } },
        Expr::Binary { operator, left, right } if matches!(operator.as_str(), "&&" | "||") => {
            reads(left, used, defined); reads(right, used, &mut defined.clone());
        }
        Expr::Case { scrutinee, arms } => {
            reads(scrutinee, used, defined);
            for arm in arms {
                let mut scope = defined.clone();
                if let ast::Pattern::Variant { binding: Some(name), .. } = &arm.pattern {
                    scope.insert(name.clone());
                }
                for statement in &arm.body {
                    opaque_reads(statement, used, &scope);
                    if let Statement::Let { name, .. } = statement { scope.insert(name.clone()); }
                }
            }
        }
        Expr::Comprehension { .. } => for child in children(expr) { reads(child, used, &mut defined.clone()); },
        _ => for child in children(expr) { reads(child, used, defined); },
    }
}
fn opaque_reads(statement: &Statement, used: &mut HashSet<String>, defined: &HashSet<String>) {
    for expr in expressions(statement) { reads(expr, used, &mut defined.clone()); }
    for child in bodies(statement) { opaque_reads(child, used, defined); }
}
pub(crate) fn lower(program: &ast::Program, function: &str, retained: &[Parameter], keep_sync_tails: bool) -> Result<Vec<Segment>> {
    let mut normalized = program.clone();
    let source = normalized.items.iter_mut().find_map(|item| match item {
        Item::Function(source) if source.name == function => Some(source), _ => None,
    }).ok_or_else(|| Error("async control function is missing".into()))?;
    if source.name.starts_with(PREFIX) || source.params.iter().any(|parameter| parameter.name.starts_with(PREFIX)) || reserved(&source.body) {
        return fail("async control identifiers are reserved for the compiler");
    }
    let inferred=celc_hir::infer_async_body(&normalized,function)
        .map_err(|errors| Error(errors.into_iter().map(|error|error.message).collect::<Vec<_>>().join("; ")))?;
    let expanded=propagation::expand(&normalized,&inferred)?;
    let body=inputs::expand(&normalized,&expanded,&mut 0)?;
    let source=normalized.items.iter_mut().find_map(|item|match item{Item::Function(f)if f.name==function=>Some(f),_=>None}).unwrap();
    *source=expanded;source.body=body;
    expand_for(&mut source.body, &mut 0)?;
    let mut source = celc_hir::infer_async_body(&normalized, function)
        .map_err(|errors| Error(errors.into_iter().map(|error| error.message).collect::<Vec<_>>().join("; ")))?;
    if source.output.is_some() {
        if let Some(Statement::Expr(value)) = source.body.last() {
            *source.body.last_mut().unwrap() = Statement::Return(Some(value.clone()));
        }
    }
    let functions = program.items.iter().filter_map(|item| match item {
        Item::Function(function) => Some((function.name.as_str(), function)), _ => None,
    }).collect();
    let mut builder = Builder { keep_sync_tails, nodes: vec![], functions, types:&program.types, awaits: 0, result: source.output.clone() };
    builder.sequence(&source.body, source.params.clone(), None, None)?;
    let mut reachable = HashSet::new(); let mut queue = vec![0];
    while let Some(index) = queue.pop() { if reachable.insert(index) { queue.extend(builder.nodes[index].end.targets()); } }
    let mut map = vec![usize::MAX; builder.nodes.len()];
    for (next, old) in (0..builder.nodes.len()).filter(|index| reachable.contains(index)).enumerate() { map[old] = next; }
    let mut nodes = builder.nodes.into_iter().enumerate().filter_map(|(index, mut node)| {
        if !reachable.contains(&index) { return None; } node.end.remap(&map); Some(node)
    }).collect::<Vec<_>>();
    let mut facts = Vec::new();
    for node in &nodes {
        let mut used = HashSet::new(); let mut defined = HashSet::new();
        for statement in &node.body {
            match statement {
                Statement::Let { name, value, .. } => { reads(value, &mut used, &mut defined); defined.insert(name.clone()); },
                Statement::Expr(value) => {
                    if let Some((name, right)) = assignment(value) { reads(right, &mut used, &mut defined); defined.insert(name.into()); }
                    else { reads(value, &mut used, &mut defined); }
                }
                Statement::Return(value) => if let Some(value) = value { reads(value, &mut used, &mut defined); },
                _ => opaque_reads(statement, &mut used, &defined),
            }
        }
        match &node.end {
            End::Complete => for value in retained { reads(&Expr::Variable(value.name.clone()), &mut used, &mut defined); },
            End::Await { arguments, .. } => for (_, value) in arguments { reads(value, &mut used, &mut defined); },
            End::Branch { condition, .. } => reads(condition, &mut used, &mut defined), End::Jump(_) => {},
            End::Match{scrutinee,..}=>reads(scrutinee,&mut used,&mut defined),
        }
        facts.push((used, defined));
    }
    let mut live = vec![HashSet::new(); nodes.len()];
    let mut iterations = 0usize;
    loop {
        let mut changed = false;
        for index in (0..nodes.len()).rev() {
            iterations += 1;
            if iterations > 1_048_576 { return fail("async liveness analysis exceeds its work budget"); }
            let mut out = HashSet::new();
            for next in nodes[index].end.targets() { out.extend(live[next].iter().cloned()); }
            if let End::Await { binding: Some(binding), .. } = &nodes[index].end { out.remove(&binding.name); }
            out.retain(|name| !facts[index].1.contains(name));
            out.extend(facts[index].0.iter().cloned());
            // Local names in opaque scopes never become frame parameters.
            out.retain(|name| nodes[index].parameters.iter().any(|parameter| &parameter.name == name));
            if out != live[index] { live[index] = out; changed = true; }
        }
        if !changed { break; }
    }
    for (index, node) in nodes.iter_mut().enumerate().skip(1) { node.parameters.retain(|parameter| live[index].contains(&parameter.name)); }
    let mut output = Vec::new();
    for node in &nodes {
        let ensure = |parameters: &[Parameter]| -> Result<()> {
            if parameters.iter().any(|parameter| !node.available.iter().any(|actual| actual.name == parameter.name && actual.ty == parameter.ty)) {
                return fail("async edge refers to an unavailable or differently typed local");
            } Ok(())
        };
        let exit = match &node.end {
            End::Match{scrutinee,arms}=>{
                let targets=arms.iter().map(|(pattern,target)|{
                    let parameters=nodes[*target].parameters.clone();
                    let ordinary=parameters.iter().filter(|parameter|!matches!(pattern,ast::Pattern::Variant{binding:Some(name),..} if name==&parameter.name)).cloned().collect::<Vec<_>>();
                    ensure(&ordinary)?;
                    Ok(MatchTarget{pattern:pattern.clone(),target:*target,parameters})
                }).collect::<Result<_>>()?;
                Exit::Match{scrutinee:scrutinee.clone(),arms:targets}
            },
            End::Complete => { ensure(retained)?; Exit::Complete },
            End::Await { callee, arguments, result, binding, next } => {
                let carry = nodes[*next].parameters.iter().filter(|parameter| binding.as_ref().is_none_or(|binding| binding.name != parameter.name)).cloned().collect::<Vec<_>>();
                ensure(&carry)?;
                Exit::Await { callee: callee.clone(), arguments: arguments.clone(), result: result.clone(), carry,
                    bind_result: binding.as_ref().is_some_and(|binding| nodes[*next].parameters.iter().any(|parameter| parameter.name == binding.name)), next: *next }
            }
            End::Jump(next) => { let carry = nodes[*next].parameters.clone(); ensure(&carry)?; Exit::Jump { next: *next, carry } },
            End::Branch { condition, yes, no } => {
                let carry = node.available.iter().filter(|parameter| nodes[*yes].parameters.iter().chain(&nodes[*no].parameters)
                    .any(|target| target.name == parameter.name)).cloned().collect::<Vec<_>>();
                let edge = |target: usize| -> Result<Edge> {
                    ensure(&nodes[target].parameters)?;
                    let slots = nodes[target].parameters.iter().map(|parameter| carry.iter().position(|value| value.name == parameter.name)
                        .ok_or_else(|| Error("async branch local is missing".into()))).collect::<Result<_>>()?;
                    Ok(Edge { target, slots })
                };
                Exit::Branch { condition: condition.clone(), yes: edge(*yes)?, no: edge(*no)?, carry }
            }
        };
        // A whole-local reinitialization need not carry the dead old value.
        // Reintroduce that lexical slot as a typed let in its new MIR segment.
        let mut declared = node.parameters.iter().map(|parameter| parameter.name.clone()).collect::<HashSet<_>>();
        let mut body = node.body.clone();
        for statement in &mut body {
            if let Statement::Expr(value) = statement {
                if let Some((name, right)) = assignment(value) {
                    if !declared.contains(name) {
                        let parameter = node.available.iter().find(|parameter| parameter.name == name)
                            .ok_or_else(|| Error("async assignment target type is missing".into()))?;
                        *statement = Statement::Let { name: name.into(), ty: Some(parameter.ty.clone()), value: right.clone() };
                    }
                }
            }
            if let Statement::Let { name, .. } = statement { declared.insert(name.clone()); }
        }
        output.push(Segment { parameters: node.parameters.clone(), body, exit });
    }
    Ok(output)
}
fn reserved(body: &[Statement]) -> bool {
    body.iter().any(|statement| {
        let local = match statement {
            Statement::Let { name, .. } | Statement::For { name, .. } => name.starts_with(PREFIX),
            Statement::Match { arms, .. } => arms.iter().any(|arm| matches!(&arm.pattern,
                ast::Pattern::Variant { binding: Some(name), .. } if name.starts_with(PREFIX))),
            _ => false,
        };
        local || bodies(statement).iter().any(|statement| reserved(std::slice::from_ref(*statement)))
    })
}
// A collection for loop owns one snapshot, reads each element as an independent
// value and advances its private cursor before user code (including continue).
// All generated names remain inside a lexical block and never become Shell bindings.
fn expand_for_expr(expr: &mut Expr, ordinal: &mut usize) -> Result<()> {
    match expr {
        Expr::Case { scrutinee, arms } => {
            expand_for_expr(scrutinee, ordinal)?;
            for arm in arms { expand_for(&mut arm.body, ordinal)?; }
        }
        Expr::Unary { operand, .. } | Expr::Group(operand) | Expr::Field { base: operand, .. }
        | Expr::Typed { expression: operand, .. } => expand_for_expr(operand, ordinal)?,
        Expr::Binary { left, right, .. } | Expr::Index { base: left, index: right } => {
            expand_for_expr(left, ordinal)?; expand_for_expr(right, ordinal)?;
        }
        Expr::Call { callee, arguments } => {
            expand_for_expr(callee, ordinal)?;
            for arg in arguments { expand_for_expr(arg, ordinal)?; }
        }
        Expr::Record { fields, .. } => for (_, v) in fields { expand_for_expr(v, ordinal)?; },
        Expr::Array(values) => for v in values { expand_for_expr(v, ordinal)?; },
        Expr::Slice { base, start, end } => {
            expand_for_expr(base, ordinal)?;
            if let Some(s) = start { expand_for_expr(s, ordinal)?; }
            if let Some(e) = end { expand_for_expr(e, ordinal)?; }
        }
        Expr::MapLiteral(entries) => for (k, v) in entries { expand_for_expr(k, ordinal)?; expand_for_expr(v, ordinal)?; },
        Expr::BinaryLiteral(values) => for v in values { expand_for_expr(v, ordinal)?; },
        Expr::Comprehension { output, qualifiers } => {
            match output {
                ast::ComprehensionOutput::List(value) => expand_for_expr(value, ordinal)?,
                ast::ComprehensionOutput::Map { key, value } => {
                    expand_for_expr(key, ordinal)?;
                    expand_for_expr(value, ordinal)?;
                }
                ast::ComprehensionOutput::Binary(values) => for v in values { expand_for_expr(v, ordinal)?; },
            }
            for qualifier in qualifiers {
                match qualifier {
                    ast::Qualifier::Generate { iterable, .. }
                    | ast::Qualifier::MapGenerate { iterable, .. }
                    | ast::Qualifier::BinaryGenerate { iterable, .. } => expand_for_expr(iterable, ordinal)?,
                    ast::Qualifier::Filter(condition) => expand_for_expr(condition, ordinal)?,
                }
            }
        }
        _ => {}
    }
    Ok(())
}
fn expand_for(body: &mut Vec<Statement>, ordinal: &mut usize) -> Result<()> {
    for statement in body {
        match statement {
            Statement::Let { value, .. } | Statement::Expr(value) | Statement::Return(Some(value)) => expand_for_expr(value, ordinal)?,
            Statement::Block(body) => expand_for(body, ordinal)?,
            Statement::While { condition, body } => { expand_for_expr(condition, ordinal)?; expand_for(body, ordinal)?; },
            Statement::If { condition, then_body, else_body } => {
                expand_for_expr(condition, ordinal)?;
                expand_for(then_body, ordinal)?;
                expand_for(else_body, ordinal)?;
            }
            Statement::Match { scrutinee, arms } => {
                expand_for_expr(scrutinee, ordinal)?;
                for arm in arms { expand_for(&mut arm.body, ordinal)?; }
            }
            Statement::For { name, iterable, body } => {
                if has_await(iterable) { return fail("await in a for iterable is not supported"); }
                expand_for_expr(iterable, ordinal)?;
                let snapshot = format!("{PREFIX}collection{ordinal}");
                let cursor = format!("{PREFIX}cursor{ordinal}"); *ordinal += 1;
                expand_for(body, ordinal)?;
                let variable = |name: &str| Expr::Variable(name.into());
                let call = |name: &str, arguments| Expr::Call { callee: Box::new(variable(name)), arguments };
                let mut inner = vec![];
                if name != "_" { inner.push(Statement::Let { name: name.clone(), ty: None,
                    value: call("clone", vec![Expr::Index { base: Box::new(variable(&snapshot)), index: Box::new(variable(&cursor)) }]) }); }
                inner.push(Statement::Expr(Expr::Binary { operator: "+=".into(), left: Box::new(variable(&cursor)), right: Box::new(Expr::Integer(1)) }));
                inner.extend(body.iter().cloned());
                *statement = Statement::Block(vec![
                    Statement::Let { name: snapshot.clone(), ty: None, value: call("clone", vec![iterable.clone()]) },
                    Statement::Let { name: cursor.clone(), ty: Some(Type { name: "u64".into(), arguments: vec![] }), value: Expr::Integer(0) },
                    Statement::While { condition: Expr::Binary { operator: "<".into(), left: Box::new(variable(&cursor)),
                        right: Box::new(call("len", vec![variable(&snapshot)])) }, body: inner },
                ]);
            }
            _ => {},
        }
    } Ok(())
}
fn assignment(expr: &Expr) -> Option<(&str, &Expr)> {
    if let Expr::Binary { operator, left, right } = bare(expr) {
        if operator == "=" { if let Expr::Variable(name) = bare(left) { return Some((name, right)); } }
    } None
}

/// Validate a branch projection before indexing values or constructing a frame.
pub fn verify_edge(edge: &Edge, carry: &[celc_mir::sum_layout::ValueShape], parameters: &[celc_mir::sum_layout::ValueShape]) -> Result<()> {
    if edge.slots.len() != parameters.len() || edge.slots.windows(2).any(|pair| pair[0] >= pair[1]) ||
        edge.slots.iter().zip(parameters).any(|(index, shape)| carry.get(*index) != Some(shape)) {
        return fail("async branch projection differs from target parameters");
    } Ok(())
}
