//! Static Shell module embedding example: every submission uses check_only.
//! This host program only reads and compiles CER source; it never starts a CER
//! VM. It checks retained binding types and source snapshot replacement, not
//! runtime value rollback. Unique temporary fixtures are retained and printed.
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use ucell_eval::shell::{Config, Session};
use ucell_eval::{Diagnostic, Execution};
use ucellc_mir::sum_layout::ValueShape;

type CheckResult = Result<Execution, Vec<Diagnostic>>;

fn checked(label: &str, result: CheckResult) -> Result<(), String> {
    match result {
        Ok(execution) => {
            assert!(execution.checked_only, "{label} must compile without a VM");
            assert!(execution.outcome.error.is_none(), "{label} returned a VM error");
            assert!(execution.outcome.reply.is_none(), "{label} returned a runtime value");
            assert!(execution.outcome.output.is_empty(), "{label} produced CER output");
            println!("checked: {label}");
            Ok(())
        }
        Err(errors) => Err(format!("{label}: {errors:?}")),
    }
}

fn rejected(label: &str, result: CheckResult, code: Option<&str>) -> Result<Vec<Diagnostic>, String> {
    match result {
        Ok(_) => Err(format!("{label}: expected the candidate to be rejected")),
        Err(errors) => {
            assert!(!errors.is_empty(), "{label} needs a diagnostic");
            if let Some(code) = code {
                assert!(errors.iter().any(|error| error.code == code), "{label}: {errors:?}");
            }
            println!("rejected as expected: {label}");
            Ok(errors)
        }
    }
}

fn binding_types(session: &Session) -> Vec<(String, ValueShape)> {
    session.bindings().into_iter().map(|(name, shape)| (name.into(), shape.clone())).collect()
}

fn write_source(path: &Path, source: &str) -> Result<(), String> {
    fs::write(path, source).map_err(|error| format!("{}: {error}", path.display()))
}

fn library(point_fields: &str, choice_variants: &str, value_function: &str) -> String {
    format!("module app.library;\nimport app.math;\nstruct Point {{ {point_fields} }}\nenum Choice {{ {choice_variants} }}\n{value_function}\n")
}

fn main() -> Result<(), String> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
    let root = std::env::temp_dir().join(format!("ucell-shell-module-check-{}-{stamp}", std::process::id()));
    // create_dir must succeed for this exact, unique path; never reuse or clear
    // an existing directory. All subsequent writes target our own fixtures.
    fs::create_dir(&root).map_err(|error| format!("{}: {error}", root.display()))?;
    println!("static-check fixtures retained at {}", root.display());
    let app = root.join("app");
    fs::create_dir(&app).map_err(|error| format!("{}: {error}", app.display()))?;
    let library_path = app.join("library.cer");
    let math_path = app.join("math.cer");
    let shadow_path = app.join("shadow.cer");
    let value_function = "fn value(x:i64)->i64 { return app.math.scale(x); }";
    let initial = library("x:i64", "Empty, Set(Point)", value_function);
    write_source(&library_path, &initial)?;
    write_source(&math_path, "module app.math;\nfn scale(x:i64)->i64 { return x*2; }\n")?;

    let mut session = Session::new(Config { check_only: true, module_root: root, ..Config::default() })
        .map_err(|errors| format!("cannot create static Shell: {errors:?}"))?;
    assert!(session.check_only());

    // Neither source module has main. Only the direct root is imported into
    // Shell scope; module metadata also reports its transitive dependency.
    checked("load library without main", session.load_module("app.library"))?;
    assert_eq!(session.module_imports(), &["app.library".to_owned()]);
    assert_eq!(session.modules(), vec!["app.library", "app.math"]);
    for source in [
        "let point:Point=Point{x:1};",
        "let choice:Choice=Choice::Set(clone(point));",
        "let grid:Vec<Vec<Point>>=vec_new();",
        "fn helper(x:i64)->i64 { return value(x); }",
        "fn identity<T>(x:T)->T { return x; }",
        "identity(clone(point))",
        "identity(7)",
        "helper(3)",
    ] {
        checked(source, session.submit(source))?;
    }
    let initial_bindings = binding_types(&session);
    assert_eq!(initial_bindings.len(), 3);
    for (name, shape) in session.bindings() {
        println!("retained type {name}: {:?}", session.display_shape(shape));
    }

    // A dependency's implementation changes while its signature remains
    // compatible. These assertions do not evaluate either implementation.
    write_source(&math_path, "module app.math;\nfn scale(x:i64)->i64 { return x*3; }\n")?;
    checked("replace dependency implementation", session.reload_modules())?;
    assert_eq!(binding_types(&session), initial_bindings);
    checked("helper after implementation replacement", session.submit("helper(4)"))?;
    checked("generic call after module replacement", session.submit("identity(clone(point))"))?;

    // Existing Shell definitions participate in candidate checking. Rejection
    // leaves their old source graph usable even while the disk file is broken.
    let wrong_signature = library("x:i64", "Empty, Set(Point)", "fn value(x:bool)->i64 { return 0; }");
    write_source(&library_path, &wrong_signature)?;
    rejected("signature incompatible with Shell helper", session.reload_modules(), None)?;
    assert_eq!(binding_types(&session), initial_bindings);
    assert_eq!(session.module_imports(), &["app.library".to_owned()]);
    checked("helper still compiles against committed snapshot", session.submit("helper(5)"))?;
    write_source(&library_path, &initial)?;
    checked("reload repaired signature", session.reload_modules())?;

    // Saved types protect field layouts, including references nested inside
    // containers. In this check-only session no runtime values are stored.
    let wider_point = library("x:i64, y:i64", "Empty, Set(Point)", value_function);
    write_source(&library_path, &wider_point)?;
    rejected("Point layout change with saved bindings", session.reload_modules(), Some("E_SHELL_TYPE_CHANGE"))?;
    assert_eq!(binding_types(&session), initial_bindings);
    for source in ["point.x", "choice", "grid"] {
        checked("old binding still compiles after rejected layout", session.submit(source))?;
    }
    assert!(session.drop_binding("point"));
    assert!(session.drop_binding("choice"));
    rejected("nested Vec still protects Point layout", session.reload_modules(), Some("E_SHELL_TYPE_CHANGE"))?;
    checked("nested binding still uses committed layout", session.submit("grid"))?;
    assert!(session.drop_binding("grid"));
    checked("replace Point after dropping affected bindings", session.reload_modules())?;
    checked("bind new Point layout", session.submit("let point:Point=Point{x:1,y:2};"))?;
    checked("bind Choice", session.submit("let choice:Choice=Choice::Set(clone(point));"))?;

    let wider_choice = library("x:i64, y:i64", "Empty, Set(Point), Other", value_function);
    write_source(&library_path, &wider_choice)?;
    let before_enum_change = binding_types(&session);
    rejected("Choice variants change with saved binding", session.reload_modules(), Some("E_SHELL_TYPE_CHANGE"))?;
    assert_eq!(binding_types(&session), before_enum_change);
    checked("old Choice still compiles", session.submit("choice"))?;
    assert!(session.drop_binding("choice"));
    checked("replace Choice after dropping affected binding", session.reload_modules())?;
    checked("new Choice variant compiles", session.submit("let choice:Choice=Choice::Other;"))?;

    // helper deliberately uses the short name value. A second direct module
    // with that export makes its candidate import scope ambiguous.
    write_source(&shadow_path, "module app.shadow;\nfn value(x:i64)->i64 { return x; }\n")?;
    let imports_before = session.module_imports().to_vec();
    let modules_before = session.modules().into_iter().map(str::to_owned).collect::<Vec<_>>();
    let ambiguity = rejected("ambiguous direct module", session.load_module("app.shadow"), Some("E_SHELL_MODULE"))?;
    assert!(ambiguity.iter().any(|error| error.message.contains("ambiguous imported function")));
    assert_eq!(session.module_imports(), imports_before.as_slice());
    assert_eq!(session.modules(), modules_before.iter().map(String::as_str).collect::<Vec<_>>());
    checked("helper after rejected import", session.submit("helper(6)"))?;

    session.reset();
    assert!(session.bindings().is_empty());
    assert!(session.definitions().is_empty());
    assert!(session.module_imports().is_empty());
    assert!(session.modules().is_empty());
    println!("static module checks complete; no CER code or runtime rollback checks executed");
    Ok(())
}
