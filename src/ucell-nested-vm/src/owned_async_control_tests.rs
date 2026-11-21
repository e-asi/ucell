//! Targeted regression coverage for async control flow and prepared execution.
use super::*;
fn frame(source:&str,parameters:&[Value],options:Options)->Frame{
    let ast=ucellc_parser::parse(source).unwrap();
    let program=Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap());
    Frame::with_program(Arc::new(CodeImage::new(1,[0;32],1,())),program,parameters,options).unwrap()
}
#[test]
fn async_match_generic_payloads_and_loop_transfers_follow_selected_arms(){
 let source=r#"enum Event{Data(String),Empty}
 async fn echo<T>(value:T)->T{await std::time::sleep_ms(0);return value;}
 async fn entry()->i64{
  event=await echo(Event::Data("kept"));count=0;total=0;
  case event of Event::Data(text) -> begin saved_text=await echo(text);print(saved_text); end; Event::Empty -> begin await std::time::sleep_ms(0); end end
  while count<4{count+=1;case count of 1 -> begin await std::time::sleep_ms(0);continue; end; 3 -> begin await std::time::sleep_ms(0);break; end; _ -> begin total+=await echo(count); end end}
  result:Result<Vec<i64>,String>=Ok(vec_from([2,3]));
  case await echo(result) of Ok(values) -> begin saved=await echo(values);if len(saved)==2 -> begin return total+2; end end return -2; end; Err(message) -> begin print(message);return -1; end end
 }"#;
 let mut frame=frame(source,&[],Options::default());let(result,waits)=drive(&mut frame);
 assert_eq!(result,Poll::Complete(Some(Value::I64(4))));assert_eq!(waits,7);assert_eq!(frame.take_output(),b"kept");
}
#[test]
fn async_expression_owned_reads_mutation_targets_and_unsigned_context_survive_waits(){
 let source=r#"async fn text()->String{await std::time::sleep_ms(0);return "same";}
 async fn number()->u64{await std::time::sleep_ms(0);return 3;}
 fn sum(a:u64,b:u64)->u64{return a+b;}
 async fn entry()->u64{
  value="same";first:u64=1;values:Vec<u64>=vec_from([first]);
  if value==await text() -> begin print(value); end end
  vec_push(values,await number());
  return sum(1,await number())+len(values);
 }"#;
 let mut frame=frame(source,&[],Options::default());assert_eq!(drive(&mut frame),(Poll::Complete(Some(Value::U64(6))),3));assert_eq!(frame.take_output(),b"same");
}
#[test]
fn async_expression_arithmetic_arguments_and_compound_assignments_preserve_order(){
 let source=r#"
 fn mark(label:String,value:i64)->i64{print(label);return value;}
 fn pair(a:i64,b:i64)->i64{return a*10+b;}
 async fn number(label:String,value:i64)->i64{print(label);await std::time::sleep_ms(0);return value;}
 async fn entry()->i64{
  value=mark("a",2)+await number("b",3)*await number("c",4);
  value+=await number("d",1);
  nested=await number("g",pair(mark("e",1),await number("f",2)));
  if await number("h",value)>10 andalso pair(await number("i",1),2)==12 -> begin
   return value+nested+pair(mark("j",2),await number("k",3));
   end end return 0;
 }"#;
 let mut frame=frame(source,&[],Options::default());
 let(result,waits)=drive(&mut frame);
 assert_eq!(result,Poll::Complete(Some(Value::I64(50))));assert_eq!(waits,8);
 assert_eq!(frame.take_output(),b"abcdefghijk");
 let mut failed=super::control_tests::frame(r#"fn explode(value:i64)->i64{return 10/value;}
 fn pair(a:i64,b:i64)->i64{return a+b;} async fn number()->i64{print("unexpected");await std::time::sleep_ms(0);return 1;}
 async fn entry()->i64{return pair(explode(0),await number());}"#,&[],Options::default());
 let(result,waits)=drive(&mut failed);assert!(matches!(result,Poll::Failed(_)));assert_eq!(waits,0);assert!(failed.take_output().is_empty());
}
#[test]
fn async_composition_preserves_short_circuit_order_and_loop_rechecks(){
 let source=r#"
 async fn flag(label:String,value:bool)->bool{print(label);await std::time::sleep_ms(0);return value;}
 async fn entry()->bool{
  accepted=false andalso await flag("skip1",true);
  accepted=await flag("a",true) andalso not await flag("b",false);
  if accepted orelse await flag("skip2",false) -> begin  end end
  count=0;while count<2 andalso await flag("c",true){count+=1;continue;}
  return await flag("d",false) orelse await flag("e",true);
 }"#;
 for slice in [1,32]{
  let mut execution=frame(source,&[],Options::default());let mut waits=0;
  let result=loop{match execution.poll(slice){
   Poll::Yielded=>{},Poll::Awaiting(ticket)=>{execution.take_request().unwrap();waits+=1;execution.resume(ticket,None).unwrap();},
   result=>break result,
  }};
  assert_eq!(result,Poll::Complete(Some(Value::Bool(true))));assert_eq!(waits,6);assert_eq!(execution.take_output(),b"abccde");
 }
}
#[test]
fn awaited_inputs_repeat_conditions_and_evaluate_iterables_once(){
 let source=r#"
 async fn ready(value:i64)->bool{print_i64(value);await std::time::sleep_ms(0);return value<3;}
 async fn values()->Vec<i64>{print("load");await std::time::sleep_ms(0);return vec_from([1,2,3]);}
 async fn entry()->i64{
  count=0;total=0;
  while await ready(count){count+=1;if count==2 -> begin continue; end end total+=count;}
  if await ready(0) -> begin total+=10; end; _ -> begin total=100; end end
  for value in await values(){total+=value;}
  return total;
 }"#;
 for slice in [1,32]{
  let mut execution=frame(source,&[],Options::default());let mut waits=0;
  let result=loop{match execution.poll(slice){
   Poll::Yielded=>{},Poll::Awaiting(ticket)=>{let request=execution.take_request().unwrap();assert_eq!(request.callee,"std::time::sleep_ms");waits+=1;execution.resume(ticket,None).unwrap();},
   result=>break result,
  }};
  assert_eq!(result,Poll::Complete(Some(Value::I64(20))));assert_eq!(waits,6);assert_eq!(execution.take_output(),b"01230load");
 }
}
#[test]
fn awaited_inputs_execute_empty_bodies_and_preserve_cancellation(){
 let source="async fn check()->bool{print(\"check\");await std::time::sleep_ms(0);return false;} async fn values()->Vec<i64>{print(\"load\");return vec_from([1,2]);} async fn entry(){if (await check()) -> begin  end end while (await check()){}for _ in await values(){}}";
 let mut execution=frame(source,&[],Options::default());assert_eq!(drive(&mut execution),(Poll::Complete(None),2));assert_eq!(execution.take_output(),b"checkcheckload");
 let flag=Arc::new(AtomicBool::new(false));
 let mut execution=frame(source,&[],Options{cancel:Some(Arc::clone(&flag)),..Default::default()});
 let ticket=loop{match execution.poll(32){Poll::Yielded=>{},Poll::Awaiting(ticket)=>break ticket,other=>panic!("{other:?}")}};
 execution.take_request().unwrap();flag.store(true,Ordering::Release);assert!(execution.resume(ticket,None).is_err());
}
#[test]
fn borrowed_projection_keeps_aggregate_sources_and_copy_outputs_independent(){
 let source="struct Item{values:[i64;3],label:String} async fn entry(item:Item)->i64{saved:[i64;3]=item.values;item.values[1]+=10;if item.label!=\"same\" -> begin return 0; end end return saved[1]+item.values[1]+item.values[0];}";
 let argument=Value::Record(vec![Value::Array(vec![Value::I64(1),Value::I64(2),Value::I64(3)]),Value::Text("same".into())]);
 for slice in [1,64]{
  let mut execution=frame(source,std::slice::from_ref(&argument),Options::default());
  let result=loop{match execution.poll(slice){Poll::Yielded=>{},done=>break done}};
  assert_eq!(result,Poll::Complete(Some(Value::I64(15))));
 }
 assert_eq!(argument,Value::Record(vec![Value::Array(vec![Value::I64(1),Value::I64(2),Value::I64(3)]),Value::Text("same".into())]));
}
#[test]
fn slice_pin_tracks_recursive_helpers_and_segment_changes(){
 let source="fn sum(value:i64)->i64{if value==0 -> begin return 0; end end return value+sum(value-1);} async fn child(value:i64)->i64{return sum(value);} async fn entry(value:i64)->i64{first:i64=await child(value);return sum(first);}";
 let mut expected=None;
 for slice in [1,2,17,64,16384]{
  let mut execution=frame(source,&[Value::I64(3)],Options::default());
  let outcome=loop{match execution.poll(slice){Poll::Yielded=>{},terminal=>break terminal}};
  assert_eq!(outcome,Poll::Complete(Some(Value::I64(21))));
  let stats=execution.statistics();let cost=(stats.steps,stats.fuel_used,stats.max_depth,stats.peak_memory_bytes);
  if let Some(expected)=expected{assert_eq!(cost,expected);}else{expected=Some(cost);}
 }
}
#[test]
fn parallel_phi_rotations_survive_small_and_large_merge_sets(){
 for count in [2,6]{
  let names=(0..count).map(|index|format!("x{index}")).collect::<Vec<_>>();
  let declarations=names.iter().enumerate().map(|(index,name)|format!("{name}:i64={};",index+1)).collect::<String>();
  let assignments=(0..count-1).map(|index|format!("{}={};",names[index],names[index+1])).collect::<String>();
  let result=names.iter().enumerate().map(|(index,name)|format!("{name}*{}",10i64.pow(index as u32))).collect::<Vec<_>>().join("+");
  let source=format!("async fn entry()->i64{{{declarations}i:i64=0;while i<3{{saved:i64=x0;{assignments}{}=saved;i+=1;}}return {result};}}",names.last().unwrap());
  let mut values=(1..=count as i64).collect::<Vec<_>>();values.rotate_left(3%count);
  let expected=values.iter().enumerate().map(|(index,value)|value*10i64.pow(index as u32)).sum();
  let mut execution=frame(&source,&[],Options::default());
  assert_eq!(drive(&mut execution),(Poll::Complete(Some(Value::I64(expected))),0));
 }
}
#[test]
fn prepared_program_matches_checked_calls_and_await_boundaries(){
 let source="fn bump(value:i64)->i64{return value+1;} async fn child(value:i64)->i64{await std::time::sleep_ms(0);return bump(value);} async fn entry(value:i64)->i64{result:i64=await child(value);return bump(result);}";
 let ast=ucellc_parser::parse(source).unwrap();
 let program=Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap());
 let executable=Executable::prepare(Arc::clone(&program)).unwrap();
 let image=Arc::new(CodeImage::new(9,[4;32],1,()));
 for input in [0,10,100]{
  let mut checked=Frame::with_program(Arc::clone(&image),Arc::clone(&program),&[Value::I64(input)],Options::default()).unwrap();
  let mut cached=Frame::with_executable(Arc::clone(&image),Arc::clone(&executable),&[Value::I64(input)],Options::default()).unwrap();
  assert_eq!(drive(&mut checked),drive(&mut cached));
  assert_eq!(cached.statistics().fuel_used,checked.statistics().fuel_used);
  assert_eq!(cached.statistics().peak_memory_bytes,checked.statistics().peak_memory_bytes);
  assert_eq!(cached.code_image().version,9);
 }
}
#[test]
fn prepared_program_retains_per_invocation_controls_and_values(){
 let ast=ucellc_parser::parse("async fn entry(value:i64)->i64{return value+1;}").unwrap();
 let executable=Executable::prepare(Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap())).unwrap();
 let image=Arc::new(CodeImage::new(1,[0;32],1,()));
 let make=|values:&[Value],options|Frame::with_executable(Arc::clone(&image),Arc::clone(&executable),values,options);
 assert!(matches!(make(&[Value::Bool(true)],Options::default()),Err(Error::ReplyType(_))));
 assert!(matches!(make(&[Value::I64(1)],Options{fuel:0,..Options::default()}),Err(Error::FuelExceeded)));
 assert!(matches!(make(&[Value::I64(1)],Options{max_memory_bytes:1,..Options::default()}),Err(Error::MemoryExceeded)));
 assert!(matches!(make(&[Value::I64(1)],Options{deadline:Some(Instant::now()),..Options::default()}),Err(Error::DeadlineExceeded)));
 let flag=Arc::new(AtomicBool::new(false));
 let mut cancelled=make(&[Value::I64(1)],Options{cancel:Some(Arc::clone(&flag)),..Options::default()}).unwrap();
 flag.store(true,Ordering::Release);assert_eq!(cancelled.poll(32),Poll::Failed(Error::Cancelled));
 let mut healthy=make(&[Value::I64(9)],Options::default()).unwrap();
 assert_eq!(drive(&mut healthy),(Poll::Complete(Some(Value::I64(10))),0));
}
fn drive(frame:&mut Frame)->(Poll,usize){
    let mut waits=0;
    for _ in 0..10_000{
        match frame.poll(32){
            Poll::Yielded=>{},
            Poll::Awaiting(ticket)=>{
                let request=frame.take_request().unwrap();assert_eq!(request.callee,"std::time::sleep_ms");assert_eq!(request.ticket,ticket);
                waits+=1;frame.resume(ticket,None).unwrap();
            },
            terminal=>return (terminal,waits),
        }
    }
    panic!("async graph did not terminate within test bound")
}
#[test]
fn branch_loop_and_early_return_follow_exact_edges(){
    let mut frame=frame("async fn entry(value:i64)->i64{if value<0 -> begin return value; end end while value<4{value+=1;if value==2 -> begin continue; end end await std::time::sleep_ms(0);if value==3 -> begin break; end end }return value;}",&[Value::I64(0)],Options::default());
    let (result,waits)=drive(&mut frame);
    assert_eq!(result,Poll::Complete(Some(Value::I64(3))));assert_eq!(waits,2);
    assert_eq!(frame.stats.max_depth,1);
}
#[test]
fn loop_wait_generations_reject_previous_ticket(){
    let mut frame=frame("async fn entry(value:i64)->i64{while value<2{await std::time::sleep_ms(0);value+=1;}return value;}",&[Value::I64(0)],Options::default());
    fn waiting(frame:&mut Frame)->AwaitRequest{
        for _ in 0..100{match frame.poll(32){Poll::Yielded=>{},Poll::Awaiting(_)=>return frame.take_request().unwrap(),other=>panic!("expected wait, got {other:?}")}}
        panic!("missing wait")
    }
    let first=waiting(&mut frame);frame.resume(first.ticket,None).unwrap();let second=waiting(&mut frame);
    assert_ne!(first.ticket,second.ticket);assert_eq!(frame.resume(first.ticket,None),Err(Error::StaleTicket));
    frame.resume(second.ticket,None).unwrap();assert_eq!(drive(&mut frame).0,Poll::Complete(Some(Value::I64(2))));
}
