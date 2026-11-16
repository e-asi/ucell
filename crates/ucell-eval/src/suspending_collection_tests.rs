use super::*;
use ucellc_mir::sum_layout::Value as V;
fn run(source: &str) -> Outcome {
    evaluate(source, Mode::Program, Options::default())
        .unwrap()
        .outcome
}
#[test]
fn suspending_collection_list_nested_generators_and_filters_keep_order() {
    let r = run(
        r#"fn source(label:String,n:u64)->Vec<u64>{print(label);std::time::sleep_ms(0);return vec_from([n,n+1]);}
 fn keep(n:u64)->bool{print_u64(n);std::time::sleep_ms(0);return n%2==0;}
 fn head(a:u64,b:u64)->u64{print("h");std::time::sleep_ms(0);return a+b;}
 fn main()->Vec<u64>{return [head(a,b)||a<-source("a",1),keep(a),b<-source("b",10),keep(b)];}"#,
    );
    assert_eq!(r.error, None);
    assert!(matches!(r.reply,Some(V::Vector{elements,..})if elements==vec![V::U64(12)]));
    assert_eq!(r.output, b"a12b10h11");
}
#[test]
fn suspending_collection_map_and_binary_generators_and_outputs() {
    let r = run(r#"fn value(n:u64)->u64{std::time::sleep_ms(0);return n+1;}
 fn accept(n:u64)->bool{std::time::sleep_ms(0);return n!=66;}
 fn source()->Map<String,u64>{std::time::sleep_ms(0);return #{"a"=>1,"b"=>2};}
 fn main()->u64{let mapped:Map<String,u64>=#{key=>value(n)||key:=n<-source(),accept(n)};
 let bytes:Binary=<<value(byte),byte||<<byte>><=<<65,66,67>>,accept(byte)>>;
 let read:Vec<u64>=[value(byte)||<<byte>><=bytes];return len(mapped)+len(read)+read[0]+read[3];}"#);
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::U64(141)));
}
#[test]
fn suspending_collection_question_in_head_filter_and_generator_exits_original_function() {
    for expression in [
        "[checked(n)?||n<-numbers]",
        "[n||n<-numbers,allowed(n)?]",
        "[n||n<-input()?]",
    ] {
        let source = format!(
            r#"fn checked(n:u64)->Result<u64,String>{{print_u64(n);std::time::sleep_ms(0);if n==2{{return Err("stop");}}return Ok(n);}}
 fn allowed(n:u64)->Result<bool,String>{{checked(n)?;return Ok(true);}}
 fn input()->Result<Vec<u64>,String>{{std::time::sleep_ms(0);return Err("stop");}}
 fn main()->Result<Vec<u64>,String>{{let numbers:[u64;3]=[1,2,3];let values:Vec<u64>={expression};print("late");return Ok(values);}}"#
        );
        let r = run(&source);
        assert_eq!(r.error, None);
        assert_eq!(r.reply, Some(V::Err(Box::new(V::Text("stop".into())))));
        assert!(!r.output.ends_with(b"late"));
    }
}
#[test]
fn suspending_collection_function_values_dispatch_across_waits_and_complex_callees() {
    let r = run(r#"struct Pipeline{step:Fn<u64,Result<u64,String>>}
 fn inc(n:u64)->Result<u64,String>{print("i");std::time::sleep_ms(0);return Ok(n+1);}
 fn double(n:u64)->Result<u64,String>{print("d");std::time::sleep_ms(0);return Ok(n*2);}
 fn choose(flag:bool)->Fn<u64,Result<u64,String>>{std::time::sleep_ms(0);if flag{return fn_ref(inc);}return fn_ref(double);}
 fn apply(step:Fn<u64,Result<u64,String>>,n:u64)->Result<u64,String>{return step(n);}
 fn main()->Result<u64,String>{let step=choose(true);let pipeline:Pipeline=Pipeline{step:choose(false)};
 let numbers:[u64;2]=[1,2];let values:Vec<u64>=[apply(step,n)?||n<-numbers];let next:u64=pipeline.step(values[0])?;
 let functions:Vec<Fn<u64,Result<u64,String>>>=vec_new();vec_push(functions,fn_ref(inc));
 let final:u64=functions[0](next)?;return Ok(final+choose(false)(values[1])?);}"#);
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::Ok(Box::new(V::U64(11)))));
    assert_eq!(r.output, b"iidid");
}
#[test]
fn suspending_collection_actor_receive_and_owned_results() {
    let r = run(
        r#"fn label(n:u64)->String{std::time::sleep_ms(0);return std::json::stringify(std::json::unsigned(n));}
 actor Store{state{@id(1) count:u64=0 @id(2) transform:Fn<u64,String>=fn_ref(label)}
 on @id(1) Batch(values:Vec<u64>)->Vec<String>{let texts:Vec<String>=[state.transform(n)||n<-values];state.count+=len(texts);return texts;}
 on @id(2) Count()->u64{return state.count;}}
 fn main()->Result<u64,String>{let store=spawn(Store);let n:u64=3;let pending=request(store,Store::Batch(vec_from([n,n+1])));
 match receive(pending,Store::Batch,1000)?{Some(texts)=>{assert(str_eq(texts[0],"3"));assert(str_eq(texts[1],"4"));},None=>{return Err("timeout");}}
 let count=request(store,Store::Count());let result=receive(count,Store::Count,1000);stop(store,Store);match result?{Some(total)=>{return Ok(total);},None=>{return Err("timeout");}}}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::Ok(Box::new(V::U64(2)))));
}
#[test]
fn suspending_collection_callable_sync_unit_and_signature_errors() {
    let r = run(
        r#"fn log(n:u64){print_u64(n);}fn apply(f:Fn<u64,unit>){f(7);}fn main()->u64{apply(fn_ref(log));return 1;}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.output, b"7");
    assert_eq!(r.reply, Some(V::U64(1)));
    for source in [
        "fn f(n:u64)->u64{return n;}fn main()->u64{let g:Fn<String,u64>=fn_ref(f);return g(1);}",
        "fn f(n:u64)->u64{return n;}fn main()->u64{let g=fn_ref(f);return g();}",
        "fn f<T>(n:T)->T{return n;}fn main()->u64{let g=fn_ref(f);return g(1);}",
        "fn main()->u64{let g=fn_ref(missing);return g(1);}",
    ] {
        assert!(evaluate(source, Mode::Program, Options::default()).is_err());
    }
}
#[test]
fn suspending_collection_owned_callback_and_option_failure_preserve_source_rules() {
    let r = run(
        r#"fn transform(text:String)->Option<String>{print(text);std::time::sleep_ms(0);if str_eq(text,"bad"){return None;}return Some(str_concat(text,"!"));}
 fn main()->Option<Vec<String>>{let callback:Fn<String,Option<String>>=fn_ref(transform);let input:Vec<String>=vec_new();vec_push(input,"ok");vec_push(input,"bad");vec_push(input,"late");return Some([callback(text)?||text<-input]);}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::None));
    assert_eq!(r.output, b"okbad");
    let invalid = r#"fn transform(text:String)->String{std::time::sleep_ms(0);return text;}
 fn main()->u64{let callback:Fn<String,String>=fn_ref(transform);let text:String="moved";callback(text);return len(text);}"#;
    assert!(evaluate(invalid, Mode::Program, Options::default()).is_err());
    let r = run(
        r#"fn echo(text:string)->string{return text;}fn apply(f:Fn<String,String>)->String{return f("alias");}fn main()->String{return apply(fn_ref(echo));}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::Text("alias".into())));
}
