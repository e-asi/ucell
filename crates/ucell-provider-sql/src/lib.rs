//! Strict reconciliation bridge for same-PostgreSQL transactional
//! Actor Effects only. A missing provider result is NEVER a request
//! to re-run a possibly successful external Effect.
pub mod guarded;
pub use guarded::GuardedSqlActor;
pub mod fenced_tcp_host;
pub use fenced_tcp_host::FencedDurableTcpHost;

use sha2::{Digest,Sha256};
use ucell_inbox::{OwnerEpoch,RequestKey};
use ucell_postgres_authority::PgAuthority;
use ucell_release::durable_wire_gate::{
 DurableWireGate,ExistingWireRequest,ReconcileError,WireGateError
};
use ucell_wire::{WireEnvelope,WireResponse,ResponseStatus};

#[derive(Debug)]
pub enum Error{
 WrongOwner,
 NotUncertain,
 Provider(ucell_inbox::Error),
 Gate(WireGateError),
 Request(ucell_wire::Error),
 Response(ucell_wire::ResponseError),
 EvidenceMismatch,
 Schedule(ucell_postgres_authority::ScheduleError),
}
fn validate_response(
 wire:&WireEnvelope,packet:&[u8]
)->Result<WireResponse,Error>{
 let response=ucell_wire::response::decode(packet).map_err(Error::Response)?;
 if response.status!=ResponseStatus::Ok||
    response.actor_type_id!=wire.actor_type_id||
    response.client_schema_version!=wire.schema_version||
    response.handler_id!=wire.handler_id||
    response.request_id!=wire.request_id{
  return Err(Error::EvidenceMismatch);
 }
 // The byte-for-byte provider receipt must be the exact public wire
 // response that the DurableWireGate commits. A semantically similar
 // but differently encoded packet does NOT authorize reconciliation.
 if ucell_wire::response::encode(&response)
   .map_err(Error::Response)?.as_slice()!=packet{
  return Err(Error::EvidenceMismatch);
 }
 Ok(response)
}
/// Settle an original IntentLogged wire request ONLY if its same-DB
/// idempotency ledger has a positively committed, exact canonical
/// successful response. No native Handler or Effect is invoked.
///
/// The provider lookup uses the current owner lease/row lock and
/// compares the stable Actor request ID, original signed release
/// ID and canonical request fingerprint. A later Actor fence during
/// inbox completion fails closed. A missing ledger row returns None
/// (uncertain), never a guessed failure or a retried Effect.
///
/// The provider's `execute_once_sql` callback MUST have recorded the
/// complete canonical `UCELRESP` packet, not just an application
/// value. This bridge is NOT suitable for payment/queue/other-DB
/// effects: those need separate provider-side proof adapters.
pub fn reconcile_confirmed_sql(
 gate:&DurableWireGate,owner:OwnerEpoch,
 provider:&PgAuthority,wire:&WireEnvelope
)->Result<Option<Vec<u8>>,Error>{
 if owner.actor!=gate.actor(){return Err(Error::WrongOwner);}
 let release_id=match gate.lookup_existing(wire).map_err(Error::Gate)?{
  Some(ExistingWireRequest::Uncertain{release_id})=>release_id,
  _=>return Err(Error::NotUncertain),
 };
 let request_bytes=ucell_wire::encode(wire).map_err(Error::Request)?;
 let fingerprint:[u8;32]=Sha256::digest(&request_bytes).into();
 let key=RequestKey{actor:gate.actor(),request_id:wire.request_id};
 let Some(packet)=provider.confirmed_sql_response(
  owner,key,release_id,fingerprint
 ).map_err(Error::Provider)? else{
  // Absence is NOT evidence that a previously dispatched native
  // callback or another provider Effect has not executed.
  return Ok(None);
 };
 let response=validate_response(wire,&packet)?;
 let result=gate.reconcile_with(
  wire,&response,&packet,
  |context,evidence,original|{
   if context.key!=key||
      context.release_id!=release_id||
      context.request_fingerprint!=fingerprint||
      evidence!=packet.as_slice()||
      ucell_wire::response::encode(original).ok().as_deref()!=
       Some(packet.as_slice()){
    Err(())
   }else{Ok(())}
  }
 );
 match result{
  Ok(original)=>Ok(Some(original)),
  Err(ReconcileError::Gate(error))=>Err(Error::Gate(error)),
  Err(ReconcileError::NotUncertain|
      ReconcileError::Active)=>Err(Error::NotUncertain),
  Err(ReconcileError::NotSuccessful|
      ReconcileError::Verification(_))=>Err(Error::EvidenceMismatch),
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucell_schema::Value;
 fn request()->WireEnvelope{
  WireEnvelope{
   actor_type_id:123,schema_version:2,handler_id:4,
   request_id:0x1234,arguments:Value::Record(Default::default()),
  }
 }
 #[test]
 fn exact_successful_response_receipt_is_required(){
  let wire=request();
  let answer=WireResponse{
   actor_type_id:wire.actor_type_id,
   client_schema_version:wire.schema_version,
   handler_id:wire.handler_id,
   request_id:wire.request_id,
   status:ResponseStatus::Ok,value:Value::Bool(true),
  };
  let packet=ucell_wire::response::encode(&answer).unwrap();
  assert_eq!(validate_response(&wire,&packet).unwrap(),answer);
  let mut corrupt=packet.clone();
  corrupt[20]^=1;
  assert!(validate_response(&wire,&corrupt).is_err());
  let mut foreign=answer.clone();foreign.request_id+=1;
  assert!(matches!(
   validate_response(&wire,&ucell_wire::response::encode(&foreign).unwrap()),
   Err(Error::EvidenceMismatch)
  ));
  let mut failed=answer;failed.status=ResponseStatus::Conflict;
  failed.value=Value::Null;
  assert!(matches!(
   validate_response(&wire,&ucell_wire::response::encode(&failed).unwrap()),
   Err(Error::EvidenceMismatch)
  ));
 }
}
