//! Persistent Shell cells backed by the same private Actor plans as .cer
//! services. Only this compiler-generated, non-I/O protocol is admitted here.
//! Host waits never occupy a scheduler worker. Each call settles before the
//! submission can publish bindings or collect its unreachable resource graph.
use std::collections::{BTreeMap,BTreeSet};
use std::sync::{Arc,atomic::Ordering,mpsc::RecvTimeoutError};
use std::time::{Duration,Instant};
use cel_code_lifetime::CodeImage;
use cel_runtime::Vm;
use celc_actor::{local_actor::{Prepared,Operation,Kind},nested_contract::decode_typed};
use celc_mir::sum_layout::{Value,ValueShape};
use crate::{async_actor::Plan,async_session::{Effects,EffectResult,EffectSignature},eval::{Error,Options,Stats},scheduled_actor::{Service,ScheduledActor}};

pub struct Compilation {
    plans:BTreeMap<String,Arc<Plan>>,operations:BTreeMap<String,Operation>,
    pub signatures:BTreeMap<String,EffectSignature>,image:Arc<CodeImage>,
}
impl Compilation {
    pub fn compile(source:&Prepared)->Result<Self,Error>{
        let image=Arc::new(CodeImage::new(1,[0;32],1,()));
        if source.actors().iter().any(|name|!name.starts_with("__cel_shared_actor_")){
            return Err(Error::InvalidPlan("Shell admits only compiler-generated Shared Actors".into()));
        }
        let plans=source.actors().iter().map(|name|Ok((name.clone(),Arc::new(Plan::compile(source.program(),name,image.state_schema)?))))
            .collect::<Result<_,Error>>()?;
        let mut operations=BTreeMap::new();let mut signatures=BTreeMap::new();
        for (name,operation) in source.operations(){
            if !celc_async_mir::shared::external(name){continue;}
            if !matches!(operation.kind,Kind::Spawn|Kind::Stop|Kind::TryRequest|Kind::Receive|Kind::CancelRequest){
                continue;
            }
            let function=source.program().items.iter().find_map(|item|match item{
                celc_parser::Item::Function(f)if &f.name==name=>Some(f),_=>None,
            }).ok_or_else(||Error::InvalidPlan("missing Shared effect declaration".into()))?;
            let shape=|t:&celc_parser::Type|ValueShape::parse_with_defs(t,&source.program().types).map_err(|e|Error::InvalidPlan(e.0));
            signatures.insert(name.clone(),EffectSignature{arguments:function.params.iter().map(|p|shape(&p.ty)).collect::<Result<_,_>>()?,result:function.output.as_ref().map(shape).transpose()?});
            operations.insert(name.clone(),operation.clone());
        }
        Ok(Self{plans,operations,signatures,image})
    }
}
struct Cell {name:String,plan:Arc<Plan>,actor:Arc<ScheduledActor>}
struct Reply {actor:String,handler:u32,value:Value}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct ResourceStats {pub live:usize,pub created:u64,pub collected:u64,pub pending:usize,pub retained_bytes:usize}
pub struct Backend {
    vm:Vm,service:Service,compilation:Compilation,cells:BTreeMap<u64,Cell>,
    replies:BTreeMap<cel_mailbox::Reference,Reply>,created:u64,collected:u64,
}
impl Backend {
    pub fn new(compilation:Compilation)->Result<Self,Error>{
        let vm=Vm::new(1,256).map_err(|e|Error::InvalidValue(format!("Shared VM: {e:?}")))?;
        let service=Service::attach(&vm,crate::scheduled_actor::Config{max_actors:64,..Default::default()})
            .map_err(|e|Error::InvalidValue(format!("Shared service: {e:?}")))?;
        Ok(Self{vm,service,compilation,cells:BTreeMap::new(),replies:BTreeMap::new(),created:0,collected:0})
    }
    pub fn validate(&self,next:&Compilation)->Result<(),Error>{
        for cell in self.cells.values().filter(|cell|!cell.actor.is_closed()){
            if let Some(plan)=next.plans.get(&cell.name){
                if cell.plan.contract().state!=plan.contract().state||cell.plan.contract().handlers!=plan.contract().handlers{
                    return Err(Error::InvalidValue("live Shared payload schema changed; close/drop its aliases before redefining the payload".into()));
                }
            }
        }Ok(())
    }
    pub fn install(&mut self,next:Compilation)->Result<(),Error>{self.validate(&next)?;self.compilation=next;Ok(())}
    fn contents(&self)->Result<Vec<(u64,ValueShape,Value)>,Error>{
        let mut result=Vec::new();
        for (id,cell) in &self.cells{if !cell.actor.is_closed(){
            let (_,state)=cell.actor.snapshot();
            for field in &cell.plan.contract().state{
                result.push((*id,field.shape.clone(),cell.plan.contract().read_state_field(&state,field.id).map_err(|e|Error::InvalidValue(e.0))?));
            }
        }}Ok(result)
    }
    pub fn state_shapes(&self)->Vec<ValueShape>{self.cells.values().filter(|c|!c.actor.is_closed()).flat_map(|c|c.plan.contract().state.iter().map(|f|f.shape.clone())).collect()}
    pub fn stats(&self)->ResourceStats{ResourceStats{live:self.cells.values().filter(|c|!c.actor.is_closed()).count(),created:self.created,collected:self.collected,pending:self.replies.len(),retained_bytes:self.retained_bytes().unwrap_or(usize::MAX)}}
    pub fn retained_bytes(&self)->Result<usize,Error>{
        let mut bytes=0usize;
        for (_,_,value) in self.contents()?{bytes=bytes.checked_add(crate::eval::logical_value_bytes(&value)?).ok_or(Error::MemoryExceeded)?;}
        for reply in self.replies.values(){bytes=bytes.checked_add(crate::eval::logical_value_bytes(&reply.value)?).ok_or(Error::MemoryExceeded)?;}
        Ok(bytes)
    }
    /// Trace typed roots, including closure captures and references inside
    /// other cells. Cycles without a retained binding are reclaimed together.
    /// Closing an alias wins even if stale aliases remain in saved values.
    pub fn collect<'a>(&mut self,roots:impl IntoIterator<Item=(&'a ValueShape,&'a Value)>)->Result<(),Error>{
        self.replies.clear();
        let contents=self.contents()?;let mut reachable=BTreeSet::new();let mut pending=Vec::new();
        for(shape,value)in roots{references(shape,value,self.service.domain(),&mut pending);}
        while let Some(id)=pending.pop(){if reachable.insert(id){
            for (_,shape,value)in contents.iter().filter(|(cell,_,_)|*cell==id){references(shape,value,self.service.domain(),&mut pending);}
        }}
        let retired=self.cells.iter().filter(|(id,cell)|!reachable.contains(id)||cell.actor.is_closed()).map(|(id,_)|*id).collect::<Vec<_>>();
        for id in retired{if let Some(cell)=self.cells.remove(&id){cell.actor.shutdown();self.service.remove(id);self.collected+=1;}}
        self.service.maintain();Ok(())
    }
    fn control(options:&Options)->Result<(),Error>{
        if options.cancel.as_ref().is_some_and(|c|c.load(Ordering::Acquire)){return Err(Error::Cancelled);}
        if options.deadline.is_some_and(|d|Instant::now()>=d){return Err(Error::DeadlineExceeded);}Ok(())
    }
    fn identity(&self,value:&Value)->Result<u64,Error>{
        let Value::Record(parts)=value else{return Err(Error::InvalidValue("missing Shared ActorRef".into()));};
        match parts.as_slice(){[Value::U64(domain),Value::U64(id)]if *domain==self.service.domain()=>Ok(*id),_=>Err(Error::InvalidValue("Shared reference belongs to a different session".into()))}
    }
    fn request(&mut self,operation:&Operation,mut arguments:Vec<Value>,options:&Options)->Result<EffectResult,Error>{
        if self.replies.len()>=128{return Ok(effect(err("Shared reply capacity reached")))}
        let id=self.identity(&arguments.remove(0))?;
        let Some(cell)=self.cells.get(&id).filter(|cell|cell.name==operation.actor&&!cell.actor.is_closed())else{return Ok(effect(err("Shared cell is closed")))};
        let handler=operation.handler.ok_or_else(||Error::InvalidPlan("missing Shared handler".into()))?;
        let retained=self.retained_bytes()?;
        if retained>=options.max_memory_bytes{return Err(Error::MemoryExceeded);}
        let private_deadline=Instant::now()+Duration::from_millis(1000);
        let call=match cell.actor.try_call_with_options(handler,arguments,crate::owned_async::Options{
            fuel:options.fuel,deadline:Some(options.deadline.map_or(private_deadline,|d|d.min(private_deadline))),cancel:None,max_depth:options.max_depth,
            max_memory_bytes:options.max_memory_bytes-retained,max_output_bytes:options.max_output_bytes,..Default::default()
        }){Ok(call)=>call,Err(rejected)=>return Ok(effect(err(format!("{:?}",rejected.fault))))};
        let mut interrupted=None;
        let result=loop{
            if interrupted.is_none(){if let Err(error)=Self::control(options){call.cancel();interrupted=Some(error);}}
            match call.receiver().recv_timeout(Duration::from_millis(5)){
                Ok(result)=>break result,Err(RecvTimeoutError::Timeout)=>continue,
                Err(RecvTimeoutError::Disconnected)=>break Err(crate::Fault::Cancelled),
            }
        };
        // Acquiring the snapshot lock also fences state commit and completion
        // report publication before tracing or releasing cell resources.
        let _=cell.actor.snapshot();let report=call.report();
        let mut stats=report.stats;stats.peak_memory_bytes=stats.peak_memory_bytes.saturating_add(retained);
        if let Some(error)=interrupted{return Ok(EffectResult{reply:None,stats,error:Some(error)});}
        let value=match result{
            Ok(wire)=>{let shape=cell.plan.contract().handlers.iter().find(|h|h.id==handler).and_then(|h|h.output.as_ref()).ok_or_else(||Error::InvalidPlan("Shared reply shape missing".into()))?;
                Value::Ok(Box::new(Value::Some(Box::new(decode_typed(shape,&wire).map_err(|e|Error::InvalidValue(e.0))?))))},
            Err(fault)=>{
                // Runtime budgets/cancellation stay submission failures. A
                // private operation timeout is a normal receive error.
                if fault==crate::Fault::DeadlineExceeded&&Self::control(options).is_ok(){err("shared operation timed out")}
                else{return Ok(EffectResult{reply:None,stats,error:Some(Error::from(fault))});}
            },
        };
        let reference=cel_mailbox::Reference::fresh().map_err(|e|Error::InvalidValue(format!("Shared request identity: {e:?}")))?;
        self.replies.insert(reference,Reply{actor:operation.actor.clone(),handler,value});
        stats.peak_memory_bytes=stats.peak_memory_bytes.max(self.retained_bytes()?.saturating_add(report.stats.peak_memory_bytes));
        if stats.peak_memory_bytes>options.max_memory_bytes{return Ok(EffectResult{reply:None,stats,error:Some(Error::MemoryExceeded)});}
        Ok(EffectResult{reply:Some(Value::Ok(Box::new(Value::Record(reference.parts().into_iter().map(Value::U64).collect())))),stats,error:None})
    }
}
impl Effects for Backend {
    fn retained_bytes(&self)->Result<usize,Error>{Backend::retained_bytes(self)}
    fn invoke(&mut self,name:&str,arguments:Vec<Value>,options:Options)->Result<EffectResult,Error>{
        Self::control(&options)?;
        let operation=self.compilation.operations.get(name).cloned().ok_or_else(||Error::InvalidPlan("unknown Shared effect".into()))?;
        let value=match operation.kind{
            Kind::Spawn=>{
                let plan=self.compilation.plans.get(&operation.actor).cloned().ok_or_else(||Error::InvalidPlan("Shared Actor plan missing".into()))?;
                let actor=self.service.spawn(Arc::clone(&plan),Arc::clone(&self.compilation.image),8).map_err(|e|Error::InvalidValue(format!("Shared spawn: {e:?}")))?;
                let id=actor.id();self.cells.insert(id,Cell{name:operation.actor,plan,actor});self.created+=1;
                Some(Value::Record(vec![Value::U64(self.service.domain()),Value::U64(id)]))
            },
            Kind::TryRequest=>return self.request(&operation,arguments,&options),
            Kind::Receive=>{
                let id=reference(&arguments[0])?;
                match self.replies.remove(&id){Some(reply)if reply.actor==operation.actor&&Some(reply.handler)==operation.handler=>Some(reply.value),
                    _=>Some(err("Shared reply is stale or already consumed"))}
            },
            Kind::CancelRequest=>{let id=reference(&arguments[0])?;Some(Value::Bool(self.replies.remove(&id).is_some()))},
            Kind::Stop=>{
                let id=self.identity(&arguments[0])?;
                if self.cells.get(&id).is_some_and(|cell|cell.name==operation.actor){
                    let cell=self.cells.remove(&id).expect("checked Shared cell");
                    cell.actor.shutdown();self.service.remove(id);self.service.maintain();self.collected+=1;
                }None
            },
            _=>return Err(Error::InvalidPlan("unsupported Shared effect".into())),
        };
        if self.retained_bytes()?>options.max_memory_bytes{return Err(Error::MemoryExceeded);}
        Ok(EffectResult{reply:value,stats:Stats{fuel_used:1,steps:1,peak_memory_bytes:self.retained_bytes()?,..Default::default()},error:None})
    }
}
fn err(message:impl Into<String>)->Value{Value::Err(Box::new(Value::Text(message.into())))}
fn reference(value:&Value)->Result<cel_mailbox::Reference,Error>{
    if let Value::Record(parts)=value{if let [Value::U64(a),Value::U64(b),Value::U64(serial)]=parts.as_slice(){return cel_mailbox::Reference::from_parts([*a,*b,*serial]).map_err(|_|Error::InvalidValue("invalid Shared request Ref".into()));}}
    Err(Error::InvalidValue("Shared request Ref is missing".into()))
}
fn effect(value:Value)->EffectResult{EffectResult{reply:Some(value),stats:Stats{fuel_used:1,steps:1,..Default::default()},error:None}}
impl Drop for Backend{fn drop(&mut self){self.service.shutdown();self.vm.shutdown();}}

/// Walk shapes as well as values: arbitrary pairs of u64 are never treated as
/// capabilities. This follows actual selected variants, including Fn captures.
fn references(shape:&ValueShape,value:&Value,domain:u64,out:&mut Vec<u64>){
    match(shape,value){
        (ValueShape::Struct{name,..},Value::Record(fields))if name.starts_with("__cel_shared_ref_")=>{
            if let [Value::Record(parts)]=fields.as_slice(){if let [Value::U64(owner),Value::U64(id)]=parts.as_slice(){if *owner==domain{out.push(*id);}}}
        },
        (ValueShape::Struct{fields,..},Value::Record(values))=>for((_,shape),value)in fields.iter().zip(values){references(shape,value,domain,out);},
        (ValueShape::Enum{variants,..},Value::Variant{tag,payload:Some(value)})=>if let Some((_,Some(shape)))=variants.get(*tag as usize){references(shape,value,domain,out);},
        (ValueShape::Array(shape,_),Value::Array(values))|(ValueShape::Slice(shape),Value::Slice(values))=>for value in values{references(shape,value,domain,out);},
        (ValueShape::Vector(shape),Value::Vector{elements:values,..})=>for value in values{references(shape,value,domain,out);},
        (ValueShape::Map(shape),Value::Map(values))=>for(_,value)in values{references(shape,value,domain,out);},
        (ValueShape::Option(shape),Value::Some(value))|(ValueShape::Result(shape,_),Value::Ok(value))|
        (ValueShape::Result(_,shape),Value::Err(value))=>references(shape,value,domain,out),_=>{},
    }
}
