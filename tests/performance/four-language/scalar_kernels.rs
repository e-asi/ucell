// Specialize each operation in its own loop, as the Cel kernels do.
macro_rules! scalar {
    ($name:ident, |$x:ident, $y:ident, $i:ident| $value:expr) => {
        #[allow(unused_variables)]
        pub fn $name(n: u64, seed: u64) -> u64 {
            let mut state = seed & 65535;
            let mut total = 0;
            for $i in 0..n {
                state = (state * 5 + 1) & 65535;
                let $x = state;
                let $y = (($i + seed) & 63) + 1;
                total += $value;
            }
            total
        }
    };
}

scalar!(op_int_add, |x, y, i| x + y);
scalar!(op_int_sub, |x, y, i| (x | 65536) - y);
scalar!(op_int_mul, |x, y, i| x * y);
scalar!(op_int_div, |x, y, i| x / y);
scalar!(op_int_rem, |x, y, i| x % y);
scalar!(op_bit_and, |x, y, i| x & y);
scalar!(op_bit_or, |x, y, i| x | y);
scalar!(op_bit_xor, |x, y, i| x ^ y);
scalar!(op_bit_not, |x, y, i| !x & 65535);
scalar!(op_shift_left, |x, y, i| x << (y & 7));
scalar!(op_shift_right, |x, y, i| x >> (y & 7));
scalar!(op_compare_eq, |x, y, i| u64::from((x & 63) == y));
scalar!(op_compare_ne, |x, y, i| u64::from((x & 63) != y));
scalar!(op_compare_lt, |x, y, i| u64::from((x & 63) < y));
scalar!(op_compare_le, |x, y, i| u64::from((x & 63) <= y));
scalar!(op_compare_gt, |x, y, i| u64::from((x & 63) > y));
scalar!(op_compare_ge, |x, y, i| u64::from((x & 63) >= y));
scalar!(op_logic_and, |x, y, i| u64::from((x & 1) == 0 && (y & 2) != 0));
scalar!(op_logic_or, |x, y, i| u64::from((x & 1) == 0 || (y & 2) != 0));
scalar!(op_logic_not, |x, y, i| u64::from(!((x & 1) == 0)));
scalar!(branch_if_predictable, |x, y, i| if (x & 255) != 0 { x + y } else { x ^ y });
scalar!(branch_if_alternating, |x, y, i| if (i & 1) == 0 { x + y } else { x ^ y });
scalar!(branch_if_mixed, |x, y, i| if (x & 32768) == 0 { x + y } else { x ^ y });
scalar!(branch_case_literal, |x, y, i| match x >> 14 { 0 => x + y, 1 => x ^ y, 2 => x | y, _ => x & y });
scalar!(branch_case_guard, |x, y, i| match x { value if (value & 63) < y => value + y, _ => x ^ y });
scalar!(branch_if_chain, |x, y, i| if x < 16384 { x + y } else if x < 32768 { x ^ y } else if x < 49152 { x | y } else { x & y });
scalar!(branch_match_option, |x, y, i| { let entry = (x & 1 == 0).then_some(x); match entry { Some(value) => value + y, None => y } });
scalar!(branch_multi_clause, |x, y, i| match x >> 14 { 0 => x + y, 1 => x ^ y, 2 => x | y, _ => x & y });

macro_rules! float_kernel {
    ($name:ident, |$x:ident, $y:ident| $predicate:expr) => {
        #[allow(unused_variables)]
        pub fn $name(n: u64, seed: u64) -> u64 {
            let mut $x = 0.0f64;
            let mut total = 0;
            for i in 0..n {
                $x += 0.25;
                if $x == 8.0 {
                    $x = 0.0;
                }
                let $y = if (i + seed) & 1 == 0 { 0.5f64 } else { 2.0 };
                total += u64::from($predicate);
            }
            total
        }
    };
}

float_kernel!(op_float_add, |x, y| (x + y) > 2.5);
float_kernel!(op_float_sub, |x, y| (x - y) > 2.5);
float_kernel!(op_float_mul, |x, y| (x * y) > 2.5);
float_kernel!(op_float_div, |x, y| (x / y) > 2.5);
float_kernel!(op_float_neg, |x, y| (-x) > -2.5);
float_kernel!(op_float_compare, |x, y| (x) > y);

pub fn kernel(name: &str) -> Option<fn(u64, u64) -> u64> {
    Some(match name {
        "op_int_add" => op_int_add,
        "op_int_sub" => op_int_sub,
        "op_int_mul" => op_int_mul,
        "op_int_div" => op_int_div,
        "op_int_rem" => op_int_rem,
        "op_bit_and" => op_bit_and,
        "op_bit_or" => op_bit_or,
        "op_bit_xor" => op_bit_xor,
        "op_bit_not" => op_bit_not,
        "op_shift_left" => op_shift_left,
        "op_shift_right" => op_shift_right,
        "op_compare_eq" => op_compare_eq,
        "op_compare_ne" => op_compare_ne,
        "op_compare_lt" => op_compare_lt,
        "op_compare_le" => op_compare_le,
        "op_compare_gt" => op_compare_gt,
        "op_compare_ge" => op_compare_ge,
        "op_logic_and" => op_logic_and,
        "op_logic_or" => op_logic_or,
        "op_logic_not" => op_logic_not,
        "branch_if_predictable" => branch_if_predictable,
        "branch_if_alternating" => branch_if_alternating,
        "branch_if_mixed" => branch_if_mixed,
        "branch_case_literal" => branch_case_literal,
        "branch_case_guard" => branch_case_guard,
        "branch_if_chain" => branch_if_chain,
        "branch_match_option" => branch_match_option,
        "branch_multi_clause" => branch_multi_clause,
        "op_float_add" => op_float_add,
        "op_float_sub" => op_float_sub,
        "op_float_mul" => op_float_mul,
        "op_float_div" => op_float_div,
        "op_float_neg" => op_float_neg,
        "op_float_compare" => op_float_compare,
        _ => return None,
    })
}
