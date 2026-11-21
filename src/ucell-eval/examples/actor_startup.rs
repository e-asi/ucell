//! Startup/readiness/backoff embedding source, compiled only in this batch.
use ucell_eval::resident::{Config,Plan};
fn main()->Result<(),String>{
 let source=include_str!("../../../examples/actor-lifecycle/startup.cer");
 let plan=Plan::compile(source,"Manager",Config::default()).map_err(|errors|format!("{errors:?}"))?;
 let mut session=plan.start().map_err(|errors|format!("{errors:?}"))?;
 for request in ["Configure()","Create(5,\"counter\")","Add(0,2)","Recover(0)","Inspect(0)","Info()","Terminate(0)","Restart(0)","Remove(0)","Reject()","Inspect(0)","Remove(0)"]{
  let execution=session.request(request).map_err(|errors|format!("{errors:?}"))?;
  if let Some(error)=execution.outcome.error{return Err(error.to_string());}
  println!("{request}: {:?}",execution.outcome.reply);
 }
 session.shutdown();Ok(())
}
