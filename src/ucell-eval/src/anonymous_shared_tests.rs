use super::*;
use ucellc_mir::sum_layout::Value as V;
fn run(source: &str) -> Outcome {
    evaluate(source, Mode::Program, Options::default())
        .unwrap()
        .outcome
}
#[test]
fn anonymous_shared_literals_escape_suspend_and_compose() {
    let r = run(
        r#"fn factory(prefix:String)->Fn<u64,String>{return fn[prefix:String](n:u64)->String{std::time::sleep_ms(0);return str_concat(prefix,std::json::stringify(std::json::unsigned(n)));};}
 fn main()->String{callback=factory("value:");first:String=callback(1);return str_concat(first,callback(2));}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::Text("value:1value:2".into())));
    let r = run(
        r#"fn make<T>(saved:T)->Fn<T,T>{return fn[saved:T](value:T)->T{std::time::sleep_ms(0);return saved;};}
 fn main()->String{f:Fn<String,String>=make("kept");return f("discarded");}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::Text("kept".into())));
}
#[test]
fn anonymous_shared_shell_keeps_anonymous_helpers_and_snapshots() {
    let mut s = shell::Session::new(shell::Config::default()).unwrap();
    s.submit(r#"prefix:String="saved:";callback:Fn<u64,String>=fn[prefix:String=clone(prefix)](n:u64)->String{std::time::sleep_ms(0);return str_concat(prefix,std::json::stringify(std::json::unsigned(n)));};"#).unwrap();
    s.submit(r#"str_push(prefix,"changed");"#).unwrap();
    let r = s.submit("callback(3)").unwrap();
    assert_eq!(r.outcome.error, None);
    assert_eq!(r.outcome.reply, Some(V::Text("saved:3".into())));
    assert!(s
        .definitions()
        .iter()
        .all(|n| !n.contains("__ucell_lambda_")));
    assert!(s
        .submit("fn(n:u64)->u64{return n+1;}")
        .unwrap()
        .outcome
        .error
        .is_none());
}
#[test]
fn anonymous_shared_two_callbacks_observe_one_mutable_cell() {
    let r = run(
        r#"fn main()->Result<u64,String>{counter:Shared<u64>=shared_new(0)?;
 add:Fn<u64,Result<u64,String>>=fn[counter:Shared<u64>](n:u64)->Result<u64,String>{std::time::sleep_ms(0);return shared_add(counter,n);};
 read:Fn<Result<u64,String>>=fn[counter:Shared<u64>]()->Result<u64,String>{return shared_get(counter);};
 a:u64=add(2)?;b:u64=add(3)?;total:u64=read()?;shared_close(counter);return Ok(a+b+total);}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::Ok(Box::new(V::U64(12)))));
}
#[test]
fn anonymous_shared_owned_snapshots_swap_and_closed_errors() {
    let r = run(
        r#"fn main()->Result<String,String>{cell:Shared<String>=shared_new("before")?;
 read=fn[cell:Shared<String>]()->Result<String,String>{std::time::sleep_ms(0);return shared_get(cell);};
 old:String=shared_swap(cell,"after")?;current:String=read()?;shared_close(cell);
 case shared_get(cell) of Ok(value) -> begin return Err("closed cell unexpectedly opened"); end; Err(error) -> begin return Ok(str_concat(old,current)); end end}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(
        r.reply,
        Some(V::Ok(Box::new(V::Text("beforeafter".into()))))
    );
}
#[test]
fn anonymous_shared_errors_do_not_bypass_types_or_capture_ownership() {
    for source in [
  "fn main()->u64{n:u64=7;f:Fn<u64>=fn()->u64{return n;};return f();}",
  "fn main()->u64{text:String=\"moved\";f:Fn<String>=fn[text:String]()->String{return text;};f();return len(text);}",
  "fn main()->Result<u64,String>{cell:Shared<String>=shared_new(\"x\")?;return shared_add(cell,1);}",
  "fn main()->u64{f=fn[n:u64](n:u64)->u64{return n;};return 1;}",
  "fn __ucell_lambda_forged()->u64{return 7;}",
  "fn broken(f:Fn)->u64{return f();}fn main()->Result<u64,String>{c:Shared<u64>=shared_new(0)?;shared_close(c);return Ok(0);}",
 ]{assert!(evaluate(source,Mode::Program,Options::default()).is_err());}
}
#[test]
fn anonymous_shared_owned_reads_are_snapshots_and_atomic_add_survives_overflow() {
    let r = run(
        r#"fn main()->Result<u64,String>{values:Vec<u64>=vec_new();cell:Shared<Vec<u64>>=shared_new(values)?;
 snapshot:Vec<u64>=shared_get(cell)?;vec_push(snapshot,9);size:u64=len(shared_get(cell)?);assert(size==0);
 shared_set(cell,snapshot)?;old:Vec<u64>=shared_swap(cell,vec_new())?;shared_close(cell);
 independent:Shared<u64>=shared_new(10)?;separate:Shared<u64>=shared_new(1)?;shared_add(separate,1)?;assert(shared_get(independent)?==10);shared_close(separate);shared_close(independent);
 counter:Shared<u64>=shared_new(18446744073709551615)?;
 case shared_add(counter,1) of Ok(value) -> begin return Err("overflow unexpectedly succeeded"); end; Err(error) -> begin end end
 unchanged:u64=shared_get(counter)?;assert(unchanged==18446744073709551615);shared_close(counter);
 signed:Shared<i64>=shared_new(-9223372036854775808)?;case shared_add(signed,-1) of Ok(value) -> begin return Err("signed overflow unexpectedly succeeded"); end; Err(error) -> begin end end
 assert(shared_get(signed)?==(-9223372036854775808));assert(shared_add(signed,1)?==(-9223372036854775807));shared_close(signed);
 inferred=shared_new(7)?;assert(shared_add(inferred,1)?==8);shared_close(inferred);return Ok(len(old));}"#,
    );
    assert_eq!(r.error, None);
    assert_eq!(r.reply, Some(V::Ok(Box::new(V::U64(1)))));
}
