//! Bounded CER-lines input, NDJSON output. The input parser is the language
//! parser and constant decoder, not an eval of arbitrary request statements.
use super::*;
use std::io::BufRead;
fn write_line(text:&str)->bool{
 let mut output=io::stdout().lock();writeln!(output,"{text}").and_then(|()|output.flush()).is_ok()
}
fn metadata(event:&str,actor:&str,handlers:&[(u32,String)],checks:&[Option<ValueShape>],lifecycle:Option<&cel_nested_vm::scheduled_actor::LifecycleStats>)->std::result::Result<String,()>{
 let mut writer=Json::new();writer.raw("{\"event\":")?;writer.string(event)?;writer.raw(",\"protocol\":\"cer-lines-v1\",\"actor\":")?;writer.string(actor)?;
 writer.raw(",\"checkedOnly\":")?;writer.raw(if event=="checked"{"true"}else{"false"})?;writer.raw(",\"handlers\":[")?;
 for (index,(id,name)) in handlers.iter().enumerate(){if index!=0{writer.raw(",")?;}writer.raw(&format!("{{\"id\":{id},\"name\":"))?;writer.string(name)?;writer.raw("}")?;}
 writer.raw("],\"requestTypes\":[")?;
 for (index,shape) in checks.iter().enumerate(){if index!=0{writer.raw(",")?;}writer.string(&result_type_name(shape.as_ref()))?;}
 writer.raw("]")?;
 if let Some(stats)=lifecycle{writer.raw(&format!(",\"lifecycle\":{{\"actors\":{},\"monitors\":{},\"links\":{},\"children\":{},\"supervisors\":{},\"starting\":{},\"backoff\":{},\"names\":{},\"exitSignals\":{},\"restarts\":\"{}\",\"restartBatches\":\"{}\",\"exits\":\"{}\"}}",stats.actors,stats.monitors,stats.links,stats.children,stats.supervisors,stats.starting,stats.backoff,stats.names,stats.exit_signals,stats.restarts,stats.restart_batches,stats.exits))?;}
 writer.raw("}")?;Ok(writer.text)
}
fn response(id:u64,result:std::result::Result<Execution,Vec<Diagnostic>>)->bool{
 let encoded=encode_report(&result).unwrap_or_else(|()|String::from("{\"ok\":false,\"exitCode\":1,\"result\":null,\"stdout\":\"\",\"diagnostics\":[{\"stage\":\"output\",\"code\":\"E_JSON_LIMIT\",\"message\":\"resident result exceeds report limit\"}],\"checkedOnly\":false,\"resultType\":null,\"stats\":null}"));
 let mut writer=Json::new();let result=(||{writer.raw(&format!("{{\"requestId\":\"{id}\","))?;writer.raw(&encoded[1..])})();
 if result.is_err(){return write_line(&format!("{{\"requestId\":\"{id}\",\"ok\":false,\"exitCode\":1,\"result\":null,\"stdout\":\"\",\"diagnostics\":[{{\"stage\":\"output\",\"code\":\"E_JSON_LIMIT\",\"message\":\"resident envelope exceeds report limit\"}}],\"checkedOnly\":false,\"resultType\":null,\"stats\":null}}"));}
 write_line(&writer.text)
}
fn closed(reason:&str)->bool{
 let mut writer=Json::new();if writer.raw("{\"event\":\"closed\",\"reason\":").and_then(|()|writer.string(reason)).and_then(|()|writer.raw("}")).is_err(){return false;}write_line(&writer.text)
}
/// Stop on an oversized frame instead of allocating/draining an unbounded
/// line. Valid frames support a final line without a newline at EOF.
pub(super) fn read_line(input:&mut impl BufRead)->std::result::Result<Option<String>,String>{
 let mut bytes=Vec::new();
 loop{
  let chunk=input.fill_buf().map_err(|error|error.to_string())?;
  if chunk.is_empty(){if bytes.is_empty(){return Ok(None);}break;}
  let count=chunk.iter().position(|byte|*byte==b'\n').map_or(chunk.len(),|index|index+1);
  if bytes.len().checked_add(count).is_none_or(|bytes|bytes>MAX_SOURCE_BYTES){return Err("resident input line exceeds source size limit".into());}
  let complete=chunk[count-1]==b'\n';bytes.extend_from_slice(&chunk[..count]);input.consume(count);if complete{break;}
 }
 String::from_utf8(bytes).map(Some).map_err(|_|"resident input must be UTF-8".into())
}
pub(super) fn run(parsed:Arguments)->i32{
 let source=match std::fs::File::open(&parsed.input[0]).map_err(|e|e.to_string()).and_then(read_source){
  Ok(source)=>source,Err(error)=>return render(Err(vec![Diagnostic::new("input","E_INPUT",error)]),true),
 };
 let actor=parsed.serve_actor.as_deref().unwrap();
 let config=crate::resident::Config{options:parsed.options,runtime:parsed.runtime,request_timeout:Duration::from_millis(parsed.timeout_ms.unwrap_or(30_000)),attached_node:false};
 let file=celc_parser::source_file_name(std::path::Path::new(&parsed.input[0]));
 let plan=match crate::resident::Plan::compile_named(&source,file,actor,config,parsed.schema_version){Ok(plan)=>plan,Err(errors)=>return render(Err(errors),true)};
 let publication=match publication::Watch::new(parsed.upgrade){Ok(watch)=>watch,Err(errors)=>return render(Err(errors),true)};
 // check_only is deliberately read through an explicit accessor; no VM,
 // source syscall, input request or startup handshake runs in this branch.
 if plan.check_only(){
  if let Some(watch)=&publication{if let Err(errors)=watch.check(&plan,None){return render(Err(errors),true);}}
  let checks=match parsed.request_checks.iter().map(|source|plan.check_request(source)).collect::<crate::Result<Vec<_>>>(){Ok(checks)=>checks,Err(errors)=>return render(Err(errors),true)};
  return if metadata("checked",plan.actor_name(),&plan.handlers(),&checks,None).is_ok_and(|text|write_line(&text)){0}else{1};
 }
 crate::crash_dump::install_panic_dump_hook(Some(crate::crash_dump::DEFAULT_CRASH_DUMP_PATH));
 let mut session=match plan.start(){Ok(session)=>session,Err(errors)=>return render(Err(errors),true)};
 let ready=metadata("ready",session.actor_name(),&session.handlers(),&[],Some(&session.lifecycle_stats()));
 if !ready.is_ok_and(|text|write_line(&text)){session.shutdown();return 1;}
 let stdin=io::stdin();let mut input=stdin.lock();let mut next=1u64;
 loop{
  let line=match read_line(&mut input){
   Ok(Some(line))=>line,Ok(None)=>{session.shutdown();return if closed("eof"){0}else{1};},
   Err(error)=>{session.shutdown();let _=response(next,Err(vec![Diagnostic::new("input","E_INPUT",error)]));return 1;},
  };
  let line=line.trim();if line.is_empty(){continue;}
  if matches!(line,":quit"|":stop"){session.shutdown();return if closed(if line==":quit"{"quit"}else{"stop"}){0}else{1};}
  if line==":upgrade"{
   let result=if let Some(watch)=&publication{watch.prepare(&session).and_then(|candidate|session.publish_signed(candidate))}
    else{Err(vec![Diagnostic::new("publish","E_PUBLISH_CONFIG","configure --upgrade-bundle, --upgrade-trust and --upgrade-entry first")])};
   if !publication::report(result).is_ok_and(|text|write_line(&text)){session.shutdown();return 1;}continue;
  }
  if line==":info"{
   if !metadata("info",session.actor_name(),&session.handlers(),&[],Some(&session.lifecycle_stats())).is_ok_and(|text|write_line(&text)){session.shutdown();return 1;}continue;
  }
  let id=next;let Some(after)=next.checked_add(1) else{session.shutdown();return 1;};next=after;
  let result=if line.starts_with(':'){Err(vec![Diagnostic::new("protocol","E_PROTOCOL","unknown resident control command")])}else{session.request(line)};
  if !response(id,result){session.shutdown();return 1;}
  if session.is_stopped(){let reason=session.closed_reason().unwrap_or("actor_stopped");session.shutdown();return if closed(reason)&&!matches!(reason,"cleanup_failed"|"not_idle"|"actor_failed"){0}else{1};}
 }
}
