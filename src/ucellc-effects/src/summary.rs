//! Conservative interprocedural effect summaries over resolved source AST.
//! Unknown/indirect calls are not assumed pure. The call-graph worklist adds
//! each effect bit at most once per function, including recursive SCCs.
use std::collections::{HashMap,HashSet,VecDeque};
use ucellc_parser::{ComprehensionOutput,Expr,Item,Pattern,Program,Qualifier,Statement};

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Effects(u16);
impl Effects{
    pub const READ:Self=Self(1<<0);
    pub const WRITE:Self=Self(1<<1);
    pub const ALLOCATE:Self=Self(1<<2);
    pub const SUSPEND:Self=Self(1<<3);
    pub const IO:Self=Self(1<<4);
    pub const MAY_FAIL:Self=Self(1<<5);
    pub const UNKNOWN:Self=Self(1<<6);
    pub const MAY_DIVERGE:Self=Self(1<<7);
    pub const READ_STATE:Self=Self(1<<8);
    pub fn contains(self,effect:Self)->bool{self.0&effect.0==effect.0}
    pub fn union(self,other:Self)->Self{Self(self.0|other.0)}
    fn add(&mut self,other:Self){*self=self.union(other);}
    /// Source-level candidate only; optimization requires typed effect,
    /// ownership and totality proofs in addition to this summary.
    pub fn is_effect_free_candidate(self)->bool{self.0&!Self::READ.0==0}
}

#[derive(Default)]
struct Local{
    effects:Effects,
    calls:HashSet<String>,
    bindings:HashSet<String>,
}
impl Local{
    fn bind(&mut self,name:&str){self.bindings.insert(name.to_owned());}
    fn body(&mut self,body:&[Statement]){
        for stmt in body{
            match stmt{
                Statement::Let{name,value,..}=>{self.expr(value);self.bind(name);}
                Statement::Return(Some(e))|Statement::Expr(e)=>self.expr(e),
                Statement::Return(None)|Statement::Break|Statement::Continue=>{},
                Statement::Block(b)=>self.body(b),
                Statement::If{condition,then_body,else_body}=>{
                    self.expr(condition);self.body(then_body);self.body(else_body);
                }
                Statement::While{condition,body}=>{
                    self.effects.add(Effects::MAY_DIVERGE);self.expr(condition);self.body(body);
                }
                Statement::For{name,iterable,body}=>{
                    self.effects.add(Effects::MAY_FAIL);self.expr(iterable);self.bind(name);self.body(body);
                }
                Statement::Match{scrutinee,arms}=>{
                    self.expr(scrutinee);
                    for arm in arms{
                        if let Pattern::Variant{binding:Some(name),..}=&arm.pattern{self.bind(name);}
                        self.body(&arm.body);
                    }
                }
            }
        }
    }
    fn expr(&mut self,e:&Expr){
        match e{
            Expr::Variable(name)=>{
                self.effects.add(Effects::READ);
                if name=="state"{self.effects.add(Effects::READ_STATE);}
            }
            Expr::Integer(_)|Expr::UnsignedInteger(_)|Expr::WideInteger(_)|Expr::Boolean(_)
            |Expr::Char(_)|Expr::Float(_)|Expr::Atom(_)=>{},
            Expr::String(_)=>self.effects.add(Effects::ALLOCATE),
            Expr::Group(e)|Expr::Typed{expression:e,..}=>self.expr(e),
            Expr::Case{scrutinee,arms}=>{
                self.expr(scrutinee);
                for arm in arms{
                    if let Pattern::Variant{binding:Some(name),..}=&arm.pattern{self.bind(name);}
                    self.body(&arm.body);
                }
            }
            Expr::Unary{operator,operand}=>{
                match operator.as_str(){
                    "await"=>self.effects.add(Effects::SUSPEND.union(Effects::MAY_FAIL)),
                    "try"|"-"=>self.effects.add(Effects::MAY_FAIL),
                    "!"|"bnot"|"&"=>{},
                    _=>self.effects.add(Effects::MAY_FAIL),
                }
                self.expr(operand);
            }
            Expr::Binary{operator,left,right}=>{
                match operator.as_str(){
                    "="|"+="|"-="|"*="|"/="|"%="=>self.effects.add(Effects::WRITE.union(Effects::MAY_FAIL)),
                    "=="|"!="|"=:="|"=/="|"<"|"<="|">"|">="|"&&"|"||"|"band"|"bor"|"bxor"=>{},
                    _=>self.effects.add(Effects::MAY_FAIL),
                }
                self.expr(left);self.expr(right);
            }
            Expr::Call{callee,arguments}=>{
                let mut target=callee.as_ref();
                while let Expr::Group(inner)|Expr::Typed{expression:inner,..}=target{target=inner;}
                if let Expr::Variable(name)=target{self.calls.insert(name.clone());}
                else{self.expr(callee);self.effects.add(Effects::UNKNOWN.union(Effects::MAY_FAIL));}
                for arg in arguments{self.expr(arg);}
            }
            Expr::Field{base,..}=>self.expr(base),
            Expr::Index{base,index}=>{self.effects.add(Effects::MAY_FAIL);self.expr(base);self.expr(index);}
            Expr::Slice{base,start,end}=>{
                self.effects.add(Effects::ALLOCATE.union(Effects::MAY_FAIL));self.expr(base);
                for bound in start.iter().chain(end){self.expr(bound);}
            }
            Expr::Record{fields,..}=>{
                self.effects.add(Effects::ALLOCATE);
                for (_,v) in fields{self.expr(v);}
            }
            Expr::Array(v)|Expr::BinaryLiteral(v)=>{
                self.effects.add(Effects::ALLOCATE.union(Effects::MAY_FAIL));
                for e in v{self.expr(e);}
            }
            Expr::MapLiteral(entries)=>{
                self.effects.add(Effects::ALLOCATE.union(Effects::MAY_FAIL));
                for (k,v) in entries{self.expr(k);self.expr(v);}
            }
            Expr::Comprehension{output,qualifiers}=>{
                self.effects.add(Effects::ALLOCATE.union(Effects::MAY_FAIL));
                for q in qualifiers{
                    match q{
                        Qualifier::Generate{name,iterable}|Qualifier::BinaryGenerate{name,iterable}=>{
                            self.expr(iterable);self.bind(name);
                        }
                        Qualifier::MapGenerate{key,value,iterable}=>{
                            self.expr(iterable);self.bind(key);self.bind(value);
                        }
                        Qualifier::Filter(e)=>self.expr(e),
                    }
                }
                match output{
                    ComprehensionOutput::List(e)=>self.expr(e),
                    ComprehensionOutput::Map{key,value}=>{self.expr(key);self.expr(value);}
                    ComprehensionOutput::Binary(v)=>for e in v{self.expr(e);},
                }
            }
        }
    }
}

fn builtin(name:&str)->Effects{
    match name{
        "Some"|"None"|"Ok"|"Err"=>Effects::ALLOCATE,
        "len"|"str_len"|"str_eq"|"vec_capacity"|"map_has"|"assert"=>Effects::MAY_FAIL,
        "print"|"print_i64"|"print_u64"|"print_bool"=>Effects::IO.union(Effects::MAY_FAIL),
        "call"|"receive"|"receive_call"|"select"|"wait_any"|"down"|"remote_down"|"node_down"|
        "child_ready"|"receive_exit"|"receive_remote_exit"|"remote_request"|
        "std::time::sleep_ms"|"std::process::wait_shutdown"=>
            Effects::SUSPEND.union(Effects::IO).union(Effects::MAY_FAIL),
        "spawn"|"stop"|"cancel_request"|"remote_spawn"|"remote_spawn_start"|
        "remote_group_members"|"remote_group_join"|"remote_group_leave"=>
            Effects::SUSPEND.union(Effects::WRITE).union(Effects::IO).union(Effects::MAY_FAIL),
        "send"|"request"=>
            Effects::WRITE.union(Effects::IO).union(Effects::MAY_FAIL),
        n if n.starts_with("std::fs::")||n.starts_with("std::net::")||
            n.starts_with("std::http2::")||n.starts_with("std::http3::")||
            n.starts_with("std::ws::")=>
            Effects::SUSPEND.union(Effects::IO).union(Effects::MAY_FAIL),
        "clone"|"str_concat"|"str_slice"|"str_clone"|"vec_clone"|"vec_from"|
        "vec_new"|"vec_with_capacity"|"map_new"|"binary_new"|"binary_concat"|"binary_slice"=>
            Effects::ALLOCATE.union(Effects::MAY_FAIL),
        "vec_push"|"vec_insert"|"vec_reserve"|"vec_clear"|"vec_pop"|"vec_remove"|
        "vec_extend"|"vec_truncate"|"vec_reverse"|"vec_swap"|"map_put"|"map_remove"|
        "map_clear"|"binary_push"|"binary_extend"|"binary_clear"|"str_push"|
        "str_insert"|"str_remove_range"|"str_replace_range"|"str_truncate"|"str_clear"=>
            Effects::WRITE.union(Effects::ALLOCATE).union(Effects::MAY_FAIL),
        n if ucellc_parser::value_builtins::signature(n).is_some()=>
            Effects::ALLOCATE.union(Effects::MAY_FAIL),
        _=>Effects::UNKNOWN.union(Effects::MAY_FAIL),
    }
}

/// Build summaries after source parsing/linked name resolution. Only direct
/// top-level functions form graph edges. A locally bound callable or
/// unresolved target is conservative UNKNOWN, not a proof of purity.
pub fn summarize(program:&Program)->Result<HashMap<String,Effects>,String>{
    ucellc_parser::ast_budget::validate_program(program).map_err(|e|e.message)?;
    Ok(summarize_checked(program))
}
pub(super) fn summarize_checked(program:&Program)->HashMap<String,Effects>{
    let functions=program.items.iter().filter_map(|item|match item{
        Item::Function(f)=>Some(f),_=>None,
    }).collect::<Vec<_>>();
    let mut by_name:HashMap<&str,Vec<usize>>=HashMap::new();
    let mut ambiguous=HashSet::new();
    for (i,&f) in functions.iter().enumerate(){
        let entry=by_name.entry(f.name.as_str()).or_default();
        if !entry.is_empty(){ambiguous.insert(f.name.as_str());}
        entry.push(i);
    }
    let mut effects=vec![Effects::default();functions.len()];
    let mut callers=vec![Vec::new();functions.len()];
    let mut outdegree=vec![0usize;functions.len()];
    for (i,f) in functions.iter().enumerate(){
        let mut local=Local::default();
        for param in &f.params{local.bind(&param.name);}
        local.body(&f.body);
        if f.is_async{local.effects.add(Effects::SUSPEND);}
        for call in &local.calls{
            if local.bindings.contains(call){
                local.effects.add(Effects::UNKNOWN.union(Effects::MAY_FAIL));
            }else if let Some(targets)=by_name.get(call.as_str()){
                if targets.len()>1{local.effects.add(Effects::UNKNOWN.union(Effects::MAY_FAIL));}
                for &target in targets{
                    callers[target].push(i);
                    outdegree[i]+=1;
                }
            }else{local.effects.add(builtin(call));}
        }
        effects[i]=local.effects;
    }
    // Remove acyclic leaves. Remaining nodes can reach a recursive SCC
    // and therefore cannot prove termination, even without a while loop.
    let mut leaves=outdegree.iter().enumerate().filter_map(|(i,&n)|(n==0).then_some(i)).collect::<VecDeque<_>>();
    while let Some(i)=leaves.pop_front(){
        for &caller in &callers[i]{
            outdegree[caller]-=1;
            if outdegree[caller]==0{leaves.push_back(caller);}
        }
    }
    for (i,n) in outdegree.into_iter().enumerate(){
        if n!=0{effects[i].add(Effects::MAY_DIVERGE);}
    }
    let mut work=(0..functions.len()).collect::<VecDeque<_>>();
    let mut queued=vec![true;functions.len()];
    while let Some(callee)=work.pop_front(){
        queued[callee]=false;
        let callee_effect=effects[callee];
        for &caller in &callers[callee]{
            let combined=effects[caller].union(callee_effect);
            if combined!=effects[caller]{
                effects[caller]=combined;
                if !queued[caller]{queued[caller]=true;work.push_back(caller);}
            }
        }
    }
    let mut out:HashMap<String,Effects>=HashMap::new();
    for (f,mut effect) in functions.iter().zip(effects){
        if ambiguous.contains(f.name.as_str()){effect.add(Effects::UNKNOWN);}
        out.entry(f.name.clone()).and_modify(|existing|existing.add(effect)).or_insert(effect);
    }
    out
}

pub(super) fn expression_effects(expr:&Expr,params:&[ucellc_parser::Parameter],summaries:&HashMap<String,Effects>)->Effects{
    let mut local=Local::default();
    for param in params{local.bind(&param.name);}
    local.expr(expr);
    for call in &local.calls{
        let effect=if local.bindings.contains(call){Effects::UNKNOWN.union(Effects::MAY_FAIL)}
        else{summaries.get(call).copied().unwrap_or_else(||builtin(call))};
        local.effects.add(effect);
    }
    local.effects
}

#[cfg(test)]
mod tests{
    use super::*;
    use ucellc_parser::parse;
    #[test]
    fn graph_propagates_suspension_and_unknown_effects_through_recursion(){
        let p=parse("async leaf(): i64 -> await remote(). a(flag: bool): i64 -> b(flag). b(flag: bool): i64 -> if flag -> leaf(); _ -> a(flag) end.").unwrap();
        let e=summarize(&p).unwrap();
        assert!(e["a"].contains(Effects::SUSPEND));
        assert!(e["a"].contains(Effects::UNKNOWN));
        assert!(e["a"].contains(Effects::MAY_DIVERGE));
        assert!(!e["a"].is_effect_free_candidate());
    }
    #[test]
    fn straight_line_copy_function_can_be_reorderable(){
        let p=parse("identity(x: i64): i64 -> x. forward(x: i64): i64 -> identity(x).").unwrap();
        let e=summarize(&p).unwrap();
        assert!(e["forward"].is_effect_free_candidate());
    }
}
