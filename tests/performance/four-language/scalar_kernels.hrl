%% A named tail-recursive loop for each operation, avoiding per-item fun dispatch.
-define(ENTRY(Name), Name(N, Seed) -> Name(0, N, Seed, Seed band 65535, 0)).
-define(SCALAR(Name, Expression),
    Name(N, N, _, _, Total) -> Total;
    Name(I, N, Seed, Previous, Total) ->
        X = (Previous * 5 + 1) band 65535,
        _Y = ((I + Seed) band 63) + 1,
        Name(I + 1, N, Seed, X, Total + (Expression))).

?ENTRY(op_int_add).
?SCALAR(op_int_add, X + _Y).
?ENTRY(op_int_sub).
?SCALAR(op_int_sub, (X bor 65536) - _Y).
?ENTRY(op_int_mul).
?SCALAR(op_int_mul, X * _Y).
?ENTRY(op_int_div).
?SCALAR(op_int_div, X div _Y).
?ENTRY(op_int_rem).
?SCALAR(op_int_rem, X rem _Y).
?ENTRY(op_bit_and).
?SCALAR(op_bit_and, X band _Y).
?ENTRY(op_bit_or).
?SCALAR(op_bit_or, X bor _Y).
?ENTRY(op_bit_xor).
?SCALAR(op_bit_xor, X bxor _Y).
?ENTRY(op_bit_not).
?SCALAR(op_bit_not, (bnot X) band 65535).
?ENTRY(op_shift_left).
?SCALAR(op_shift_left, X bsl (_Y band 7)).
?ENTRY(op_shift_right).
?SCALAR(op_shift_right, X bsr (_Y band 7)).
?ENTRY(op_compare_eq).
?SCALAR(op_compare_eq, case (X band 63) =:= _Y of true -> 1; false -> 0 end).
?ENTRY(op_compare_ne).
?SCALAR(op_compare_ne, case (X band 63) =/= _Y of true -> 1; false -> 0 end).
?ENTRY(op_compare_lt).
?SCALAR(op_compare_lt, case (X band 63) < _Y of true -> 1; false -> 0 end).
?ENTRY(op_compare_le).
?SCALAR(op_compare_le, case (X band 63) =< _Y of true -> 1; false -> 0 end).
?ENTRY(op_compare_gt).
?SCALAR(op_compare_gt, case (X band 63) > _Y of true -> 1; false -> 0 end).
?ENTRY(op_compare_ge).
?SCALAR(op_compare_ge, case (X band 63) >= _Y of true -> 1; false -> 0 end).
?ENTRY(op_logic_and).
?SCALAR(op_logic_and, case (X band 1) =:= 0 andalso (_Y band 2) =/= 0 of true -> 1; false -> 0 end).
?ENTRY(op_logic_or).
?SCALAR(op_logic_or, case (X band 1) =:= 0 orelse (_Y band 2) =/= 0 of true -> 1; false -> 0 end).
?ENTRY(op_logic_not).
?SCALAR(op_logic_not, case not ((X band 1) =:= 0) of true -> 1; false -> 0 end).
?ENTRY(branch_if_predictable).
?SCALAR(branch_if_predictable, case (X band 255) =/= 0 of true -> X + _Y; false -> X bxor _Y end).
?ENTRY(branch_if_alternating).
?SCALAR(branch_if_alternating, case (I band 1) =:= 0 of true -> X + _Y; false -> X bxor _Y end).
?ENTRY(branch_if_mixed).
?SCALAR(branch_if_mixed, case (X band 32768) =:= 0 of true -> X + _Y; false -> X bxor _Y end).
?ENTRY(branch_case_literal).
?SCALAR(branch_case_literal, case X bsr 14 of 0 -> X + _Y; 1 -> X bxor _Y; 2 -> X bor _Y; _ -> X band _Y end).
?ENTRY(branch_case_guard).
?SCALAR(branch_case_guard, case X of Value when (Value band 63) < _Y -> Value + _Y; _ -> X bxor _Y end).
?ENTRY(branch_if_chain).
?SCALAR(branch_if_chain, if X < 16384 -> X + _Y; X < 32768 -> X bxor _Y; X < 49152 -> X bor _Y; true -> X band _Y end).
?ENTRY(branch_match_option).
?SCALAR(branch_match_option, case case X band 1 of 0 -> {some, X}; _ -> none end of {some, Value} -> Value + _Y; none -> _Y end).
scalar_clause(0, X, _Y) -> X + _Y;
scalar_clause(1, X, _Y) -> X bxor _Y;
scalar_clause(2, X, _Y) -> X bor _Y;
scalar_clause(_, X, _Y) -> X band _Y.
?ENTRY(branch_multi_clause).
?SCALAR(branch_multi_clause, scalar_clause(X bsr 14, X, _Y)).

-define(FLOAT_ENTRY(Name), Name(N, Seed) -> Name(0, N, Seed, 0.0, 0)).
-define(FLOAT_LOOP(Name, Predicate),
    Name(N, N, _, _, Total) -> Total;
    Name(I, N, Seed, Previous, Total) ->
        X = case Previous + 0.25 of 8.0 -> 0.0; Next -> Next end,
        _Y = case (I + Seed) band 1 of 0 -> 0.5; _ -> 2.0 end,
        Hits = case Predicate of true -> 1; false -> 0 end,
        Name(I + 1, N, Seed, X, Total + Hits)).

?FLOAT_ENTRY(op_float_add).
?FLOAT_LOOP(op_float_add, (X + _Y) > 2.5).
?FLOAT_ENTRY(op_float_sub).
?FLOAT_LOOP(op_float_sub, (X - _Y) > 2.5).
?FLOAT_ENTRY(op_float_mul).
?FLOAT_LOOP(op_float_mul, (X * _Y) > 2.5).
?FLOAT_ENTRY(op_float_div).
?FLOAT_LOOP(op_float_div, (X / _Y) > 2.5).
?FLOAT_ENTRY(op_float_neg).
?FLOAT_LOOP(op_float_neg, (-X) > -2.5).
?FLOAT_ENTRY(op_float_compare).
?FLOAT_LOOP(op_float_compare, (X) > _Y).

scalar_kernel("op_int_add") -> fun op_int_add/2;
scalar_kernel("op_int_sub") -> fun op_int_sub/2;
scalar_kernel("op_int_mul") -> fun op_int_mul/2;
scalar_kernel("op_int_div") -> fun op_int_div/2;
scalar_kernel("op_int_rem") -> fun op_int_rem/2;
scalar_kernel("op_bit_and") -> fun op_bit_and/2;
scalar_kernel("op_bit_or") -> fun op_bit_or/2;
scalar_kernel("op_bit_xor") -> fun op_bit_xor/2;
scalar_kernel("op_bit_not") -> fun op_bit_not/2;
scalar_kernel("op_shift_left") -> fun op_shift_left/2;
scalar_kernel("op_shift_right") -> fun op_shift_right/2;
scalar_kernel("op_compare_eq") -> fun op_compare_eq/2;
scalar_kernel("op_compare_ne") -> fun op_compare_ne/2;
scalar_kernel("op_compare_lt") -> fun op_compare_lt/2;
scalar_kernel("op_compare_le") -> fun op_compare_le/2;
scalar_kernel("op_compare_gt") -> fun op_compare_gt/2;
scalar_kernel("op_compare_ge") -> fun op_compare_ge/2;
scalar_kernel("op_logic_and") -> fun op_logic_and/2;
scalar_kernel("op_logic_or") -> fun op_logic_or/2;
scalar_kernel("op_logic_not") -> fun op_logic_not/2;
scalar_kernel("branch_if_predictable") -> fun branch_if_predictable/2;
scalar_kernel("branch_if_alternating") -> fun branch_if_alternating/2;
scalar_kernel("branch_if_mixed") -> fun branch_if_mixed/2;
scalar_kernel("branch_case_literal") -> fun branch_case_literal/2;
scalar_kernel("branch_case_guard") -> fun branch_case_guard/2;
scalar_kernel("branch_if_chain") -> fun branch_if_chain/2;
scalar_kernel("branch_match_option") -> fun branch_match_option/2;
scalar_kernel("branch_multi_clause") -> fun branch_multi_clause/2;
scalar_kernel("op_float_add") -> fun op_float_add/2;
scalar_kernel("op_float_sub") -> fun op_float_sub/2;
scalar_kernel("op_float_mul") -> fun op_float_mul/2;
scalar_kernel("op_float_div") -> fun op_float_div/2;
scalar_kernel("op_float_neg") -> fun op_float_neg/2;
scalar_kernel("op_float_compare") -> fun op_float_compare/2;
scalar_kernel(Name) -> error({unknown_kernel, Name}).
