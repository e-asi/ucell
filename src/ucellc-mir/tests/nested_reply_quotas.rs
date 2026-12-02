use ucellc_mir::sum_layout::{Value, ValueShape as Shape};
use ucellc_parser::value_limits;

/// Resource limits are process-wide. This test binary installs a small budget
/// before any layout is read so the boundary cases use small allocations.
#[test]
fn nested_reply_validation_honors_configured_limits() {
    value_limits::configure_heap_bytes(8).unwrap();
    value_limits::configure_type_depth(2).unwrap();
    value_limits::configure_inline_bytes(24).unwrap();
    let shape = Shape::Result(
        Box::new(Shape::Option(Box::new(Shape::Binary))),
        Box::new(Shape::HeapText),
    );
    let reply = |n| Value::Ok(Box::new(Value::Some(Box::new(Value::bytes(vec![0; n])))));
    assert!(shape.validate_value(&reply(8)).is_ok());
    assert!(shape.validate_value(&reply(9)).is_err());
    assert!(shape
        .validate_value(&Value::Err(Box::new(Value::Text("123456789".into()))))
        .is_err());
    let too_deep = Shape::Option(Box::new(shape));
    assert!(too_deep.validate_value(&Value::None).is_err());
    let too_wide = Shape::Option(Box::new(Shape::Array(Box::new(Shape::U64), 3)));
    assert!(too_wide.validate_value(&Value::None).is_err());
}
