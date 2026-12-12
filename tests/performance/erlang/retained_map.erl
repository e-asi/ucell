%% Same existing-key updates and observations as celc-mir/tests/retained_map.rs.
-module(retained_map).
-export([main/0]).

main() ->
    [Arg] = init:get_plain_arguments(),
    T = list_to_integer(Arg),
    Sizes = {64, 256, 1024},
    lists:foreach(fun(J) ->
        N = element(1 + (J + T) rem 3, Sizes),
        lists:foreach(fun(R) ->
            sample(N, 2 * N, R),
            Updates = 16384,
            {Ns, Check} = sample(N, Updates, R),
            io:format("MAP_ROW ~B ~B ~B ~B ~B~n", [N, R, Updates, Check, Ns])
        end, [T rem 2, 1 - T rem 2])
    end, [0, 1, 2]).

sample(N, Count, Retained) ->
    M = maps:from_list([{K, K} || K <- lists:seq(0, N - 1)]),
    Start = os:perf_counter(nanosecond),
    {Final, Check} = updates(0, Count, N, Retained, M, 0),
    Ns = os:perf_counter(nanosecond) - Start,
    N = map_size(Final),
    Check = lists:sum([I + bool(I >= N) + I + N + 1 || I <- lists:seq(0, Count - 1)]),
    lists:foreach(fun(K) ->
        Want = if K >= Count -> K; true -> K + ((Count - 1 - K) div N) * N + N + 1 end,
        Want = maps:get(K, Final)
    end, lists:seq(0, N - 1)),
    {Ns, Check}.

bool(true) -> 1;
bool(false) -> 0.

updates(I, I, _, _, M, Acc) -> {M, Acc};
updates(I, End, N, Retained, M, Acc) ->
    K = I rem N, V = I + N + 1,
    {Old, Next} = case Retained of
        1 -> Changed = M#{K := V}, {maps:get(K, M), Changed};
        0 -> Before = maps:get(K, M), {Before, M#{K := V}}
    end,
    updates(I + 1, End, N, Retained, Next, Acc + Old + maps:get(K, Next)).
