//! Signed GuestV1 source contract and host-side, pure state conversion.
use ucell_schema::{Kind,Schema,Value};
use ucell_wire::MessageCatalog;
use ucellc_actor::nested_contract::ActorTypeContract;
use ucellc_parser::{Item,Program,SourceContext};
use crate::{Fault,eval,state_migration::Migration};

fn invalid(reason:impl Into<String>)->Fault{Fault::InvalidPlan(reason.into())}

pub struct GuestActorSource {
    program:Program,
    name:String,
    profile:String,
    contract:ActorTypeContract,
    sync_catalog:MessageCatalog,
    async_methods:Vec<(u32,String,Vec<Kind>)>,
    snapshot_fields:Vec<(u32,Kind)>,
}
impl GuestActorSource {
    pub fn compile(source:&str,file:&str,name:&str,profile:&str,version:u32)->Result<Self,Fault>{
        let (mut program,_)=ucellc_parser::parse_source(source,
            SourceContext{file,synthetic_prefix_bytes:0,snippet:false},&[],&Default::default())
            .map_err(|errors|invalid(format!("invalid GuestV1 Actor source: {errors:?}")))?;
        let actor=program.items.iter_mut().find_map(|item|match item{
            Item::Actor(actor) if actor.name==name=>Some(actor),
            _=>None,
        }).ok_or_else(||invalid("signed GuestV1 Actor is missing"))?;
        if actor.upgrades.iter().any(|hook|hook.to!=version){
            return Err(invalid("code_change targets a different GuestV1 state version"));
        }
        match profile{
            "sync"=>actor.handlers.retain(|handler|!handler.is_async),
            "hybrid"=>{},
            profile if profile.starts_with("async:")=>actor.handlers.retain(|handler|
                handler.is_async&&handler.name==profile["async:".len()..]),
            _=>return Err(invalid("invalid signed GuestV1 profile")),
        }
        let mut executable=program.clone();
        let Item::Actor(executable_actor)=executable.items.iter_mut().find(|item|
            matches!(item,Item::Actor(actor) if actor.name==name)).expect("selected Actor") else{unreachable!()};
        executable_actor.upgrades.clear();
        let actor=program.items.iter().find_map(|item|match item{
            Item::Actor(actor) if actor.name==name=>Some(actor),
            _=>None,
        }).expect("selected Actor");
        let contract=ActorTypeContract::compile_async_vm(&executable,name,version)
            .map_err(|error|invalid(error.0))?;
        let mut sync_catalog=contract.catalog.clone();
        sync_catalog.messages.retain(|message|actor.handlers.iter().any(|handler|
            !handler.is_async&&handler.message_id==Some(message.id)));
        let async_methods=contract.catalog.messages.iter().filter(|message|
            actor.handlers.iter().any(|handler|handler.is_async&&handler.message_id==Some(message.id)))
            .map(|message|(message.id,format!("{name}.{}",message.name),
                message.arguments.iter().map(|arg|arg.kind).collect())).collect::<Vec<_>>();
        let snapshot_fields=actor.state.iter().filter_map(|field|contract.state_schema.fields.iter()
            .find(|schema|Some(schema.id)==field.id).map(|field|(field.id,field.kind))).collect();
        let has_sync=!sync_catalog.messages.is_empty();
        let has_async=!async_methods.is_empty();
        if (has_sync,has_async)!=match profile{"sync"=>(true,false),"hybrid"=>(true,true),_=>(false,true)}{
            return Err(invalid("signed GuestV1 source does not provide the declared Handler profile"));
        }
        Ok(Self{program,name:name.into(),profile:profile.into(),contract,sync_catalog,async_methods,snapshot_fields})
    }
    pub fn verify_contract(&self,schema:&Schema,catalog:Option<&MessageCatalog>,async_contract:Option<&[u8]>)
        ->Result<(),Fault>{
        let mut canonical=schema.clone();
        canonical.fields.sort_by_key(|field|field.id);
        if self.contract.state_schema!=canonical{
            return Err(invalid("signed GuestV1 source and Actor schema differ"));
        }
        if (!self.sync_catalog.messages.is_empty()).then_some(&self.sync_catalog)!=catalog{
            return Err(invalid("signed GuestV1 source and sync Handler catalog differ"));
        }
        let mut handlers=match async_contract{
            Some(bytes)=>if let Ok(directory)=ucell_schema::AsyncActorDirectory::decode(bytes){
                directory.handlers
            }else{
                vec![ucell_schema::AsyncActorSnapshotContract::decode(bytes)
                    .map_err(|error|invalid(format!("invalid GuestV1 async metadata: {error:?}")))?]
            },
            None=>Vec::new(),
        };
        handlers.sort_by_key(|handler|handler.message_id);
        let correct=handlers.len()==self.async_methods.len()
            &&handlers.iter().zip(&self.async_methods).all(|(handler,(id,name,params))|
                handler.message_id==*id&&handler.qualified_handler==*name&&handler.argument_types==*params
                &&handler.state_fields==self.snapshot_fields);
        if !correct{return Err(invalid("signed GuestV1 source and async Handler directory differ"));}
        Ok(())
    }
    fn actor(&self)->&ucellc_parser::Actor{
        self.program.items.iter().find_map(|item|match item{
            Item::Actor(actor) if actor.name==self.name=>Some(actor),
            _=>None,
        }).expect("compiled GuestV1 Actor source")
    }
    pub fn has_code_change(&self)->bool{!self.actor().upgrades.is_empty()}
    pub fn migration_from<'a>(&'a self,previous:&'a Self)->Result<GuestStateMigration<'a>,Fault>{
        if self.profile!=previous.profile{
            return Err(invalid("native Actor Handler profile changed"));
        }
        previous.contract.require_upgrade_handlers(&self.contract).map_err(|error|invalid(error.0))?;
        if previous.sync_catalog.messages.iter().any(|message|!self.sync_catalog.messages.contains(message)){
            return Err(invalid("native Actor sync Handler changed"));
        }
        for (id,name,params) in &previous.async_methods{
            if !self.async_methods.iter().any(|next|next.0==*id&&next.1==*name&&next.2==*params){
                return Err(invalid("native Actor async Handler changed"));
            }
        }
        let migration=Migration::prepare_sources(&self.name,&previous.contract,&self.contract,
            &previous.program,&self.program,&self.actor().upgrades)?;
        Ok(GuestStateMigration{migration,previous:&previous.contract,next:&self.contract})
    }
}
pub struct GuestStateMigration<'a>{
    migration:Migration,
    previous:&'a ActorTypeContract,
    next:&'a ActorTypeContract,
}
impl GuestStateMigration<'_>{
    pub fn apply(&self,value:&Value,budget:&mut eval::Options)->Result<Value,Fault>{
        self.migration.apply(self.previous,self.next,value,budget)
    }
}
