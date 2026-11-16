//! One-shot dynamic entry lifecycle. Async main is a private, stateless Actor
//! Handler so scheduling, standard I/O and cleanup share the existing owner.
//! Prepared plans are validated before starting threads or submitting effects.
use std::sync::{Arc,atomic::Ordering,mpsc::RecvTimeoutError};
use std::collections::HashSet;
use std::time::{Duration,Instant};
use ucell_code_lifetime::CodeImage;
use ucell_runtime::Vm;
use ucell_nested_vm::{async_actor::Plan,scheduled_actor::{Service,Config},owned_async};
use ucellc_async_mir::{builtins,owned::SegmentExit};
use ucellc_mir::{sum_layout::{Value,ValueShape},value_wire};
use ucellc_parser::{Program,Item,Actor,Statement};
use crate::{Diagnostic,Execution,Mode,Options,Outcome,Runtime,Result};

const ENTRY_ACTOR:&str="__ucell_dynamic_entry";
fn error(stage:&'static str,code:&str,message:impl Into<String>)->Vec<Diagnostic>{vec![Diagnostic::new(stage,code,message)]}
pub(super) fn empty_outcome()->Outcome{Outcome{reply:None,output:Vec::new(),stats:Default::default(),error:None}}
struct Prepared{plan:Arc<Plan>,handler:u32,arguments:Vec<Value>,result:Option<ValueShape>,catalog:Option<Arc<ucell_nested_vm::local_actor::Catalog>>,image:Arc<CodeImage>,native:Option<ucell_nested_vm::native_segments::Registry>}
fn prepare(mut ast:Program,mode:Mode,entry:&str,runtime:&Runtime)->Result<Prepared>{
 if !ast.imports.is_empty(){return Err(error("link","E_IMPORTS","link async imports before evaluation"));}
 if runtime.actor.is_some()&&mode==Mode::Snippet{return Err(error("entry","E_ENTRY","Actor selection requires a complete program"));}
 if ast.items.iter().any(|item|match item{Item::Function(function)=>function.name.starts_with(ENTRY_ACTOR),Item::Actor(actor)=>actor.name.starts_with(ENTRY_ACTOR)}){
  return Err(error("entry","E_ENTRY","reserved dynamic entry name"));
 }
 if runtime.max_actors==0||runtime.max_actors>128||runtime.mailbox_capacity==0||runtime.mailbox_capacity>4096{
  return Err(error("arguments","E_ARGUMENTS","Actor capacity must be 1..=128 and mailbox capacity 1..=4096"));
 }
 if runtime.shutdown_grace.is_zero()||runtime.shutdown_grace>Duration::from_secs(600){return Err(error("arguments","E_ARGUMENTS","shutdown grace must be 1ms..600s"));}
 let local=ucellc_actor::local_actor::prepare(&ast).map_err(|e|error("actor","E_ACTOR_LANGUAGE",e.0))?;
 ast=local.program().clone();
 let (actor_name,handler_name)=if let Some(selected)=&runtime.actor{
  (selected.actor.clone(),selected.handler.clone())
 }else{
  if mode==Mode::Snippet{
   let typed=builtins::inject(&ast).map_err(|e|error("type","E_BUILTIN",e.0))?;
   let output=ucellc_hir::infer_async_tail(&typed,entry).map_err(|errors|errors.into_iter()
    .map(|e|Diagnostic::new("type",e.code,e.message)).collect::<Vec<_>>())?;
   if let Some(Item::Function(function))=ast.items.iter_mut().find(|item|matches!(item,Item::Function(function) if function.name==entry)){function.output=output;}
  }
  let mut function=ast.items.iter().find_map(|item|match item{Item::Function(function) if function.name==entry=>Some(function.clone()),_=>None})
   .ok_or_else(||error("entry","E_ENTRY","missing async entry"))?;
  if !function.params.is_empty()||!function.type_params.is_empty(){
   return Err(error("entry","E_ENTRY","managed main must be parameterless and concrete"));
  }
  function.is_async=true;
  function.name="Execute".into();function.message_id=Some(1);function.public=false;
  ast.items.push(Item::Actor(Actor{name:ENTRY_ACTOR.into(),state_version:None,params:Vec::new(),state:Vec::new(),
   handlers:vec![function],upgrades:Vec::new()}));
  (ENTRY_ACTOR.into(),"Execute".into())
 };
 let plan=Arc::new(Plan::compile(&ast,&actor_name,1).map_err(|fault|error("lower","E_ASYNC_MIR",ucellc_actor::local_actor::display_error(&format!("{fault:?}"))))?);
 let signature=plan.contract().handlers.iter().find(|handler|handler.name==handler_name)
  .or_else(||handler_name.parse::<u32>().ok().and_then(|id|plan.contract().handlers.iter().find(|handler|handler.id==id)))
  .ok_or_else(||error("entry","E_HANDLER",format!("unknown Handler {actor_name}.{handler_name}")))?;
 let arguments=runtime.actor.as_ref().map_or(&[][..],|entry|entry.arguments.as_slice());
 if arguments.len()!=signature.arguments.len(){return Err(error("entry","E_ARGUMENTS","Handler argument count differs from --arg count"));}
 if arguments.len()>64||arguments.iter().map(String::len).sum::<usize>()>crate::MAX_SOURCE_BYTES{
  return Err(error("input","E_SOURCE_LIMIT","Actor arguments exceed 64 values or 64 KiB source"));
 }
 let values=arguments.iter().zip(&signature.arguments).map(|(source,field)|constant(source,&field.shape)).collect::<Result<Vec<_>>>()?;
 let handler=signature.id;let result=signature.output.clone();
 let image=Arc::new(CodeImage::new(1,[0;32],1,()));
 let needs_local=plan.handler_program(handler).unwrap().functions().values().flat_map(|function|function.segments()).any(|segment|
  matches!(&segment.exit,SegmentExit::Await{callee,..} if builtins::is_local_actor(callee)));
 let catalog=if needs_local||runtime.node.is_some(){Some(Arc::new(ucell_nested_vm::local_actor::Catalog::compile(&local,Arc::clone(&image))
  .map_err(|fault|error("lower","E_ACTOR_CATALOG",ucellc_actor::local_actor::display_error(&format!("{fault:?}"))))?))}else{None};
 validate_handlers(&plan,&[handler],&local,catalog.as_deref(),runtime.io.is_some(),runtime.node.is_some())?;
 let mut plan=plan;let mut catalog=catalog;
 let native=if let Some(config)=&runtime.native{
  let mut programs=plan.native_programs();if let Some(catalog)=&catalog{for plan in catalog.plans().values(){programs.extend(plan.native_programs());}}
  let registry=ucell_nested_vm::native_segments::Registry::prepare(programs,config,runtime.check_only).map_err(|message|error("native","E_NATIVE_COMPILE",message))?;
  if !runtime.check_only{plan=Arc::new(plan.with_native(&registry).map_err(|message|error("native","E_NATIVE_COMPILE",message))?);catalog=catalog.map(|catalog|catalog.with_native(&registry).map(Arc::new)).transpose().map_err(|message|error("native","E_NATIVE_COMPILE",message))?;}
  Some(registry)
 }else{None};
 Ok(Prepared{plan,handler,arguments:values,result,catalog,image,native})
}
pub(crate) fn validate_handlers(plan:&Arc<Plan>,handlers:&[u32],local:&ucellc_actor::local_actor::Prepared,catalog:Option<&ucell_nested_vm::local_actor::Catalog>,allow_io:bool,allow_node:bool)->Result<()>{
 let mut queue=handlers.iter().map(|handler|(Arc::clone(plan),*handler)).collect::<Vec<_>>();let mut checked=HashSet::new();
 while let Some((current,handler))=queue.pop(){
 if !checked.insert((current.contract().actor_type_id,handler)){continue;}
 let program=current.handler_program(handler).unwrap();
 for function in program.functions().values(){
 for segment in function.segments(){
  if let SegmentExit::Await{callee,..}=&segment.exit{
   if builtins::is_local_actor(callee){
    let operation=local.operations().get(callee).ok_or_else(||error("actor","E_ACTOR_OPERATION","unknown generated Actor operation"))?;
    if ucellc_actor::local_actor::is_remote_operation(operation.kind){
     if !allow_node{return Err(error("profile","E_NODE_DISABLED","remote Actor operations require explicit node configuration"));}
     if let Some(handler)=operation.handler{
      let contract=catalog.and_then(|catalog|catalog.plans().get(&operation.actor)).ok_or_else(||error("actor","E_ACTOR_CATALOG","remote Actor contract missing"))?;
      validate_remote_handler(contract.contract(),handler)?;
     }
     continue;
    }
    if matches!(operation.kind,ucellc_actor::local_actor::Kind::Receive|ucellc_actor::local_actor::Kind::Post){continue;}
    if let Some(handler)=operation.handler{
     let target=catalog.and_then(|catalog|catalog.plans().get(&operation.actor)).ok_or_else(||error("actor","E_ACTOR_CATALOG","Actor plan missing"))?;
     queue.push((Arc::clone(target),handler));
    }
   }else if !builtins::is_builtin(callee)&&!program.functions().contains_key(callee){return Err(error("profile","E_UNHANDLED_AWAIT",format!("dynamic entry has no driver for async callee {callee}")));}
   if (builtins::is_io(callee)||builtins::is_socket_control(callee))&&!allow_io{return Err(error("profile","E_IO_DISABLED","standard I/O requires --allow-io"));}
  }
 }
 }
 }
 Ok(())
}
pub(crate) fn validate_remote_handler(contract:&ucellc_actor::nested_contract::ActorTypeContract,handler:u32)->Result<()>{
 let signature=contract.handlers.iter().find(|candidate|candidate.id==handler).ok_or_else(||error("profile","E_REMOTE_SCHEMA","unknown remote Handler"))?;
 if signature.arguments.len()>64{return Err(error("profile","E_REMOTE_SCHEMA","remote Handler supports at most 64 arguments"));}
 if signature.arguments.iter().any(|field|ucellc_actor::local_actor::is_reference(&field.shape))||signature.output.as_ref().is_some_and(ucellc_actor::local_actor::is_reference){
  return Err(error("profile","E_REMOTE_CAPABILITY","remote Handler arguments/results cannot contain runtime capabilities"));
 }Ok(())
}
pub(crate) fn constant(source:&str,shape:&ValueShape)->Result<Value>{
 if ucellc_actor::local_actor::is_reference(shape){return Err(error("arguments","E_ARGUMENT_TYPE","Actor capabilities must originate inside the current runtime"));}
 crate::check_source(source)?;
 let parsed=ucellc_parser::parse(&format!("fn __ucell_argument(){{ {source}; }}"))
  .map_err(|errors|error("arguments","E_ARGUMENTS",errors.into_iter().map(|e|e.message).collect::<Vec<_>>().join("; ")))?;
 let [Item::Function(function)]=parsed.items.as_slice() else{return Err(error("arguments","E_ARGUMENTS","--arg must be one constant expression"));};
 let [Statement::Expr(expression)]=function.body.as_slice() else{return Err(error("arguments","E_ARGUMENTS","--arg must be one constant expression"));};
 constant_expression(expression,shape)
}
pub(crate) fn constant_expression(expression:&ucellc_parser::Expr,shape:&ValueShape)->Result<Value>{
 if ucellc_actor::local_actor::is_reference(shape){return Err(error("arguments","E_ARGUMENT_TYPE","Actor capabilities cannot be imported as request constants"));}
 value_wire::constant_value(shape,expression).map_err(|e|error("arguments","E_ARGUMENT_TYPE",e.0))
}
pub(super) fn execute(ast:Program,mode:Mode,entry:&str,mut options:Options,mut runtime:Runtime)->Result<Execution>{
 let prepared=prepare(ast,mode,entry,&runtime)?;
 if runtime.check_only{return Ok(Execution{outcome:empty_outcome(),result_type:prepared.result,checked_only:true});}
 let _signals=if runtime.handle_signals{
  let guard=crate::shutdown_signals::Guard::install().map_err(|message|error("runtime","E_SIGNAL",message))?;
  runtime.process=runtime.process.with_shutdown_signal(crate::shutdown_signals::flag());Some(guard)
 }else{None};
 // A default total deadline bounds passive waits as well as active fuel.
 if options.deadline.is_none(){options.deadline=Some(Instant::now()+Duration::from_secs(30));}
 let mut outcome=empty_outcome();
 let mut stopping=None;
 let mut control=||{
  if options.cancel.as_ref().is_some_and(|flag|flag.load(Ordering::Acquire)){Some(ucell_nested_vm::eval::Error::Cancelled)}
  else{
   let now=Instant::now();
   if runtime.process.requested()&&stopping.is_none(){stopping=Some(now+runtime.shutdown_grace);}
   if stopping.is_some_and(|deadline|now>=deadline){Some(ucell_nested_vm::eval::Error::ShutdownTimeout)}
   else if options.deadline.is_some_and(|deadline|now>=deadline){Some(ucell_nested_vm::eval::Error::DeadlineExceeded)}else{None}
  }
 };
 if let Some(error)=control(){outcome.error=Some(error);return Ok(Execution{outcome,result_type:prepared.result,checked_only:false});}
 let node=runtime.node.as_ref().map(|config|config.start().map_err(|e|error("node","E_NODE_START",e))).transpose()?;
 let mut vm=Vm::new(1,256).map_err(|e|error("runtime","E_VM",format!("{e:?}")))?;
 let shared=prepared.catalog.as_ref().map(|_|Arc::new(owned_async::SharedBudget::new(options.fuel,options.max_output_bytes)));
 let config=Config{process:runtime.process.clone(),max_actors:if prepared.catalog.is_some(){runtime.max_actors}else{1},frame:owned_async::Options{fuel:options.fuel,deadline:options.deadline,cancel:None,
  max_depth:options.max_depth,max_memory_bytes:options.max_memory_bytes,max_output_bytes:options.max_output_bytes,shared:shared.clone()},..Default::default()};
 let service=if let Some(catalog)=&prepared.catalog{Service::attach_local_with_node(&vm,config,Arc::clone(catalog),runtime.mailbox_capacity,runtime.io,node)}else{match runtime.io{
  Some(io)=>Service::attach_with_io(&vm,config,io),None=>Service::attach(&vm,config),
 }}.map_err(|e|error("runtime","E_VM",format!("{e:?}")))?;
 let actor=service.spawn(Arc::clone(&prepared.plan),Arc::clone(&prepared.image),1)
  .map_err(|e|error("runtime","E_ACTOR",format!("{e:?}")))?;
 let call=actor.try_call(prepared.handler,prepared.arguments).map_err(|e|error("admission","E_ARGUMENTS",format!("{:?}",e.fault)))?;
 loop{
  if let Some(error)=control(){call.cancel();outcome.error=Some(error);break;}
  let timeout=options.deadline.map_or(Duration::from_millis(10),|deadline|deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(10)));
  match call.receiver().recv_timeout(timeout){
   Ok(Ok(wire))=>{
    if let Some(shape)=&prepared.result{
     match ucellc_actor::nested_contract::decode_typed(shape,&wire){
      Ok(value)=>outcome.reply=Some(value),Err(e)=>outcome.error=Some(ucell_nested_vm::eval::Error::InvalidValue(e.0)),
     }
    }
    break;
   },
   Ok(Err(fault))=>{outcome.error=Some(fault.into());break;},
   Err(RecvTimeoutError::Timeout)=>{},
   Err(RecvTimeoutError::Disconnected)=>{outcome.error=Some(ucell_nested_vm::eval::Error::Cancelled);break;},
  }
 }
 let report=call.report();
 if prepared.catalog.is_some(){
  while outcome.error.is_none()&&(service.pending()>0||service.local_stats().is_some_and(|stats|stats.inflight>0)){
   if let Some(error)=control(){outcome.error=Some(error);break;}
   if let Some(fault)=service.local_stats().and_then(|stats|stats.first_failure){outcome.error=Some(fault.into());break;}
   if let Some(fault)=shared.as_ref().and_then(|shared|shared.failure()){outcome.error=Some(fault.into());break;}
   std::thread::sleep(Duration::from_millis(5));
  }
  if let Some((report,stats))=service.shutdown_local_report(report){
   outcome.stats=report.stats;outcome.output=report.output;
   if outcome.error.is_none(){outcome.error=stats.first_failure.map(Into::into);}
  }
  if let Some(shared)=shared{outcome.stats.fuel_used=shared.fuel_used();if outcome.error.is_none(){outcome.error=shared.failure().map(Into::into);}}
 }else{outcome.stats=report.stats;outcome.output=report.output;service.shutdown();}
 vm.shutdown();
 if let Some(native)=prepared.native{native.write_usage().map_err(|message|error("native","E_NATIVE_REPORT",message))?;}
 Ok(Execution{outcome,result_type:prepared.result,checked_only:false})
}
