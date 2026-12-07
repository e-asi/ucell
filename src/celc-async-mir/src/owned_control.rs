//! Record-carrier adapter for the shared lexical CFG.
use super::*;
use crate::control;

pub(super) fn lower(program:&Program,source:&ast::Function,parameters:Vec<ValueShape>,result:Option<ValueShape>,
 helpers:&[ast::Function],helper_mir:Vec<Function>,keep_sync_tails:bool)->Result<OwnedPlan>{
 let graph=control::lower(program,&source.name,&[],keep_sync_tails)?;
 let source_spans=program.spans.get(&source.name).cloned();
 let mut await_calls:HashMap<String,VecDeque<nested::SourceLoc>>=HashMap::new();
 if let Some(s)=&source_spans{for (callee,loc) in &s.calls{await_calls.entry(callee.clone()).or_default().push_back(*loc);}}
 let mut segments=Vec::new();
 for (index,node) in graph.into_iter().enumerate(){
  let mut body=node.body;let mut values=Vec::new();let mut fields=Vec::new();
  let mut types=program.types.clone();
  let mut push=|ty:Type,value:Expr|{
   let name=format!("slot{}",fields.len());fields.push(Parameter{name:name.clone(),ty});values.push((name,value));
  };
  let (exit,output)=match node.exit{
   control::Exit::Match{scrutinee,arms}=>{
    let(ty,statement,targets)=control::matching::packet(scrutinee,arms,&mut types,index)?;body.push(statement);
    (SegmentExit::Match{targets},Some(ty))
   },
   control::Exit::Complete=>(SegmentExit::Complete,source.output.clone()),
   control::Exit::Await{callee,arguments,result,carry,bind_result,next}=>{
    let mut argument_shapes=Vec::new();
    // Evaluate all await arguments before reading the updated carried locals.
    for (ordinal,(parameter,value)) in arguments.into_iter().enumerate(){
     let name=format!("{PREFIX}argument{ordinal}");
     argument_shapes.push(shape(&parameter.ty,&program.types)?);
     body.push(Statement::Let{name:name.clone(),ty:Some(parameter.ty.clone()),value});
     push(parameter.ty,Expr::Variable(name));
    }
    for parameter in &carry{push(parameter.ty.clone(),clone_value(&parameter.name));}
    (SegmentExit::Await{callee,arguments:argument_shapes,result:result.as_ref().map(|ty|shape(ty,&program.types).map(std::sync::Arc::new)).transpose()?,
     carry:shapes(&carry,&program.types)?,bind_result,next},None)
   }
   control::Exit::Jump{next,carry}=>{
    for parameter in &carry{push(parameter.ty.clone(),clone_value(&parameter.name));}
    (SegmentExit::Jump{next,carry:shapes(&carry,&program.types)?},None)
   }
   control::Exit::Branch{condition,yes,no,carry}=>{
    let name=format!("{PREFIX}condition");let ty=Type{name:"bool".into(),arguments:vec![]};
    body.push(Statement::Let{name:name.clone(),ty:Some(ty.clone()),value:condition});push(ty,Expr::Variable(name));
    for parameter in &carry{push(parameter.ty.clone(),clone_value(&parameter.name));}
    (SegmentExit::Branch{yes,no,carry:shapes(&carry,&program.types)?},None)
   }
  };
  let output=if matches!(exit,SegmentExit::Complete|SegmentExit::Match{..}){output}else{
   if fields.is_empty(){fields.push(Parameter{name:"unit".into(),ty:Type{name:"bool".into(),arguments:vec![]}});values.push(("unit".into(),Expr::Boolean(false)));}
   if fields.len()>64{return fail("Owned async boundary exceeds 64 carried values/arguments");}
   let name=format!("{PREFIX}frame{index}");let ty=Type{name:name.clone(),arguments:vec![]};
   types.push(TypeDecl::Struct(ast::StructDecl{type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],name:name.clone(),fields,public:false}));
   shape(&ty,&types).map_err(|error|Error(format!("Owned async boundary must fit the 256-byte nominal layout: {}",error.0)))?;
   body.push(Statement::Return(Some(Expr::Record{name,fields:values})));Some(ty)
  };
  // Boundary reads must not resurrect a source value moved within this node.
  let function=ast::Function{name:format!("{PREFIX}segment{index}"),params:node.parameters.clone(),output:output.clone(),body:body.clone(),
   type_params:vec![],type_bounds:vec![],where_clause:vec![],is_async:false,public:false,message_id:None};
  let check=Program{aliases:Vec::new(),traits:Vec::new(),impls:Vec::new(),module:None,imports:vec![],types:types.clone(),items:std::iter::once(Item::Function(function)).chain(helpers.iter().cloned().map(Item::Function)).collect(),spans:HashMap::new()};
  let diagnostics=celc_ownership::check(&check);
  if !diagnostics.is_empty(){return fail(diagnostics.into_iter().map(|error|error.message).collect::<Vec<_>>().join("; "));}
  let await_loc=match &exit{
   SegmentExit::Await{callee,..}=>await_calls.get_mut(callee).and_then(VecDeque::pop_front),
   _=>None,
  };
  let function=compile_segment(types,node.parameters,output,body,index,helpers,source_spans.clone())?;
  segments.push(Segment{function,exit,await_loc});
 }
 let plan=OwnedPlan{name:source.name.clone(),parameters,result,segments,helpers:helper_mir};plan.verify()?;Ok(plan)
}
fn shapes(parameters:&[Parameter],types:&[TypeDecl])->Result<Vec<ValueShape>>{parameters.iter().map(|parameter|shape(&parameter.ty,types)).collect()}
fn clone_value(name:&str)->Expr{Expr::Call{callee:Box::new(Expr::Variable("clone".into())),arguments:vec![Expr::Variable(name.into())]}}
