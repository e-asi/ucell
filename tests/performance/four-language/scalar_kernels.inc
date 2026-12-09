// The template keeps the operation out of the runtime dispatch loop.
template<class Operation>
static Word scalar(Word n, Word seed, Operation operation) {
    Word x = seed & 65535, total = 0;
    for (Word i = 0; i < n; ++i) {
        x = (x * 5 + 1) & 65535;
        const Word y = ((i + seed) & 63) + 1;
        total += operation(x, y, i);
    }
    return total;
}
#define SCALAR(name, ...) \
    static Word name(Word n, Word seed) { \
        return scalar(n, seed, [](Word x, Word y, Word i) -> Word { return __VA_ARGS__; }); \
    }

SCALAR(op_int_add, x + y)
SCALAR(op_int_sub, (x | 65536) - y)
SCALAR(op_int_mul, x * y)
SCALAR(op_int_div, x / y)
SCALAR(op_int_rem, x % y)
SCALAR(op_bit_and, x & y)
SCALAR(op_bit_or, x | y)
SCALAR(op_bit_xor, x ^ y)
SCALAR(op_bit_not, ~x & 65535)
SCALAR(op_shift_left, x << (y & 7))
SCALAR(op_shift_right, x >> (y & 7))
SCALAR(op_compare_eq, (x & 63) == y)
SCALAR(op_compare_ne, (x & 63) != y)
SCALAR(op_compare_lt, (x & 63) < y)
SCALAR(op_compare_le, (x & 63) <= y)
SCALAR(op_compare_gt, (x & 63) > y)
SCALAR(op_compare_ge, (x & 63) >= y)
SCALAR(op_logic_and, (x & 1) == 0 && (y & 2) != 0)
SCALAR(op_logic_or, (x & 1) == 0 || (y & 2) != 0)
SCALAR(op_logic_not, !((x & 1) == 0))
SCALAR(branch_if_predictable, ((x & 255) != 0) ? x + y : x ^ y)
SCALAR(branch_if_alternating, ((i & 1) == 0) ? x + y : x ^ y)
SCALAR(branch_if_mixed, ((x & 32768) == 0) ? x + y : x ^ y)
static Word case_literal(Word x, Word y) {
    switch (x >> 14) {
        case 0: return x + y;
        case 1: return x ^ y;
        case 2: return x | y;
        default: return x & y;
    }
}
SCALAR(branch_case_literal, case_literal(x, y))
SCALAR(branch_case_guard, (x & 63) < y ? x + y : x ^ y)
SCALAR(branch_if_chain, x < 16384 ? x + y : x < 32768 ? x ^ y : x < 49152 ? x | y : x & y)
static Word match_option(Word x, Word y) {
    const auto entry = (x & 1) == 0 ? std::optional<Word>(x) : std::nullopt;
    return entry ? *entry + y : y;
}
SCALAR(branch_match_option, match_option(x, y))
SCALAR(branch_multi_clause, case_literal(x, y))

template<class Predicate>
static Word floating_scalar(Word n, Word seed, Predicate predicate) {
    double x = 0.0;
    Word total = 0;
    for (Word i = 0; i < n; ++i) {
        x += 0.25;
        if (x == 8.0) x = 0.0;
        const double y = (i + seed) & 1 ? 2.0 : 0.5;
        total += predicate(x, y);
    }
    return total;
}
#define FLOAT_KERNEL(name, condition) \
    static Word name(Word n, Word seed) { \
        return floating_scalar(n, seed, [](double x, double y) { return condition; }); \
    }

FLOAT_KERNEL(op_float_add, (x + y) > 2.5)
FLOAT_KERNEL(op_float_sub, (x - y) > 2.5)
FLOAT_KERNEL(op_float_mul, (x * y) > 2.5)
FLOAT_KERNEL(op_float_div, (x / y) > 2.5)
FLOAT_KERNEL(op_float_neg, (-x) > -2.5)
FLOAT_KERNEL(op_float_compare, (x) > y)
#undef SCALAR
#undef FLOAT_KERNEL

#define SCALAR_KERNELS(X) \
    X(op_int_add) X(op_int_sub) X(op_int_mul) X(op_int_div) \
    X(op_int_rem) X(op_bit_and) X(op_bit_or) X(op_bit_xor) \
    X(op_bit_not) X(op_shift_left) X(op_shift_right) X(op_compare_eq) \
    X(op_compare_ne) X(op_compare_lt) X(op_compare_le) X(op_compare_gt) \
    X(op_compare_ge) X(op_logic_and) X(op_logic_or) X(op_logic_not) \
    X(branch_if_predictable) X(branch_if_alternating) X(branch_if_mixed) X(branch_case_literal) \
    X(branch_case_guard) X(branch_if_chain) X(branch_match_option) X(branch_multi_clause) \
    X(op_float_add) X(op_float_sub) X(op_float_mul) X(op_float_div) \
    X(op_float_neg) X(op_float_compare)
