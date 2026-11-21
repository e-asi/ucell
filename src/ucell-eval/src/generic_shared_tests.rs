use super::*;
use ucellc_mir::sum_layout::Value as V;
const HELPERS:&str=r#"
fn store<T>(value:T)->Result<Shared<T>,String>{return shared_new(value);}
fn read<T>(cell:Shared<T>)->Result<T,String>{return shared_get(cell);}
fn replace<T>(cell:Shared<T>,value:T)->Result<T,String>{return shared_swap(cell,value);}
fn dispose<T>(cell:Shared<T>){shared_close(cell);}
"#;
fn run(source:&str)->Outcome{let r=evaluate(source,Mode::Program,Options::default()).unwrap_or_else(|e|panic!("{e:?}"));assert_eq!(r.outcome.error,None);r.outcome}
#[test]
fn generic_shared_scalar_owned_and_contextual_arguments(){
 let source=format!(r#"{HELPERS}
 fn id<T>(value:T)->T{{return value;}}
 fn main()->Result<String,String>{{
  count:Shared<u64>=store(id(1))?;assert(read(count)?==1);
  text:Shared<String>=store("before")?;old:String=replace(text,"after")?;
  current:String=read(text)?;dispose(count);dispose(text);return Ok(str_concat(old,current));
 }}"#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::Text("beforeafter".into())))));
}
#[test]
fn generic_shared_closure_factory_captures_concrete_cells(){
 let source=format!(r#"{HELPERS}
 fn factory<T>(value:T)->Result<Fn<Result<T,String>>,String>{{
  cell:Shared<T>=store(value)?;
  return Ok(fn[cell:Shared<T>]()->Result<T,String>{{std::time::sleep_ms(0);return read(cell);}});
 }}
 fn main()->Result<String,String>{{callback:Fn<Result<String,String>>=factory("saved")?;return callback();}}
 "#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::Text("saved".into())))));
}
#[test]
fn generic_shared_collection_nominal_binary_and_nested_payloads_keep_snapshots(){
 let source=format!(r#"{HELPERS}
 struct Item{{label:String,count:u64}}
 enum Status{{Item(Item),Empty}}
 fn main()->Result<u64,String>{{
  values:Vec<String>=vec_new();vec_push(values,"one");sequence:Shared<Vec<String>>=store(values)?;
  snapshot:Vec<String>=read(sequence)?;vec_push(snapshot,"two");assert(len(read(sequence)?)==1);
  nested:Shared<Shared<Vec<String>>>=store(sequence)?;assert(len(read(read(nested)?)?)==1);
  map:Map<String,u64>=map_new();map_put(map,"value",3);dict:Shared<Map<String,u64>>=store(map)?;
  copied:Map<String,u64>=read(dict)?;map_put(copied,"value",9);case map_get(read(dict)?,"value") of Some(value) -> begin assert(value==3); end; None -> begin return Err("missing"); end end
  bytes:Shared<Binary>=store(<<0,255,7>>)?;assert(len(read(bytes)?)==3);
  item:Shared<Status>=store(Status::Item(Item{{label:"kept",count:4}}))?;
  case read(item)? of Status::Item(value) -> begin assert(value.count==4);assert(len(value.label)==4); end; Status::Empty -> begin return Err("empty"); end end
  dispose(item);dispose(bytes);dispose(dict);dispose(sequence);dispose(nested);return Ok(len(snapshot));
 }}"#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::U64(2)))));
}
#[test]
fn generic_shared_integer_bound_and_constructor_inference(){
 let source=format!(r#"{HELPERS}
 fn inc<T:Integer>(cell:Shared<T>,delta:T)->Result<T,String>{{return shared_add(cell,delta);}}
 fn empty<T>()->Result<Shared<Option<T>>,String>{{return shared_new(None);}}
 fn inferred<T>(value:T)->Result<Shared<T>,String>{{result=shared_new(value);return result;}}
 fn main()->Result<u64,String>{{
  first:Shared<u64>=store(18446744073709551615)?;
  case inc(first,1) of Ok(value) -> begin return Err("overflow"); end; Err(error) -> begin end end assert(read(first)?==18446744073709551615);
  signed:Shared<i64>=inferred(-2)?;assert(inc(signed,1)?==(-1));
  option:Shared<Option<String>>=empty()?;case read(option)? of Some(value) -> begin return Err("not empty"); end; None -> begin end end
  dispose(first);dispose(signed);dispose(option);return Ok(1);
 }}"#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::U64(1)))));
}
#[test]
fn generic_shared_shell_keeps_generic_recipes_and_last_alias_cleanup(){
 let mut s=shell::Session::new(shell::Config::default()).unwrap();
 let submit=|s:&mut shell::Session,text:&str|{let r=s.submit(text).unwrap_or_else(|e|panic!("{text}: {e:?}"));assert_eq!(r.outcome.error,None,"{text}");r};
 submit(&mut s,HELPERS);assert_eq!(s.shared_stats().created,0);
 submit(&mut s,"cell:Result<Shared<String>,String>=store(\"kept\");");
 submit(&mut s,"callback=fn[cell:Result<Shared<String>,String>=clone(cell)]()->Result<String,String>{return read(cell?);};");
 assert_eq!(submit(&mut s,"callback()").outcome.reply,Some(V::Ok(Box::new(V::Text("kept".into())))));
 submit(&mut s,"fn read<T>(cell:Shared<T>)->Result<T,String>{std::time::sleep_ms(0);return shared_get(cell);}");
 assert!(s.drop_binding("cell"));assert_eq!(s.shared_stats().live,1);
 assert_eq!(submit(&mut s,"callback()").outcome.reply,Some(V::Ok(Box::new(V::Text("kept".into())))));
 assert!(s.drop_binding("callback"));assert_eq!(s.shared_stats().live,0);
}
#[test]
fn generic_shared_actor_reference_payload_uses_real_capability_types(){
 let source=format!(r#"{HELPERS}
 actor Probe{{on Ping()->u64{{return 17;}}}}
 fn main()->Result<u64,String>{{probe=spawn(Probe);cell=store(probe)?;receiver=read(cell)?;
  pending=request(receiver,Probe::Ping());response=receive(pending,Probe::Ping,1000)?;
  dispose(cell);stop(probe,Probe);case response of Some(value) -> begin return Ok(value); end; None -> begin return Err("timeout"); end end
 }}"#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::U64(17)))));
}
#[test]
fn generic_shared_mismatches_moves_invalid_signatures_and_reserved_templates_reject(){
 for main in [
  "fn main()->Result<u64,String>{text:String=\"moved\";cell=store(text)?;return Ok(len(text));}",
  "fn main()->Result<bool,String>{cell:Shared<String>=store(1)?;return Ok(true);}",
  "fn main()->Result<bool,String>{cell:Shared<String>=store(\"value\")?;replace(cell,7)?;return Ok(true);}",
  "fn inc<T:Integer>(cell:Shared<T>,delta:T)->Result<T,String>{return shared_add(cell,delta);}fn main()->Result<String,String>{cell=store(\"x\")?;return inc(cell,\"y\");}",
  "fn bad<T>(cell:Shared<T,u64>)->T{return 1;}fn main()->u64{return 0;}",
  "fn bad<T>(cell:Shared<Unknown>)->T{return 1;}fn main()->u64{return 0;}",
  "fn shared_new<T>(value:T)->T{return value;}fn main()->u64{return 0;}",
 ]{let source=format!("{HELPERS}\n{main}");assert!(evaluate(&source,Mode::Program,Options::default()).is_err(),"{main}");}
}
#[test]
fn generic_shared_cross_actor_callback_state_keeps_cell_after_creator_exit(){
 let source=format!(r#"{HELPERS}
 fn capture<T>(cell:Shared<T>)->Fn<Result<T,String>>{{return fn_ref(read,cell);}}
 actor Creator{{on Create(value:String)->Result<Fn<Result<String,String>>,String>{{cell=store(value)?;return Ok(capture(cell));}}}}
 actor Saved{{state{{callback:Option<Fn<Result<String,String>>>=None;}}
  on Put(callback:Fn<Result<String,String>>)->bool{{state.callback=Some(callback);return true;}}
  on Read()->Result<String,String>{{case clone(state.callback) of Some(callback) -> begin return callback(); end; None -> begin return Err("empty"); end end}}
 }}
 actor Root{{state{{saved:Option<ActorRef<Saved>>=None;}}
  on Init()->Result<bool,String>{{creator=spawn(Creator);pending=request(creator,Creator::Create("retained"));
   case receive(pending,Creator::Create,1000)? of Some(result) -> begin callback:Fn<Result<String,String>>=result?;
    saved=spawn(Saved);stored=request(saved,Saved::Put(callback));
    case receive(stored,Saved::Put,1000)? of Some(done) -> begin assert(done); end; None -> begin return Err("store timeout"); end end
    state.saved=Some(saved);stop(creator,Creator);return Ok(true);
   end; None -> begin return Err("create timeout"); end end
  }}
  on Read()->Result<String,String>{{case state.saved of Some(saved) -> begin pending=request(saved,Saved::Read());case receive(pending,Saved::Read,1000)? of Some(result) -> begin return result; end; None -> begin return Err("read timeout"); end end end; None -> begin return Err("missing"); end end}}
  on Drop(){{case state.saved of Some(saved) -> begin stop(saved,Saved);state.saved=None; end; None -> begin end end}}
 }}"#);
 let mut s=resident::Plan::compile(&source,"Root",Default::default()).unwrap_or_else(|e|panic!("{e:?}")).start().unwrap();
 assert_eq!(s.request("Init()").unwrap().outcome.error,None);
 let wait=|s:&resident::Session,want:usize|{let end=std::time::Instant::now()+std::time::Duration::from_secs(2);loop{if s.shared_stats().live==want{return;}assert!(std::time::Instant::now()<end,"{:?}",s.shared_stats());std::thread::sleep(std::time::Duration::from_millis(5));}};
 wait(&s,1);let r=s.request("Read()").unwrap();assert_eq!(r.outcome.error,None);assert_eq!(r.outcome.reply,Some(V::Ok(Box::new(V::Text("retained".into())))));
 assert_eq!(s.request("Drop()").unwrap().outcome.error,None);wait(&s,0);assert_eq!(s.shared_stats().collected,1);
}
#[test]
fn generic_shared_higher_order_mapping_and_array_payload(){
 let source=format!(r#"{HELPERS}
 fn map_payload<T,U>(cell:Shared<T>,convert:Fn<T,U>)->Result<Shared<U>,String>{{value:T=read(cell)?;return store(convert(value));}}
 fn render(value:u64)->String{{return std::json::stringify(std::json::unsigned(value));}}
 fn main()->Result<String,String>{{
  original:Shared<u64>=store(5)?;mapped:Shared<String>=map_payload(original,fn_ref(render))?;
  array:Shared<[u64;3]>=store([1,2,3])?;snapshot:[u64;3]=read(array)?;assert(snapshot[1]==2);assert(read(original)?==5);
  text:String=read(mapped)?;dispose(array);dispose(mapped);dispose(original);return Ok(text);
 }}"#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::Text("5".into())))));
}
#[test]
fn generic_shared_builtin_results_and_select_keep_implicit_suspension(){
 let source=format!(r#"{HELPERS}
 fn arguments<T>(value:T)->Result<Shared<Vec<String>>,String>{{args=std::env::args();return store(args);}}
 fn ready(cell:Shared<String>)->Result<String,String>{{return read(cell);}}
 fn late()->Result<String,String>{{std::time::sleep_ms(10000);return Ok("late");}}
 fn main()->Result<String,String>{{
  args=arguments(1)?;snapshot=read(args)?;assert(len(snapshot)==0);dispose(args);
  cell=store("selected")?;selected=select(ready(cell),late());dispose(cell);return selected;
 }}"#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::Text("selected".into())))));
}
#[test]
fn generic_shared_callable_payload_retains_capture_through_suspension(){
 let source=format!(r#"{HELPERS}
 fn reader<T>(cell:Shared<T>)->Fn<Result<T,String>>{{return fn_ref(read,cell);}}
 fn main()->Result<String,String>{{
  text:Shared<String>=store("callback payload")?;
  functions:Shared<Fn<Result<String,String>>>=store(reader(text))?;
  std::time::sleep_ms(1);callback=read(functions)?;result=callback();
  dispose(functions);dispose(text);return result;
 }}"#);
 assert_eq!(run(&source).reply,Some(V::Ok(Box::new(V::Text("callback payload".into())))));
}
