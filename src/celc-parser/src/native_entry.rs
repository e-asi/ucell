//! Return types that the executable wrapper can convert to a process status.
//! Call after resolving type aliases. Ordinary functions and managed entry
//! points have their own return contracts.

use crate::{Item, Program, Type, narrow::NarrowInt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReturnTypeError {
    pub code: &'static str,
    pub message: &'static str,
}

pub fn validate_return(output: Option<&Type>) -> Result<(), ReturnTypeError> {
    let Some(output) = output else { return Ok(()) };
    let name = output.name.as_str();
    let error = match (name, output.arguments.len()) {
        ("bool" | "i64" | "u64" | "i128" | "u128", 0) | ("Option", 1) | ("Result", 2) => return Ok(()),
        (name, 0) if NarrowInt::from_name(name).is_some() => return Ok(()),
        ("f32" | "f64", 0) => ReturnTypeError {
            code: "MainFloatReturn",
            message: "native main cannot return a floating-point value; return an integer, bool, Option, Result or void",
        },
        ("atom", 0) => ReturnTypeError {
            code: "MainAtomReturn",
            message: "native main cannot return atom; return an integer, bool, Option, Result or void",
        },
        ("char", 0) => ReturnTypeError {
            code: "MainCharReturn",
            message: "native main cannot return char; return an integer, bool, Option, Result or void",
        },
        _ => ReturnTypeError {
            code: "MainAggregateReturn",
            message: "native main cannot return String or other aggregate values directly; return an integer, bool, Option, Result or void",
        },
    };
    Err(error)
}

pub fn validate_main_return(program: &Program) -> Result<(), ReturnTypeError> {
    let output = program.items.iter().find_map(|item| match item {
        Item::Function(function) if function.name == "main" => Some(function.output.as_ref()),
        _ => None,
    }).flatten();
    validate_return(output)
}
