use crate::Expr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatKind {
    F32,
    F64,
}

impl FloatKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "f32" => Some(Self::F32),
            "f64" => Some(Self::F64),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self { Self::F32 => "f32", Self::F64 => "f64" }
    }

    pub fn bits(self) -> u32 {
        match self { Self::F32 => 32, Self::F64 => 64 }
    }

    /// Parse at the destination precision to avoid rounding twice.
    pub fn parse_literal(self, text: &str) -> Option<FloatValue> {
        match self {
            Self::F32 => text.parse::<f32>().ok().filter(|value| value.is_finite())
                .map(|value| FloatValue::F32(value.to_bits())),
            Self::F64 => text.parse::<f64>().ok().filter(|value| value.is_finite())
                .map(|value| FloatValue::F64(value.to_bits())),
        }
    }
}

/// The raw bits preserve float width and allow exact data/ABI round trips.
/// Language comparisons use the numeric operators for the appropriate width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatValue {
    F32(u32),
    F64(u64),
}

impl FloatValue {
    pub fn kind(self) -> FloatKind {
        match self { Self::F32(_) => FloatKind::F32, Self::F64(_) => FloatKind::F64 }
    }

    pub fn negated(self) -> Self {
        match self {
            Self::F32(bits) => Self::F32(bits ^ (1 << 31)),
            Self::F64(bits) => Self::F64(bits ^ (1 << 63)),
        }
    }

    pub fn equal(self, other: Self) -> bool {
        match (self, other) {
            (Self::F32(a), Self::F32(b)) => f32::from_bits(a) == f32::from_bits(b),
            (Self::F64(a), Self::F64(b)) => f64::from_bits(a) == f64::from_bits(b),
            _ => false,
        }
    }

    pub fn is_finite(self) -> bool {
        match self { Self::F32(bits) => f32::from_bits(bits).is_finite(), Self::F64(bits) => f64::from_bits(bits).is_finite() }
    }
}

impl std::fmt::Display for FloatValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::F32(bits) => write!(formatter, "{:?}", f32::from_bits(*bits)),
            Self::F64(bits) => write!(formatter, "{:?}", f64::from_bits(*bits)),
        }
    }
}

pub fn literal_value(kind: FloatKind, expr: &Expr) -> Option<FloatValue> {
    match expr {
        Expr::Float(text) => kind.parse_literal(text),
        Expr::Group(inner) => literal_value(kind, inner),
        Expr::Unary { operator, operand } if operator == "-" => literal_value(kind, operand).map(FloatValue::negated),
        _ => None,
    }
}

pub fn is_literal_expression(expr: &Expr) -> bool {
    match expr {
        Expr::Float(_) => true,
        Expr::Group(inner) => is_literal_expression(inner),
        Expr::Unary { operator, operand } if operator == "-" => is_literal_expression(operand),
        Expr::Binary { operator, left, right } if matches!(operator.as_str(), "+" | "-" | "*" | "/" | "%") =>
            is_literal_expression(left) && is_literal_expression(right),
        _ => false,
    }
}
