'use strict';

const sizes = [1024, 8192, 32768];
function scalar(name, group, operation) {
    return { name, group, sizes, unit: 'iterations', oracle(n, seed) {
        let state = seed & 65535;
        let total = 0;
        for (let i = 0; i < n; i++) {
            state = (state * 5 + 1) & 65535;
            total += operation(state, ((i + seed) & 63) + 1, i);
        }
        return total;
    } };
}

function floating(name, predicate) {
    return { name, group: 'operators', sizes, unit: 'iterations', oracle(n, seed) {
        let x = 0;
        let hits = 0;
        for (let i = 0; i < n; i++) {
            x = (x + 0.25) % 8;
            hits += Number(predicate(x, (i + seed) & 1 ? 2 : 0.5));
        }
        return hits;
    } };
}

module.exports = [
    scalar('op_int_add', 'operators', (x, y, i) => x + y),
    scalar('op_int_sub', 'operators', (x, y, i) => (x | 65536) - y),
    scalar('op_int_mul', 'operators', (x, y, i) => x * y),
    scalar('op_int_div', 'operators', (x, y, i) => Math.floor(x / y)),
    scalar('op_int_rem', 'operators', (x, y, i) => x % y),
    scalar('op_bit_and', 'operators', (x, y, i) => x & y),
    scalar('op_bit_or', 'operators', (x, y, i) => x | y),
    scalar('op_bit_xor', 'operators', (x, y, i) => x ^ y),
    scalar('op_bit_not', 'operators', (x, y, i) => ~x & 65535),
    scalar('op_shift_left', 'operators', (x, y, i) => x << (y & 7)),
    scalar('op_shift_right', 'operators', (x, y, i) => x >>> (y & 7)),
    scalar('op_compare_eq', 'operators', (x, y, i) => Number((x & 63) === y)),
    scalar('op_compare_ne', 'operators', (x, y, i) => Number((x & 63) !== y)),
    scalar('op_compare_lt', 'operators', (x, y, i) => Number((x & 63) < y)),
    scalar('op_compare_le', 'operators', (x, y, i) => Number((x & 63) <= y)),
    scalar('op_compare_gt', 'operators', (x, y, i) => Number((x & 63) > y)),
    scalar('op_compare_ge', 'operators', (x, y, i) => Number((x & 63) >= y)),
    scalar('op_logic_and', 'operators', (x, y, i) => Number((x & 1) === 0 && (y & 2) !== 0)),
    scalar('op_logic_or', 'operators', (x, y, i) => Number((x & 1) === 0 || (y & 2) !== 0)),
    scalar('op_logic_not', 'operators', (x, y, i) => Number(!((x & 1) === 0))),
    scalar('branch_if_predictable', 'branches', (x, y, i) => (x & 255) !== 0 ? x + y : x ^ y),
    scalar('branch_if_alternating', 'branches', (x, y, i) => (i & 1) === 0 ? x + y : x ^ y),
    scalar('branch_if_mixed', 'branches', (x, y, i) => (x & 32768) === 0 ? x + y : x ^ y),
    scalar('branch_case_literal', 'branches', (x, y, i) => x >> 14 === 0 ? x + y : x >> 14 === 1 ? x ^ y : x >> 14 === 2 ? x | y : x & y),
    scalar('branch_case_guard', 'branches', (x, y, i) => (x & 63) < y ? x + y : x ^ y),
    scalar('branch_if_chain', 'branches', (x, y, i) => x < 16384 ? x + y : x < 32768 ? x ^ y : x < 49152 ? x | y : x & y),
    scalar('branch_match_option', 'branches', (x, y, i) => (x & 1) === 0 ? x + y : y),
    scalar('branch_multi_clause', 'branches', (x, y, i) => x >> 14 === 0 ? x + y : x >> 14 === 1 ? x ^ y : x >> 14 === 2 ? x | y : x & y),
    floating('op_float_add', (x, y) => (x + y) > 2.5),
    floating('op_float_sub', (x, y) => (x - y) > 2.5),
    floating('op_float_mul', (x, y) => (x * y) > 2.5),
    floating('op_float_div', (x, y) => (x / y) > 2.5),
    floating('op_float_neg', (x, y) => (-x) > -2.5),
    floating('op_float_compare', (x, y) => (x) > y),
];
