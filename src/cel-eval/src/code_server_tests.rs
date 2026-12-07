use super::*;
use crate::{evaluate_with_runtime, Mode, Options, Runtime};

fn text(s: &str) -> Value {
    Value::Text(s.into())
}
fn atom(s: &str) -> Value {
    Value::atom(s).unwrap()
}
fn term_int(n: i64) -> Value {
    Value::Variant {
        tag: term::TAG_INT,
        payload: Some(Box::new(Value::I64(n))),
    }
}
fn term_str(s: &str) -> Value {
    Value::Variant {
        tag: term::TAG_STR,
        payload: Some(Box::new(Value::Text(s.into()))),
    }
}
fn terms(items: Vec<Value>) -> Value {
    Value::Vector {
        capacity: items.len(),
        elements: items.into(),
    }
}
fn library(n: i64) -> String {
    format!("module peer; pub fn calc(x:i64)->i64{{return x+{n};}} fn hidden()->i64{{return 99;}}")
}

#[test]
fn code_path_precedence_reload_and_private_exports() {
    let root = std::env::temp_dir().join(format!("cel-code-path-{}", std::process::id()));
    let a = root.join("a");
    let b = root.join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("peer.cer"), library(1)).unwrap();
    std::fs::write(b.join("peer.cer"), library(9)).unwrap();
    let path = CodePath {
        prepend: vec![a.clone(), b.clone()],
        append: vec![b.clone()],
    };
    let runtime = Runtime {
        code_path: path.clone(),
        ..Default::default()
    };
    let run = evaluate_with_runtime(
        "fn main()->i64{return peer:calc(3);}",
        Mode::Program,
        Options::default(),
        runtime.clone(),
    )
    .unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::I64(12)),
        "{:?}",
        run.outcome.error
    );
    let mut shell = crate::shell::Session::new(crate::shell::Config {
        module_root: a.clone(),
        code_path: path.clone(),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        shell.submit("peer:calc(3)").unwrap().outcome.reply,
        Some(Value::I64(12))
    );
    let lookup = shell.submit(r#"std::code::is_loaded("peer")"#).unwrap();
    assert_eq!(
        lookup.outcome.reply,
        Some(Value::Ok(Box::new(Value::Bool(true)))),
        "{:?}",
        lookup.outcome.error
    );
    let source = r#"import std.term; async fn main()->Result<Term,String>{args:Vec<Term>=vec_new();vec_push(args,std_term:int(3));return await std::code::apply('peer','calc',args);}"#;
    let run = evaluate_with_runtime(source, Mode::Program, Options::default(), runtime).unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(term_int(12)))),
        "{:?}",
        run.outcome.error
    );
    let mut s = Server {
        roots: path.directories(None).unwrap(),
        dirs: path.directories(None).unwrap(),
        package: None,
        dynamic_sources: Default::default(),
        linked: Default::default(),
        images: Default::default(),
        snapshot: Default::default(),
    };
    let call = |s: &mut Server, f: &str| {
        s.request(
            "std::code::apply",
            &[atom("peer"), atom(f), terms(vec![term_int(3)])],
            Default::default(),
            None,
        )
    };
    assert_eq!(call(&mut s, "calc").unwrap(), term_int(12));
    assert!(call(&mut s, "hidden").is_err());
    std::fs::write(
        b.join("peer.cer"),
        "module peer; pub fn calc()->i64{return false;}",
    )
    .unwrap();
    assert!(s
        .request("std::code::load_file", &[text("peer")], Default::default(), None)
        .is_err());
    assert_eq!(call(&mut s, "calc").unwrap(), term_int(12));
    std::fs::write(b.join("peer.cer"), library(15)).unwrap();
    s.request("std::code::load_file", &[text("peer")], Default::default(), None)
        .unwrap();
    assert_eq!(call(&mut s, "calc").unwrap(), term_int(18));
    let nested = b.join("domain");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        nested.join("math.cer"),
        "module domain.math; pub fn identity(x:i64)->i64{return x;}",
    )
    .unwrap();
    let answer = evaluate_with_runtime(
        "fn main()->i64{return domain::math::identity(8);}",
        Mode::Program,
        Default::default(),
        Runtime {
            code_path: path.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        answer.outcome.reply,
        Some(Value::I64(8)),
        "{:?}",
        answer.outcome.error
    );
    std::fs::remove_file(nested.join("math.cer")).unwrap();
    std::fs::remove_dir(nested).unwrap();
    assert!(s.location("../peer").is_err());
    s.request(
        "std::code::add_patha",
        &[text(a.to_str().unwrap())],
        Default::default(),
        None,
    )
    .unwrap();
    s.request("std::code::load_file", &[text("peer")], Default::default(), None)
        .unwrap();
    assert_eq!(call(&mut s, "calc").unwrap(), term_int(4));
    assert!(s
        .request("std::code::add_pathz", &[text("..")], Default::default(), None)
        .is_err());
    for dir in [&a, &b] {
        std::fs::remove_file(dir.join("peer.cer")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn code_loads_managed_libraries_without_starting_actors() {
    let modules = BTreeMap::from([
        ("app".into(), r#"module app; async fn main()->Result<String,String>{return await std::code::load_file("workers");}"#.into()),
        ("workers".into(), "module workers; actor Counter{state{n:u64=0;}on Get()->u64{return state.n;}}".into()),
    ]);
    let run = crate::evaluate_in_memory_project_with_runtime(
        &modules,
        "app",
        Default::default(),
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(text("workers")))),
        "{:?}",
        run.outcome.error
    );
}

#[test]
fn managed_module_reflection_reports_actor_types_without_starting_them() {
    let modules = BTreeMap::from([
        (
            "app".into(),
            r#"module app; import std.term; async fn main()->Result<String,String>{args:Vec<Term>=vec_new();vec_push(args,std_term:atom('actors'));t = (await std::code::apply('workers','module_info',args))?; first = std_term:at(t, 0)?; name = case first of Some(v) -> case std_term:as_str(v) of Some(s) -> s; None -> "" end; None -> "" end; return Ok(name);}"#.into(),
        ),
        (
            "workers".into(),
            "module workers; actor Counter{state{n:u64=0;}on Get()->u64{return state.n;}}".into(),
        ),
    ]);
    let run = crate::evaluate_in_memory_project_with_runtime(
        &modules,
        "app",
        Default::default(),
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(text("Counter")))),
        "{:?}",
        run.outcome.error
    );
}

#[test]
fn reflection_survives_source_free_deployment_and_option_changes() {
    use celc_project::{
        bundle::{compile_with_options, CompileOptions},
        config::ProjectConfig,
    };
    let dir = std::env::temp_dir().join(format!("cel-reflection-{}", std::process::id()));
    let root = dir.join("author");
    let source = root.join("src/domain");
    let deploy = dir.join("deploy");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&deploy).unwrap();
    let file = source.join("math.cer");
    std::fs::write(
        &file,
        "module domain.math;\nexport [twice/1];\nfn twice(n:i64=2)->i64{return n+n;}\nfn hidden()->i64{return 9;}",
    )
    .unwrap();
    let cfg = ProjectConfig::default_for(&root);
    let mut options = CompileOptions {
        deterministic: true,
        debug_info: true,
        force: true,
    };
    assert_eq!(
        compile_with_options(&cfg, &options, |_| Ok(()))
            .unwrap()
            .compiled,
        1
    );
    options.force = false;
    assert_eq!(
        compile_with_options(&cfg, &options, |_| Ok(()))
            .unwrap()
            .cached,
        1
    );
    let artifact = root.join("cbin/domain.math.ccm");
    std::fs::copy(&artifact, deploy.join("domain.math.ccm")).unwrap();
    options.debug_info = false;
    assert_eq!(
        compile_with_options(&cfg, &options, |_| Ok(()))
            .unwrap()
            .compiled,
        1
    );
    std::fs::remove_file(&file).unwrap();
    let runtime = Runtime {
        code_path: CodePath {
            prepend: vec![deploy.clone()],
            append: vec![],
        },
        ..Default::default()
    };
    let run = evaluate_with_runtime(
        "fn main()->String{return std::json::stringify(domain::math::module_info());}",
        Mode::Program,
        Options::default(),
        runtime.clone(),
    )
    .unwrap();
    let Some(Value::Text(result)) = run.outcome.reply else {
        panic!("{:?}", run.outcome.error);
    };
    let info: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(info["module"], "domain.math");
    assert_eq!(info["compile"]["format"], "ccm");
    assert_eq!(info["compile"]["deterministic"], true);
    assert!(info["compile"].get("source").is_none());
    assert_eq!(info["debug_info"]["twice/1"]["line"], 3);
    assert_eq!(
        info["exports"],
        serde_json::json!([["module_info", 0], ["module_info", 1], ["twice", 0], ["twice", 1]])
    );
    assert!(info["functions"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!(["hidden", 0])));
    let source = r#"import std.term; async fn main()->Result<Term,String>{args:Vec<Term>=vec_new();vec_push(args,std_term:atom('module'));return await std::code::apply('domain.math','module_info',args);}"#;
    let run = evaluate_with_runtime(source, Mode::Program, Options::default(), runtime).unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(term_str("domain.math")))),
        "{:?}",
        run.outcome.error
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn code_facade_loads_a_library_from_an_in_memory_package() {
    let modules = BTreeMap::from([
        ("app".into(), r#"module app; import std.code; async fn main()->Result<String,String>{return await std_code:ensure_loaded("peer");}"#.into()),
        ("peer".into(), library(3)),
    ]);
    let run = crate::evaluate_in_memory_project_with_runtime(
        &modules,
        "app",
        Default::default(),
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(text("peer")))),
        "{:?}",
        run.outcome.error
    );
}

#[test]
fn load_source_exports_hot_reload_and_soft_purge() {
    let mut s = Server {
        roots: vec![],
        dirs: vec![],
        package: None,
        dynamic_sources: Default::default(),
        linked: Default::default(),
        images: Default::default(),
        snapshot: Default::default(),
    };
    let v1 = r#"module dyn_calc; export [add/2]; fn add(x:i64, y:i64)->i64{ print("ok"); return x + y; } fn secret()->i64{ return 7; }"#;
    assert_eq!(
        s.request(
            "std::code::load_source",
            &[text("dyn_calc"), text(v1)],
            Default::default(),
            None,
        )
        .unwrap(),
        text("dyn_calc")
    );
    assert_eq!(
        s.request("std::code::is_loaded", &[text("dyn_calc")], Default::default(), None)
            .unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        s.request("std::code::which", &[text("dyn_calc")], Default::default(), None)
            .unwrap(),
        text("dynamic:dyn_calc")
    );
    assert_eq!(
        s.request(
            "std::code::function_exported",
            &[text("dyn_calc"), text("add"), Value::U64(2)],
            Default::default(),
            None,
        )
        .unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        s.request(
            "std::code::function_exported",
            &[text("dyn_calc"), text("add"), Value::U64(1)],
            Default::default(),
            None,
        )
        .unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        s.request(
            "std::code::function_exported",
            &[text("dyn_calc"), text("secret"), Value::U64(0)],
            Default::default(),
            None,
        )
        .unwrap(),
        Value::Bool(false)
    );
    let exports = s
        .request("std::code::exports", &[text("dyn_calc")], Default::default(), None)
        .unwrap();
    let Value::Vector { elements: items, .. } = exports else {
        panic!("expected exports vector, got {exports:?}");
    };
    assert!(items.contains(&text("add/2")), "exports={items:?}");
    assert!(!items.contains(&text("secret/0")), "exports={items:?}");

    let call_add = |s: &mut Server| {
        s.request(
            "std::code::apply",
            &[
                atom("dyn_calc"),
                atom("add"),
                terms(vec![term_int(10), term_int(5)]),
            ],
            Default::default(),
            None,
        )
    };
    assert_eq!(call_add(&mut s).unwrap(), term_int(15));

    assert_eq!(
        s.request("std::code::soft_purge", &[text("dyn_calc")], Default::default(), None)
            .unwrap(),
        Value::Bool(true)
    );

    let broken_v2 = "module dyn_calc; pub fn add(x:i64, y:i64)->i64{ return false; }";
    assert!(s
        .request(
            "std::code::load_source",
            &[text("dyn_calc"), text(broken_v2)],
            Default::default(),
            None,
        )
        .is_err());
    assert_eq!(call_add(&mut s).unwrap(), term_int(15));

    let v2 = "module dyn_calc; pub fn add(x:i64, y:i64)->i64{ return (x + y) * 2; }";
    s.request(
        "std::code::load_source",
        &[text("dyn_calc"), text(v2)],
        Default::default(),
        None,
    )
    .unwrap();
    assert_eq!(call_add(&mut s).unwrap(), term_int(30));

    let pinned = s
        .images
        .get("dyn_calc")
        .and_then(|slot| slot.old.clone())
        .expect("old generation present");
    assert_eq!(
        s.request("std::code::soft_purge", &[text("dyn_calc")], Default::default(), None)
            .unwrap(),
        Value::Bool(false)
    );
    drop(pinned);
    assert_eq!(
        s.request("std::code::soft_purge", &[text("dyn_calc")], Default::default(), None)
            .unwrap(),
        Value::Bool(true)
    );
    assert!(s.images.get("dyn_calc").unwrap().old.is_none());

    let consumer =
        "module dyn_use; import dyn_calc; pub fn run(n:i64)->i64{ return dyn_calc:add(n, 1); }";
    s.request(
        "std::code::load_source",
        &[text("dyn_use"), text(consumer)],
        Default::default(),
        None,
    )
    .unwrap();
    assert_eq!(
        s.request(
            "std::code::apply",
            &[atom("dyn_use"), atom("run"), terms(vec![term_int(4)])],
            Default::default(),
            None,
        )
        .unwrap(),
        term_int(10)
    );
}

#[test]
fn eval_runs_sandboxed_expressions_and_enforces_budgets() {
    let source = r#"
        import std.code;
        import std.term;
        async fn main() -> Result<i64, String> {
            ra = await std_code:eval("1 + 2 * 3");
            a = ra?;
            rb = await std_code:eval("lists:sum(lists:seq(1, 5))");
            b = rb?;
            rok = await std_code:load_source("dyn_m", "module dyn_m; pub fn dbl(x:i64)->i64{return x*2;}");
            ok = rok?;
            rhas = await std_code:function_exported(ok, "dbl", 1);
            has = rhas?;
            args: Vec<Term> = vec_new();
            vec_push(args, std_term:int(21));
            rc = await std_code:apply('dyn_m', 'dbl', args);
            c = rc?;
            val = case std_term:as_int(c) of Some(v) -> v; None -> -1 end;
            if has -> return Ok(val); end
            return Err("missing export");
        }
    "#;
    let run = evaluate_with_runtime(source, Mode::Program, Options::default(), Runtime::default())
        .unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(Value::I64(42)))),
        "{:?}",
        run.outcome.error
    );

    let mut s = Server {
        roots: vec![],
        dirs: vec![],
        package: None,
        dynamic_sources: Default::default(),
        linked: Default::default(),
        images: Default::default(),
        snapshot: Default::default(),
    };
    let huge = "1+".repeat(40_000) + "1";
    assert!(s
        .request("std::code::eval", &[text(&huge)], Default::default(), None)
        .is_err());

    let tight = owned_async::Options {
        max_memory_bytes: 1,
        ..Default::default()
    };
    let loop_expr = "i = 0; while i < 10000 { i = i + 1; } i";
    assert!(s
        .request("std::code::eval", &[text(loop_expr)], tight, None)
        .is_err());

    let actor_src = "actor A { state { x: i64 = 0; } on Get() -> i64 { return state.x; } }";
    assert!(s
        .request("std::code::eval", &[text(actor_src)], Default::default(), None)
        .is_err());
}

#[test]
fn apply_atom_term_types_errors_and_fast_path_reload() {
    let source = r#"
        import std.code;
        import std.term;
        async fn main() -> Result<i64, String> {
            _ = (await std_code:load_source(
                "fast_m",
                "module fast_m;
                 pub fn add(a: i64, b: i64) -> i64 { return a + b; }
                 pub fn greet(who: String, tag: atom) -> String { return who; }
                 pub fn sum_list(xs: Vec<i64>) -> i64 {
                     total: i64 = 0;
                     for x in xs { total = total + x; }
                     return total;
                 }"
            ))?;

            // Repeated calls hit the in-thread fast path.
            total: i64 = 0;
            i: i64 = 0;
            while i < 50 {
                args: Vec<Term> = vec_new();
                vec_push(args, std_term:int(i));
                vec_push(args, std_term:int(1));
                t = (await std_code:apply('fast_m', 'add', args))?;
                v = case std_term:as_int(t) of Some(x) -> x; None -> -100000 end;
                total = total + v;
                i = i + 1;
            }

            // String + atom round-trip.
            gargs: Vec<Term> = vec_new();
            vec_push(gargs, std_term:str("ucell"));
            vec_push(gargs, std_term:atom('ok'));
            gt = (await std_code:apply('fast_m', 'greet', gargs))?;
            gs = case std_term:as_str(gt) of Some(s) -> s; None -> "" end;
            if gs != "ucell" -> return Err("bad str"); end

            // List<Heap<Term>> -> Vec<i64> round-trip.
            lst = std_term:empty_list();
            lst = std_term:push(lst, std_term:int(10))?;
            lst = std_term:push(lst, std_term:int(20))?;
            lst = std_term:push(lst, std_term:int(12))?;
            largs: Vec<Term> = vec_new();
            vec_push(largs, lst);
            lt = (await std_code:apply('fast_m', 'sum_list', largs))?;
            list_sum: i64 = case std_term:as_int(lt) of Some(v) -> v; None -> -100000 end;

            // Type mismatch returns Err cleanly without crashing.
            bad_args: Vec<Term> = vec_new();
            vec_push(bad_args, std_term:str("oops"));
            vec_push(bad_args, std_term:int(1));
            bad_res = await std_code:apply('fast_m', 'add', bad_args);
            bad_ok: bool = case bad_res of Ok(_) -> true; Err(_) -> false end;
            if bad_ok -> return Err("expected type mismatch"); end

            // Hot-reload updates the fast-path snapshot immediately.
            _ = (await std_code:load_source(
                "fast_m",
                "module fast_m; pub fn add(a: i64, b: i64) -> i64 { return (a + b) * 10; }"
            ))?;
            rargs: Vec<Term> = vec_new();
            vec_push(rargs, std_term:int(3));
            vec_push(rargs, std_term:int(4));
            rt = (await std_code:apply('fast_m', 'add', rargs))?;
            reloaded: i64 = case std_term:as_int(rt) of Some(v) -> v; None -> -100000 end;

            // sum(1..=50) = 1275, list_sum = 42, reloaded = 70 -> 1387
            return Ok(total + list_sum + reloaded);
        }
    "#;
    let run = evaluate_with_runtime(source, Mode::Program, Options::default(), Runtime::default())
        .unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(Value::I64(1387)))),
        "{:?}",
        run.outcome.error
    );
}
