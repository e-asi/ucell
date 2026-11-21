-module(collection_compare).
-export([main/0]).

-define(REPETITIONS, 2000).

comprehend(Input) ->
    [X * 3 + 1 || X <- Input, X rem 2 =:= 0].

manual_for(Input) ->
    lists:reverse(collect(Input, [])).

collect([X | Tail], Acc) when X rem 2 =:= 0 ->
    collect(Tail, [X * 3 + 1 | Acc]);
collect([_ | Tail], Acc) ->
    collect(Tail, Acc);
collect([], Acc) ->
    Acc.

fold(Input) ->
    fold(Input, 0).

fold([X | Tail], Sum) when X rem 2 =:= 0 ->
    fold(Tail, Sum + X * 3 + 1);
fold([_ | Tail], Sum) ->
    fold(Tail, Sum);
fold([], Sum) ->
    Sum.

repeat(0, _, _) ->
    ok;
repeat(N, Function, Input) ->
    Function(Input),
    repeat(N - 1, Function, Input).

sample(Function, Input, Expected) ->
    erlang:garbage_collect(),
    Start = os:perf_counter(nanosecond),
    ok = repeat(?REPETITIONS, Function, Input),
    Elapsed = os:perf_counter(nanosecond) - Start,
    Expected = Function(Input),
    Elapsed / ?REPETITIONS.

measure(Name, Function, Count, Input, Expected) ->
    sample(Function, Input, Expected),
    Samples = lists:sort([sample(Function, Input, Expected) || _ <- lists:seq(1, 7)]),
    Median = lists:nth(4, Samples),
    io:format("~s,~B,~.2f,~.2f,~.2f,~.2f~n",
              [Name, Count, Median, Median / Count, hd(Samples), lists:last(Samples)]).

benchmark(Count) ->
    Input = lists:seq(0, Count - 1),
    Expected = [6 * K + 1 || K <- lists:seq(0, Count div 2 - 1)],
    measure("comprehend", fun comprehend/1, Count, Input, Expected),
    measure("manual_for", fun manual_for/1, Count, Input, Expected),
    measure("fold", fun fold/1, Count, Input, lists:sum(Expected)).

main() ->
    io:format("case,units,median_ns,ns_per_unit,min_ns,max_ns~n"),
    lists:foreach(fun benchmark/1, [512, 2048, 8192]).
