//! Fixed-width integer operators shared by constant evaluation and execution.

pub fn complement(value: u128, width: u32) -> u128 {
    !value & (u128::MAX >> (128 - width))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bitwise {
    And,
    Xor,
    Or,
    Left,
    Right,
}

impl Bitwise {
    pub fn from_operator(operator: &str) -> Option<Self> {
        Some(match operator {
            "band" => Self::And,
            "bxor" => Self::Xor,
            "bor" => Self::Or,
            "bsl" => Self::Left,
            "bsr" => Self::Right,
            _ => return None,
        })
    }

    pub fn is_shift(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// Returns the low `width` bits. A negative or oversized shift count
    /// appears as an unsigned value greater than or equal to `width`.
    pub fn eval(self, left: u128, right: u128, width: u32, signed: bool) -> Option<u128> {
        debug_assert!((8..=128).contains(&width));
        if self.is_shift() && right >= u128::from(width) {
            return None;
        }
        let value = match self {
            Self::And => left & right,
            Self::Xor => left ^ right,
            Self::Or => left | right,
            Self::Left => left << right as u32,
            Self::Right if signed => (Self::sign_extend(left, width) >> right as u32) as u128,
            Self::Right => left >> right as u32,
        };
        Some(value & (u128::MAX >> (128 - width)))
    }

    pub fn sign_extend(value: u128, width: u32) -> i128 {
        let shift = 128 - width;
        ((value << shift) as i128) >> shift
    }
}
