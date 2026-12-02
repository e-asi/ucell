use super::*;
use crate::{evaluate_with_runtime, Mode, Options, Runtime};
fn text(s: &str) -> Value {
    Value::Text(s.into())
}
fn library(n: i64) -> String {
    format!("module peer; pub fn calc(x:i64)->i64{{return x+{n};}} fn hidden()->i64{{return 99;}}")
}
#[test]
fn code_path_precedence_reload_and_private_exports() {
    let root = std::env::temp_dir().join(format!("ucell-code-path-{}", std::process::id()));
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
    let source = r#"async fn main()->Result<String,String>{args:Vec<String>=vec_new();vec_push(args,"3");return await std::code::apply("peer","calc",args);}"#;
    let run = evaluate_with_runtime(source, Mode::Program, Options::default(), runtime).unwrap();
    assert_eq!(
        run.outcome.reply,
        Some(Value::Ok(Box::new(text(r#""12""#)))),
        "{:?}",
        run.outcome.error
    );
    let mut s = Server {
        roots: path.directories(None).unwrap(),
        dirs: path.directories(None).unwrap(),
        package: None,
        linked: Default::default(),
        images: Default::default(),
    };
    let call = |s: &mut Server, f: &str| {
        s.request(
            "std::code::apply",
            &[text("peer"), text(f), strings(["3".into()].into_iter())],
            Default::default(),
        )
    };
    assert_eq!(call(&mut s, "calc").unwrap(), text(r#""12""#));
    assert!(call(&mut s, "hidden").is_err());
    std::fs::write(
        b.join("peer.cer"),
        "module peer; pub fn calc()->i64{return false;}",
    )
    .unwrap();
    assert!(s
        .request("std::code::load_file", &[text("peer")], Default::default())
        .is_err());
    assert_eq!(call(&mut s, "calc").unwrap(), text(r#""12""#));
    std::fs::write(b.join("peer.cer"), library(15)).unwrap();
    s.request("std::code::load_file", &[text("peer")], Default::default())
        .unwrap();
    assert_eq!(call(&mut s, "calc").unwrap(), text(r#""18""#));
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
    )
    .unwrap();
    s.request("std::code::load_file", &[text("peer")], Default::default())
        .unwrap();
    assert_eq!(call(&mut s, "calc").unwrap(), text(r#""4""#));
    assert!(s
        .request("std::code::add_pathz", &[text("..")], Default::default())
        .is_err());
    for dir in [&a, &b] {
        std::fs::remove_file(dir.join("peer.cer")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    std::fs::remove_dir(root).unwrap();
}
#[test]
fn code_loads_managed_libraries_without_starting_actors() {
    let modules=BTreeMap::from([
        ("app".into(),r#"module app; async fn main()->Result<String,String>{return await std::code::load_file("workers");}"#.into()),
        ("workers".into(),"module workers; actor Counter{state{n:u64=0;}on Get()->u64{return state.n;}}".into()),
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
        ("app".into(), r#"module app; async fn main()->Result<String,String>{args:Vec<String>=vec_new();vec_push(args,"'actors'");return await std::code::apply("workers","module_info",args);}"#.into()),
        ("workers".into(),"module workers; actor Counter{state{n:u64=0;}on Get()->u64{return state.n;}}".into()),
    ]);
    let run = crate::evaluate_in_memory_project_with_runtime(&modules,"app",Default::default(),Default::default()).unwrap();
    assert_eq!(run.outcome.reply, Some(Value::Ok(Box::new(text(r#"["Counter"]"#)))), "{:?}", run.outcome.error);
}
#[test]
fn reflection_survives_source_free_deployment_and_option_changes() {
    use ucellc_project::{bundle::{compile_with_options, CompileOptions}, config::ProjectConfig};
    let dir = std::env::temp_dir().join(format!("ucell-reflection-{}", std::process::id()));
    let root = dir.join("author");
    let source = root.join("src/domain");
    let deploy = dir.join("deploy");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&deploy).unwrap();
    let file = source.join("math.cer");
    std::fs::write(&file, "module domain.math;\nexport [twice/1];\nfn twice(n:i64=2)->i64{return n+n;}\nfn hidden()->i64{return 9;}").unwrap();
    let cfg = ProjectConfig::default_for(&root);
    let mut options = CompileOptions { deterministic: true, debug_info: true, force: true };
    assert_eq!(compile_with_options(&cfg, &options, |_| Ok(())).unwrap().compiled, 1);
    options.force = false;
    assert_eq!(compile_with_options(&cfg, &options, |_| Ok(())).unwrap().cached, 1);
    let artifact = root.join("ebin/domain.math.ucm");
    std::fs::copy(&artifact, deploy.join("domain.math.ucm")).unwrap();
    options.debug_info = false;
    assert_eq!(compile_with_options(&cfg, &options, |_| Ok(())).unwrap().compiled, 1);
    std::fs::remove_file(&file).unwrap();
    let runtime = Runtime { code_path: CodePath { prepend: vec![deploy.clone()], append: vec![] }, ..Default::default() };
    let run = evaluate_with_runtime("fn main()->String{return std::json::stringify(domain::math::module_info());}", Mode::Program, Options::default(), runtime.clone()).unwrap();
    let Some(Value::Text(result)) = run.outcome.reply else { panic!("{:?}", run.outcome.error); };
    let info: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(info["module"], "domain.math");
    assert_eq!(info["compile"]["format"], "ucm");
    assert_eq!(info["compile"]["deterministic"], true);
    assert!(info["compile"].get("source").is_none());
    assert_eq!(info["debug_info"]["twice/1"]["line"], 3);
    assert_eq!(info["exports"], serde_json::json!([["module_info",0],["module_info",1],["twice",0],["twice",1]]));
    assert!(info["functions"].as_array().unwrap().contains(&serde_json::json!(["hidden",0])));
    let source = r#"async fn main()->Result<String,String>{args:Vec<String>=vec_new();vec_push(args,"'module'");return await std::code::apply("domain.math","module_info",args);}"#;
    let run = evaluate_with_runtime(source, Mode::Program, Options::default(), runtime).unwrap();
    assert_eq!(run.outcome.reply, Some(Value::Ok(Box::new(text(r#""domain.math""#)))), "{:?}", run.outcome.error);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn code_facade_loads_a_library_from_an_in_memory_package() {
    let modules=BTreeMap::from([
 ("app".into(),r#"module app; import std.code; async fn main()->Result<String,String>{return await std_code:ensure_loaded("peer");}"#.into()),
 ("peer".into(),library(3))]);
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
