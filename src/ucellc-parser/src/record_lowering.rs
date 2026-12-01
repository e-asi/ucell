//! Struct construction is finalized after the declaring module is linked.
//! Default expressions are private typed helpers, never caller AST splices.
use super::*;
use std::collections::{HashMap,HashSet,VecDeque};

pub const FIELD_MARKER:&str="__ucell_default_field_";
pub const UPDATE_PREFIX:&str="__ucell_record_update_";
pub fn field_helper_parts(name:&str)->Option<(&str,usize)>{
    let (owner,index)=name.rsplit_once(FIELD_MARKER)?;
    Some((owner,index.parse().ok()?))
}
pub fn field_helper_name(owner:&str,index:usize)->String{format!("{owner}{FIELD_MARKER}{index}")}

pub(super) fn materialize_defaults(types:&[TypeDecl],defaults:&mut HashMap<String,Vec<(String,Option<Expr>)>>,items:&mut Vec<Item>){
    for ty in types{
        let TypeDecl::Struct(s)=ty else{continue;};
        let Some(values)=defaults.remove(&s.name)else{continue;};
        if !values.iter().any(|(_,v)|v.is_some()){continue;}
        let helper=Function{name:String::new(),type_params:s.type_params.clone(),type_bounds:s.type_bounds.clone(),where_clause:s.where_clause.clone(),is_async:false,public:false,message_id:None,params:Vec::new(),output:None,body:Vec::new()};
        for (i,(_,value)) in values.into_iter().enumerate(){
            let Some(value)=value else{continue;};
            let ty=s.fields[i].ty.clone();
            let (type_params,type_bounds,where_clause)=call_lowering::default_generics(&helper,&ty);
            items.push(Item::Function(Function{name:field_helper_name(&s.name,i),type_params,type_bounds,where_clause,is_async:false,public:false,message_id:None,params:Vec::new(),output:Some(ty),body:vec![Statement::Return(Some(value))]}));
        }
    }
}
fn call(name:String,args:Vec<Expr>)->Expr{Expr::Call{callee:Box::new(Expr::Variable(name)),arguments:args}}
struct Lower<'a>{
    schemas:HashMap<String,&'a StructDecl>,
    defaults:HashMap<String,Option<Expr>>,
    adapters:HashMap<(String,Vec<usize>),String>,
    generated:Vec<Function>,next:usize,expanded:usize,error:Option<String>,
}
impl Lower<'_>{
    fn body(&mut self,body:&mut [Statement]){ast_walk::block(body,&mut |e|self.expr(e));}
    fn expr(&mut self,e:&mut Expr){
        if self.error.is_some(){return;}
        if let Expr::Call{callee,arguments}=e{
            if matches!(callee.as_ref(),Expr::Variable(name)if name==list_patterns::MATCH_SHAPE){
                if let Some(subject)=arguments.first_mut(){self.expr(subject);}
                return;
            }
        }
        ast_walk::children(e,&mut |child|self.expr(child));
        let Expr::Record{name,fields}=e else{return;};
        let Some(schema)=self.schemas.get(name).copied()else{
            if fields.is_empty()&&!matches!(name.as_str(),TUPLE_TYPE|CODE_CHANGE_STATE){self.error=Some(format!("unknown empty record {name}"));}
            return;
        };
        let base=fields.iter().position(|(field,_)|field==lc_sugar::RECORD_BASE_FIELD).map(|i|fields.remove(i).1);
        if let Some(base)=base{
            let positions:HashMap<&str,usize>=schema.fields.iter().enumerate().map(|(i,p)|(p.name.as_str(),i)).collect();
            let mut seen=HashSet::with_capacity(fields.len());
            let mut indices=Vec::with_capacity(fields.len());
            for (field,_) in fields.iter(){
                let Some(&index)=positions.get(field.as_str())else{
                    self.error=Some(format!("unknown field {field} in update of {name}"));return;
                };
                if !seen.insert(index){
                    self.error=Some(format!("duplicate field {field} in update of {name}"));return;
                }
                indices.push(index);
            }
            if self.expanded.saturating_add(schema.fields.len())>ast_budget::MAX_AST_NODES{
                self.error=Some("record expansion budget exceeded".into());return;
            }
            self.expanded+=schema.fields.len();
            // Generic updates obtain every field's expected type from the
            // original declaration, using the base value for inference.
            if !schema.type_params.is_empty(){
                let key=(name.clone(),indices.clone());
                let target=if let Some(target)=self.adapters.get(&key){target.clone()}else{
                    if self.generated.len()>=4096{self.error=Some("record update adapter budget exceeded".into());return;}
                    let target=format!("{UPDATE_PREFIX}{}",self.next);self.next+=1;
                    let ty=Type{name:name.clone(),arguments:schema.type_params.iter().map(|p|Type{name:p.clone(),arguments:Vec::new()}).collect()};
                    let base_name=format!("{TUPLE_BINDING_PREFIX}update_base");
                    let mut params=indices.iter().map(|i|Parameter{name:format!("__ucell_update_field_{i}"),ty:schema.fields[*i].ty.clone()}).collect::<Vec<_>>();
                    params.push(Parameter{name:base_name.clone(),ty:ty.clone()});
                    let full=schema.fields.iter().enumerate().map(|(i,p)|(p.name.clone(),if seen.contains(&i){Expr::Variable(format!("__ucell_update_field_{i}"))}else{Expr::Field{base:Box::new(Expr::Variable(base_name.clone())),name:p.name.clone()}})).collect();
                    self.generated.push(Function{name:target.clone(),type_params:schema.type_params.clone(),type_bounds:schema.type_bounds.clone(),where_clause:schema.where_clause.clone(),is_async:false,public:false,message_id:None,params,output:Some(ty),body:vec![Statement::Return(Some(Expr::Record{name:name.clone(),fields:full}))]});
                    self.adapters.insert(key,target.clone());target
                };
                let mut args=std::mem::take(fields).into_iter().map(|(_,v)|v).collect::<Vec<_>>();
                args.push(base);*e=call(target,args);return;
            }
            let id=self.next;self.next+=1;
            let mut body=Vec::with_capacity(fields.len()+2);
            for ((_,value),i) in std::mem::take(fields).into_iter().zip(&indices){
                body.push(Statement::Let{name:format!("__ucell_update_{id}_{i}"),ty:Some(schema.fields[*i].ty.clone()),value});
            }
            let base_name=format!("{TUPLE_BINDING_PREFIX}update_{id}");
            body.push(Statement::Let{name:base_name.clone(),ty:Some(Type{name:name.clone(),arguments:Vec::new()}),value:base});
            let full=schema.fields.iter().enumerate().map(|(i,p)|(p.name.clone(),if seen.contains(&i){Expr::Variable(format!("__ucell_update_{id}_{i}"))}else{Expr::Field{base:Box::new(Expr::Variable(base_name.clone())),name:p.name.clone()}})).collect();
            body.push(Statement::Expr(Expr::Record{name:name.clone(),fields:full}));
            *e=Expr::Case{scrutinee:Box::new(Expr::Boolean(true)),arms:vec![MatchArm{pattern:Pattern::Wildcard,body}]};
        }else if fields.len()<schema.fields.len(){
            // Build the membership index before mutating the field vector.
            let present:HashSet<&str>=fields.iter().map(|(n,_)|n.as_str()).collect();
            let missing:Vec<_>=schema.fields.iter().enumerate().filter(|(_,p)|!present.contains(p.name.as_str())).collect();
            for (i,p) in missing{
                let target=field_helper_name(name,i);
                if let Some(literal)=self.defaults.get(&target){
                    self.expanded+=1;
                    if self.expanded>ast_budget::MAX_AST_NODES{self.error=Some("record expansion budget exceeded".into());return;}
                    fields.push((p.name.clone(),literal.clone().unwrap_or_else(||call(target,vec![]))));
                }
            }
        }
    }
}
fn validate_cycles(items:&mut [Item])->Result<(),String>{
    fn refs(e:&mut Expr,out:&mut HashSet<String>){
        if let Expr::Call{callee,..}=e{if let Expr::Variable(n)=callee.as_ref(){if field_helper_parts(n).is_some(){out.insert(n.clone());}}}
        ast_walk::children(e,&mut |e|refs(e,out));
    }
    let mut edges=HashMap::new();
    for item in items{
        let Item::Function(f)=item else{continue;};
        if field_helper_parts(&f.name).is_none(){continue;}
        let mut out=HashSet::new();ast_walk::block(&mut f.body,&mut |e|refs(e,&mut out));
        edges.insert(f.name.clone(),out);
    }
    let mut indegree=edges.keys().map(|n|(n.clone(),0usize)).collect::<HashMap<_,_>>();
    for targets in edges.values(){for t in targets{if let Some(n)=indegree.get_mut(t){*n+=1;}}}
    let mut queue=indegree.iter().filter(|(_,n)|**n==0).map(|(k,_)|k.clone()).collect::<VecDeque<_>>();
    let mut visited=0;
    while let Some(n)=queue.pop_front(){visited+=1;for t in &edges[&n]{if let Some(i)=indegree.get_mut(t){*i-=1;if *i==0{queue.push_back(t.clone());}}}}
    if visited!=edges.len(){return Err("cyclic struct default expansion".into());}
    Ok(())
}
pub(super) fn finalize_records(program:&mut Program)->Result<(),String>{
    let schemas=program.types.iter().filter_map(|ty|match ty{TypeDecl::Struct(s)=>Some((s.name.clone(),s)),_=>None}).collect::<HashMap<_,_>>();
    let mut defaults=HashMap::new();
    for item in &program.items{
        let Item::Function(f)=item else{continue;};
        if field_helper_parts(&f.name).is_some(){
            let literal=if f.type_params.is_empty(){match f.body.as_slice(){[Statement::Return(Some(v @ (Expr::Integer(_)|Expr::UnsignedInteger(_)|Expr::WideInteger(_)|Expr::Float(_)|Expr::Boolean(_)|Expr::Char(_)|Expr::Atom(_)|Expr::String(_))))]=>Some(v.clone()),_=>None}}else{None};
            defaults.insert(f.name.clone(),literal);
        }
    }
    let mut lower=Lower{schemas,defaults,adapters:HashMap::new(),generated:Vec::new(),next:0,expanded:0,error:None};
    for item in &mut program.items{
        match item{
            Item::Function(f)=>lower.body(&mut f.body),
            Item::Actor(a)=>{for f in &mut a.state{lower.expr(&mut f.initial);}for h in &mut a.handlers{lower.body(&mut h.body);}for u in &mut a.upgrades{lower.body(&mut u.body);}},
        }
    }
    for t in &mut program.traits{for m in &mut t.methods{lower.body(&mut m.function.body);}}
    for i in &mut program.impls{for m in &mut i.methods{lower.body(&mut m.body);}}
    if let Some(error)=lower.error{return Err(error);}
    program.items.extend(lower.generated.into_iter().map(Item::Function));
    validate_cycles(&mut program.items)?;
    ast_budget::validate_program(program).map_err(|e|e.message)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn duplicate_update_fields_are_rejected_before_lowering(){
        for source in [
            "struct Point { x: i64, y: i64 } f(p: Point): Point -> Point { x: 1, x: 2, ..p }.",
            "struct Box<T> { x: T } f(p: Box<i64>): Box<i64> -> Box { x: 1, x: 2, ..p }.",
        ]{
            assert!(parse(source).is_err(),"duplicate update silently accepted: {source}");
        }
    }
    #[test]
    fn valid_record_update_preserves_schema(){
        assert!(parse("struct Point { x: i64, y: i64 } f(p: Point): Point -> Point { x: 1, ..p }.").is_ok());
    }
}
