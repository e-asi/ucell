//! Typed resource custody between Actor turns, replies and host receivers.
//! Leases contain identities, never user payloads; the owner traces cell state
//! at a safe point. Weak registration lets cancellation/drop retire custody.
use std::collections::BTreeSet;
use std::sync::{Arc,Mutex,Weak,atomic::{AtomicBool,AtomicUsize,Ordering}};
use ucellc_mir::sum_layout::{Value,ValueShape};
use ucell_mailbox::Reference;

#[derive(Clone)]
pub struct Lease{inner:Arc<Roots>}
struct Roots{domain:u64,ids:Mutex<BTreeSet<u64>>,refs:Mutex<BTreeSet<Reference>>,condition:Mutex<Option<Reference>>}
impl Lease{
    pub(crate) fn add(&self,shape:&ValueShape,value:&Value){
        let mut ids=crate::lock(&self.inner.ids);trace(shape,value,self.inner.domain,&mut ids);
        trace_refs(shape,value,&mut crate::lock(&self.inner.refs));
    }
    pub(crate) fn add_cell(&self,id:u64){crate::lock(&self.inner.ids).insert(id);}
    pub(crate) fn clear(&self){crate::lock(&self.inner.ids).clear();crate::lock(&self.inner.refs).clear();}
    pub(crate) fn for_reference(&self,reference:Reference){*crate::lock(&self.inner.condition)=Some(reference);}
}
#[derive(Default)]
pub(crate) struct Edges{pub cells:BTreeSet<u64>,pub refs:BTreeSet<Reference>}
impl Edges{pub fn extend(&mut self,other:&Self){self.cells.extend(&other.cells);self.refs.extend(&other.refs);}}
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct Stats{pub live:usize,pub created:u64,pub collected:u64,pub root_leases:usize,pub passes:u64}
pub(crate) struct Registry{domain:u64,enabled:AtomicBool,roots:Mutex<Vec<Weak<Roots>>>,stats:Mutex<Stats>,deferred:AtomicUsize}
impl Registry{
    pub(crate) fn new(domain:u64)->Self{Self{domain,enabled:AtomicBool::new(false),roots:Mutex::new(Vec::new()),stats:Mutex::new(Stats::default()),deferred:AtomicUsize::new(0)}}
    pub(crate) fn enable(&self){self.enabled.store(true,Ordering::Release);}
    pub(crate) fn enabled(&self)->bool{self.enabled.load(Ordering::Acquire)}
    pub(crate) fn force_safe_point(&self)->bool{self.deferred.load(Ordering::Relaxed)>=8}
    pub(crate) fn defer(&self){self.deferred.fetch_add(1,Ordering::Relaxed);}
    pub(crate) fn scanned(&self){self.deferred.store(0,Ordering::Relaxed);}
    pub(crate) fn lease(&self)->Option<Lease>{
        if !self.enabled(){return None;}
        let inner=Arc::new(Roots{domain:self.domain,ids:Mutex::new(BTreeSet::new()),refs:Mutex::new(BTreeSet::new()),condition:Mutex::new(None)});
        let mut roots=crate::lock(&self.roots);
        if roots.len()>256{roots.retain(|r|r.strong_count()!=0);}
        roots.push(Arc::downgrade(&inner));Some(Lease{inner})
    }
    pub(crate) fn snapshot(&self)->Vec<(Option<Reference>,Edges)>{
        let mut roots=crate::lock(&self.roots);
        let mut result=Vec::new();
        roots.retain(|root|{if let Some(root)=root.upgrade(){result.push((*crate::lock(&root.condition),Edges{cells:crate::lock(&root.ids).clone(),refs:crate::lock(&root.refs).clone()}));true}else{false}});
        crate::lock(&self.stats).root_leases=roots.len();
        result
    }
    pub(crate) fn created(&self){let mut stats=crate::lock(&self.stats);stats.created+=1;stats.live+=1;}
    pub(crate) fn collected(&self,_count:usize,live:usize){let mut stats=crate::lock(&self.stats);stats.collected=stats.created.saturating_sub(live as u64);stats.live=live;stats.passes+=1;}
    pub(crate) fn stats(&self)->Stats{crate::lock(&self.stats).clone()}
    pub(crate) fn close(&self){
        crate::lock(&self.roots).clear();let mut stats=crate::lock(&self.stats);
        stats.live=0;stats.collected=stats.created;stats.root_leases=0;
    }
}
pub(crate) fn contains_ref(shape:&ValueShape)->bool{match shape{
    ValueShape::Struct{name,fields}=>name==ucellc_actor::local_actor::REF_TYPE||fields.iter().any(|(_,s)|contains_ref(s)),
    ValueShape::Enum{variants,..}=>variants.iter().any(|(_,s)|s.as_ref().is_some_and(contains_ref)),
    ValueShape::Array(s,_)|ValueShape::Slice(s)|ValueShape::Vector(s)|ValueShape::Map(s)|ValueShape::Option(s)=>contains_ref(s),
    ValueShape::Result(a,b)=>contains_ref(a)||contains_ref(b),_=>false,
}}
pub(crate) fn trace_refs(shape:&ValueShape,value:&Value,out:&mut BTreeSet<Reference>){
    if !contains_ref(shape){return;}
    match(shape,value){
        (ValueShape::Struct{name,..},Value::Record(parts))if name==ucellc_actor::local_actor::REF_TYPE=>{
            if let [Value::U64(a),Value::U64(b),Value::U64(serial)]=parts.as_slice(){if let Ok(reference)=Reference::from_parts([*a,*b,*serial]){out.insert(reference);}}
        },
        (ValueShape::Struct{fields,..},Value::Record(values))=>for((_,shape),value)in fields.iter().zip(values){trace_refs(shape,value,out);},
        (ValueShape::Enum{variants,..},Value::Variant{tag,payload:Some(value)})=>if let Some((_,Some(shape)))=variants.get(*tag as usize){trace_refs(shape,value,out);},
        (ValueShape::Array(shape,_),Value::Array(values))|(ValueShape::Slice(shape),Value::Slice(values))|
        (ValueShape::Vector(shape),Value::Vector{elements:values,..})=>for value in values{trace_refs(shape,value,out);},
        (ValueShape::Map(shape),Value::Map(values))=>for(_,value)in values{trace_refs(shape,value,out);},
        (ValueShape::Option(shape),Value::Some(value))|(ValueShape::Result(shape,_),Value::Ok(value))|
        (ValueShape::Result(_,shape),Value::Err(value))=>trace_refs(shape,value,out),_=>{},
    }
}
pub(crate) fn contains(shape:&ValueShape)->bool{match shape{
    ValueShape::Struct{name,fields}=>name.starts_with("__ucell_shared_ref_")||name.starts_with("__ucell_local_ref___ucell_shared_actor_")||fields.iter().any(|(_,s)|contains(s)),
    ValueShape::Enum{variants,..}=>variants.iter().any(|(_,s)|s.as_ref().is_some_and(contains)),
    ValueShape::Array(s,_)|ValueShape::Slice(s)|ValueShape::Vector(s)|ValueShape::Map(s)|ValueShape::Option(s)=>contains(s),
    ValueShape::Result(a,b)=>contains(a)||contains(b),_=>false,
}}
pub(crate) fn trace(shape:&ValueShape,value:&Value,domain:u64,out:&mut BTreeSet<u64>){
    if !contains(shape){return;}
    match(shape,value){
        (ValueShape::Struct{name,..},Value::Record(fields))if name.starts_with("__ucell_shared_ref_")=>{
            if let [Value::Record(parts)]=fields.as_slice(){if let [Value::U64(owner),Value::U64(id)]=parts.as_slice(){if *owner==domain{out.insert(*id);}}}
        },
        (ValueShape::Struct{name,..},Value::Record(parts))if name.starts_with("__ucell_local_ref___ucell_shared_actor_")=>{
            if let [Value::U64(owner),Value::U64(id)]=parts.as_slice(){if *owner==domain{out.insert(*id);}}
        },
        (ValueShape::Struct{fields,..},Value::Record(values))=>for((_,shape),value)in fields.iter().zip(values){trace(shape,value,domain,out);},
        (ValueShape::Enum{variants,..},Value::Variant{tag,payload:Some(value)})=>if let Some((_,Some(shape)))=variants.get(*tag as usize){trace(shape,value,domain,out);},
        (ValueShape::Array(shape,_),Value::Array(values))|(ValueShape::Slice(shape),Value::Slice(values))|
        (ValueShape::Vector(shape),Value::Vector{elements:values,..})=>for value in values{trace(shape,value,domain,out);},
        (ValueShape::Map(shape),Value::Map(values))=>for(_,value)in values{trace(shape,value,domain,out);},
        (ValueShape::Option(shape),Value::Some(value))|(ValueShape::Result(shape,_),Value::Ok(value))|
        (ValueShape::Result(_,shape),Value::Err(value))=>trace(shape,value,domain,out),_=>{},
    }
}
