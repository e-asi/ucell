//! Private call targets used only by managed Actor table lowering.
use ucellc_parser::{self as ast, Expr, Function, Item, Program};

pub struct TablePoint {
    name: &'static str,
    stub: &'static str,
    pub operation: &'static str,
    pub arguments: usize,
    pub output: &'static str,
}

const POINTS: [TablePoint; 3] = [
    TablePoint { name: "std::table::get", stub: "__ucell_owned_async_table_get", operation: "get", arguments: 2, output: "Option<Binary>" },
    TablePoint { name: "std::table::put", stub: "__ucell_owned_async_table_put", operation: "put", arguments: 3, output: "bool" },
    TablePoint { name: "std::table::remove", stub: "__ucell_owned_async_table_remove", operation: "remove", arguments: 2, output: "bool" },
];

pub fn table_point(name: &str) -> Option<&'static TablePoint> {
    POINTS.iter().find(|point| point.name == name)
}

pub(super) fn is_table_point(name: &str) -> bool {
    table_point(name).is_some()
}

pub fn table_point_callee(name: &str) -> Option<&'static str> {
    POINTS.iter().find(|point| point.stub == name).map(|point| point.name)
}

pub(super) fn rewrite(program: &Program, source: &Function) -> Option<Program> {
    let mut used = [false; POINTS.len()];
    let mut source = source.clone();
    ast::ast_walk::block(&mut source.body, &mut |expr| expression(expr, &mut used));
    if !used.iter().any(|used| *used) { return None; }

    let mut program = program.clone();
    let dst = program.items.iter_mut().find_map(|item| match item {
        Item::Function(f) if f.name == source.name => Some(f),
        _ => None,
    })?;
    let source_name = source.name.clone();
    *dst = source;
    for (point, used) in POINTS.iter().zip(used) {
        let (callee, stub) = (point.name, point.stub);
        if !used { continue; }
        let mut signature = program.items.iter().find_map(|item| match item {
            Item::Function(f) if f.name == callee => Some(f.clone()),
            _ => None,
        })?;
        signature.name = stub.into();
        signature.is_async = false;
        if let Some(spans) = program.spans.get_mut(&source_name) {
            for (name, _) in &mut spans.calls {
                if name == callee { *name = stub.into(); }
            }
        }
        program.items.push(Item::Function(signature));
    }
    Some(program)
}

fn expression(value: &mut Expr, used: &mut [bool; POINTS.len()]) {
    ast::ast_walk::children(value, &mut |child| expression(child, used));
    let Expr::Unary { operator, operand } = value else { return };
    if operator != "await" { return; }
    let mut call = operand.as_mut();
    while let Expr::Group(inner) = call { call = inner; }
    let Expr::Call { callee, arguments } = call else { return };
    let Some(index) = ast::runtime_primitives::direct_callee(callee)
        .and_then(|name| POINTS.iter().position(|point| name == point.name)) else { return };
    used[index] = true;
    *value = Expr::Call {
        callee: Box::new(Expr::Variable(POINTS[index].stub.into())),
        arguments: std::mem::take(arguments),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::owned::{lower_managed_program, lower_program, SegmentExit};
    use ucellc_mir::nested::Op;

    #[test]
    fn managed_point_loops_preserve_the_original_result_and_control_flow() {
        let source = ast::parse(r#"async fn entry(t:u64, n:u64)->Result<u64,String>{
            i:u64=0;
            while i<n {
                key=<<i:64/big>>;
                assert((await std::table::put(t,clone(key),clone(key)))?);
                v=(await std::table::get(t,key))?;
                case v of Some(bytes)->begin assert(len(bytes)==8); end;
                    None->begin return Err("missing"); end end;
                assert((await std::table::remove(t,<<i:64/big>>))?);
                i+=1;
            }
            return Ok(i);
        }"#).unwrap();
        let original = lower_program(&source, "entry").unwrap();
        assert!(original.entry().segments().iter().any(|s| matches!(&s.exit, SegmentExit::Await { callee, .. } if callee == "std::table::get")));
        let managed = lower_managed_program(&source, "entry").unwrap();
        let plan = managed.entry();
        assert_eq!(plan.result(), original.entry().result());
        assert_eq!(plan.segments().len(), 1);
        assert_eq!(plan.segments()[0].exit, SegmentExit::Complete);
        let calls: Vec<_> = plan.segments()[0].function.blocks.iter().flat_map(|b| &b.operations)
            .filter_map(|op| match op { Op::Call { name, .. } => table_point_callee(name), _ => None }).collect();
        assert_eq!(calls, ["std::table::put", "std::table::get", "std::table::remove"]);
        assert_eq!(table_point_callee("__ucell_owned_async_table_get_many"), None);
    }

    #[test]
    fn named_table_lookup_preserves_point_loop_after_the_await() {
        let source=ast::parse(r#"async fn entry(a:u64,b:u64)->Result<u64,String>{
            t=case (await std::table::whereis("bench"))? of Some(h)->h; None->0 end;
            i:u64=a;
            while i<b {
                assert((await std::table::put(t,<<i:64/big>>,<<i:64/big>>))?);
                i+=1;
            }
            return Ok(i-a);
        }"#).unwrap();
        let managed=lower_managed_program(&source,"entry").unwrap();
        let segments=managed.entry().segments();
        assert!(segments.iter().any(|s|matches!(&s.exit,SegmentExit::Await{callee,..} if callee=="std::table::whereis")));
        let point=segments.iter().find(|s|s.function.blocks.iter().flat_map(|b|&b.operations).any(
            |op|matches!(op,Op::Call{name,..} if table_point_callee(name).is_some()))).unwrap();
        assert_eq!(point.exit,SegmentExit::Complete);
        assert!(point.function.blocks.len()>1);
    }

    #[test]
    fn managed_points_keep_unrelated_awaits_and_reject_reserved_source_names() {
        let source = ast::parse("async fn entry(t:u64,k:Binary)->Result<Option<Binary>,String>{await std::time::sleep_ms(0); return await std::table::get(t,k);}").unwrap();
        let managed = lower_managed_program(&source, "entry").unwrap();
        let waits: Vec<_> = managed.entry().segments().iter().filter_map(|s| match &s.exit {
            SegmentExit::Await { callee, .. } => Some(callee.as_str()), _ => None,
        }).collect();
        assert_eq!(waits, ["std::time::sleep_ms"]);
        let forged = ast::parse("fn __ucell_owned_async_table_get()->bool{true} async fn entry()->bool{return __ucell_owned_async_table_get();}").unwrap();
        assert!(lower_managed_program(&forged, "entry").is_err());
    }
}
