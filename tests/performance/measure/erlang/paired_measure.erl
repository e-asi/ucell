-module(paired_measure).
-export([main/0, write_stats/3]).

main() ->
    [Case, Repetitions, SizeArg] = init:get_plain_arguments(),
    Count = list_to_integer(Repetitions),
    Size = list_to_integer(SizeArg),
    true = Count > 0 andalso Size > 0,
    {Job, Cleanup} = prepare(Case, Size),
    try
        lists:foreach(fun(_) -> Job() end, lists:seq(1, 4)),
        Start = erlang:monotonic_time(nanosecond),
        Samples = [element(1, utTc:tc(Job)) || _ <- lists:seq(1, Count)],
        Wall = erlang:monotonic_time(nanosecond) - Start,
        write_stats(none, Samples, Wall)
    after
        Cleanup()
    end,
    halt(0).

write_stats(Operation, Samples, Wall) ->
    Count = length(Samples),
    Sorted = list_to_tuple(lists:sort(Samples)),
    Sum = lists:sum(Samples),
    P = fun(Rank) -> element((Count * Rank + 99) div 100, Sorted) end,
    Rate = case Wall > 0 of true -> Count * 1000000000 div Wall; false -> null end,
    Prefix = case Operation of none -> ""; _ -> io_lib:format("\"operation\":\"~s\",", [atom_to_list(Operation)]) end,
    io:format("{~s\"count\":~B,\"wall_ns\":~B,\"min_ns\":~B,\"max_ns\":~B,\"sum_ns\":~B,"
              "\"avg_ns\":~B,\"p50_ns\":~B,\"p90_ns\":~B,\"p95_ns\":~B,\"p99_ns\":~B,\"ops_per_second\":~p}~n",
              [Prefix, Count, Wall, element(1, Sorted), element(Count, Sorted), Sum, Sum div Count,
               P(50), P(90), P(95), P(99), Rate]).

prepare("vector", Size) -> {fun() -> vector_cycle(Size) end, fun noop/0};
prepare("map", Size) -> {fun() -> map_cycle(Size) end, fun noop/0};
prepare("queue", Size) -> {fun() -> queue_cycle(Size) end, fun noop/0};
prepare("set", Size) -> {fun() -> set_cycle(Size) end, fun noop/0};
prepare("table", Size) ->
    Table = ets:new(paired_table, [set]),
    {fun() -> table_cycle(Table, Size) end, fun() -> ets:delete(Table) end};
prepare("atomic", Size) ->
    Counter = atomics:new(1, [{signed, false}]),
    {fun() -> each(Size, fun(_) -> atomics:add(Counter, 1, 1) end), Size end, fun noop/0};
prepare("glock", Size) ->
    ok = ensure_lock_loaded(),
    {fun() -> each(Size, fun lock_once/1), Size end, fun noop/0};
prepare("glock_batch", Size) ->
    ok = ensure_lock_loaded(),
    {fun() -> each(Size, fun lock_batch/1), Size end, fun noop/0}.

noop() -> ok.

ensure_lock_loaded() ->
    case code:ensure_loaded(eNifLock) of
        {module, eNifLock} -> ok;
        {error, Reason} -> error({eNifLock_load_failed, Reason})
    end.

each(Size, Job) -> each(0, Size, Job).
each(Size, Size, _Job) -> ok;
each(I, Size, Job) -> Job(I), each(I + 1, Size, Job).

vector_cycle(Size) ->
    Vector = array:from_list(lists:seq(0, Size - 1)),
    lists:foldl(fun(I, Acc) -> Acc + array:get(I, Vector) end, 0, lists:seq(0, Size - 1)).

map_cycle(Size) ->
    Keys = lists:seq(0, Size - 1),
    Map = lists:foldl(fun(I, Acc) -> maps:put(I, I, Acc) end, #{}, Keys),
    {Final, Sum} = lists:foldl(fun(I, {Acc, Total}) ->
        {maps:remove(I, maps:put(I, I + 1, Acc)), Total + maps:get(I, Acc)}
    end, {Map, 0}, Keys),
    0 = map_size(Final),
    Sum.

queue_cycle(Size) ->
    Queue = lists:foldl(fun queue:in/2, queue:new(), lists:seq(0, Size - 1)),
    drain_queue(Queue, 0).

drain_queue(Queue, Sum) ->
    case queue:out(Queue) of
        {{value, I}, Next} -> drain_queue(Next, Sum + I);
        {empty, _} -> Sum
    end.

set_cycle(Size) ->
    Keys = lists:seq(0, Size - 1),
    Set = lists:foldl(fun sets:add_element/2, sets:new([{version, 2}]), Keys),
    Empty = lists:foldl(fun(I, Acc) -> true = sets:is_element(I, Acc), sets:del_element(I, Acc) end, Set, Keys),
    0 = sets:size(Empty),
    Size.

table_cycle(Table, Size) ->
    each(Size, fun(I) ->
        Key = <<I:64>>,
        true = ets:insert(Table, {Key, Key}),
        [{Key, Key}] = ets:lookup(Table, Key),
        true = ets:insert(Table, {Key, <<(I + 1):64>>}),
        true = ets:delete(Table, Key)
    end),
    Size.

lock_once(I) ->
    Key = <<I:64>>,
    true = eGLock:tryLock(Key, 0),
    true = eGLock:releaseLock(Key).

lock_batch(I) ->
    Key = <<I:64>>,
    Keys = [Key, <<(I + 1):64>>, Key],
    true = eGLock:tryLock(Keys, 0),
    true = eGLock:releaseLock(Keys).
