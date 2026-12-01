use crate::Expr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WideInt { I128, U128 }

impl WideInt {
    pub fn from_name(name: &str) -> Option<Self> {
        match name { "i128" => Some(Self::I128), "u128" => Some(Self::U128), _ => None }
    }
    pub fn name(self) -> &'static str {
        match self { Self::I128 => "i128", Self::U128 => "u128" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WideValue { I128(i128), U128(u128) }

impl WideValue {
    pub fn kind(self) -> WideInt {
        match self { Self::I128(_) => WideInt::I128, Self::U128(_) => WideInt::U128 }
    }
}

impl std::fmt::Display for WideValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::I128(value) => value.fmt(formatter), Self::U128(value) => value.fmt(formatter) }
    }
}

fn magnitude(expr: &Expr) -> Option<(bool, u128)> {
    match expr {
        Expr::Integer(value) => Some((*value < 0, u128::from(value.unsigned_abs()))),
        Expr::UnsignedInteger(value) => Some((false, u128::from(*value))),
        Expr::WideInteger(value) => Some((false, *value)),
        Expr::Group(inner) => magnitude(inner),
        Expr::Unary { operator, operand } if operator == "-" => {
            let (negative, value) = magnitude(operand)?;
            Some((!negative && value != 0, value))
        }
        _ => None,
    }
}

pub fn is_literal(expr: &Expr) -> bool { magnitude(expr).is_some() }

pub fn inferred_kind(expr: &Expr) -> Option<WideInt> {
    let (negative, value) = magnitude(expr)?;
    if negative && value > 1 << 63 {
        Some(WideInt::I128)
    } else if !negative && value > u128::from(u64::MAX) {
        Some(WideInt::U128)
    } else {
        None
    }
}

pub fn literal(kind: WideInt, expr: &Expr) -> Option<WideValue> {
    let (negative, value) = magnitude(expr)?;
    match kind {
        WideInt::I128 if negative && value == 1 << 127 => Some(WideValue::I128(i128::MIN)),
        WideInt::I128 if negative => i128::try_from(value).ok().and_then(i128::checked_neg).map(WideValue::I128),
        WideInt::I128 => i128::try_from(value).ok().map(WideValue::I128),
        WideInt::U128 if !negative => Some(WideValue::U128(value)),
        WideInt::U128 => None,
    }
}
