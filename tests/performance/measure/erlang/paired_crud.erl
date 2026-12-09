-module(paired_crud).
-export([main/0]).
-record(bench_record, {id, value, generation = 0}).

main() ->
    [Kind, Repetitions, Size] = init:get_plain_arguments(),
    Count = list_to_integer(Repetitions),
    N = list_to_integer(Size),
    true = Count > 0 andalso N > 0,
    Job = workload(Kind),
    lists:foreach(fun(_) -> Job(N) end, lists:seq(1, 4)),
    Batches = [Job(N) || _ <- lists:seq(1, Count)],
    lists:foreach(fun(Operation) ->
        Samples = [maps:get(Operation, Batch) || Batch <- Batches, maps:is_key(Operation, Batch)],
        case Samples of
            [] -> ok;
            _ -> paired_measure:write_stats(Operation, Samples, lists:sum(Samples))
        end
    end, [insert, read, update, traverse, delete]),
    halt(0).

workload("vector") -> fun vector/1;
workload("struct") -> fun record_vector/1;
workload("list") -> fun keyed_list/1;
workload("map") -> fun hash_map/1;
workload("set") -> fun(N) -> set(N, sets) end;
workload("ordset") -> fun(N) -> set(N, ordsets) end;
workload("queue") -> fun fifo/1;
workload("stack") -> fun lifo/1;
workload("table") -> fun(N) -> table(N, set) end;
workload("ordered_table") -> fun(N) -> table(N, ordered_set) end;
workload("atomic") -> fun atomic/1;
workload("process_dict") -> fun process_dict/1.

expected(N) -> N * (N + 1) div 2.

all(I, Limit, _Step) when I > Limit -> ok;
all(I, Limit, Step) -> Step(I), all(I + 1, Limit, Step).

full(I, R, U, T, D) -> #{insert => I, read => R, update => U, traverse => T, delete => D}.

vector(N) ->
    Expected = expected(N),
    ExpectedUpdated = Expected + N,
    Ids = lists:seq(1, N),
    Empty = array:new([{default, 0}]),
    {I, Filled} = timed(fun() -> lists:foldl(fun(K, A) -> array:set(K - 1, K, A) end, Empty, Ids) end),
    {R, Expected} = timed(fun() -> lists:foldl(fun(K, Sum) -> Sum + array:get(K - 1, Filled) end, 0, Ids) end),
    {U, Updated} = timed(fun() -> lists:foldl(fun(K, A) -> array:set(K - 1, K + 1, A) end, Filled, Ids) end),
    {T, ExpectedUpdated} = timed(fun() -> array:foldl(fun(_, V, Sum) -> Sum + V end, 0, Updated) end),
    Reverse = lists:reverse(Ids),
    {D, Final} = timed(fun() -> lists:foldl(fun(K, A) -> array:resize(K - 1, A) end, Updated, Reverse) end),
    0 = array:size(Final),
    full(I, R, U, T, D).

record_digest(#bench_record{id = Id, value = Value, generation = Generation}) ->
    Id + 3 * Value + 11 * Generation.

record_vector(N) ->
    Ids = lists:seq(1, N),
    ExpectedRead = 7 * expected(N),
    ExpectedWalk = ExpectedRead + 26 * N,
    Empty = array:new(),
    {I, Filled} = timed(fun() ->
        lists:foldl(fun(Id, A) -> array:set(Id - 1, #bench_record{id = Id, value = 2 * Id}, A) end, Empty, Ids)
    end),
    {R, ExpectedRead} = timed(fun() ->
        lists:foldl(fun(Id, Sum) -> Sum + record_digest(array:get(Id - 1, Filled)) end, 0, Ids)
    end),
    N = array:size(Filled),
    {U, Updated} = timed(fun() ->
        lists:foldl(fun(Id, A) ->
            Row = #bench_record{value = V, generation = G} = array:get(Id - 1, A),
            array:set(Id - 1, Row#bench_record{value = V + 5, generation = G + 1}, A)
        end, Filled, Ids)
    end),
    {T, ExpectedWalk} = timed(fun() ->
        array:foldl(fun(_, Row, Sum) -> Sum + record_digest(Row) end, 0, Updated)
    end),
    N = array:size(Updated),
    lists:foreach(fun(Id) ->
        ExpectedValue = 2 * Id + 5,
        #bench_record{id = Id, value = ExpectedValue, generation = 1} = array:get(Id - 1, Updated)
    end, Ids),
    Reverse = lists:reverse(Ids),
    {D, Final} = timed(fun() -> lists:foldl(fun(Id, A) -> array:resize(Id - 1, A) end, Updated, Reverse) end),
    0 = array:size(Final),
    full(I, R, U, T, D).

keyed_list(N) ->
    Expected = expected(N),
    ExpectedUpdated = Expected + N,
    Ids = lists:seq(N, 1, -1),
    {I, Filled} = timed(fun() -> lists:foldl(fun(K, Acc) -> [{K, K} | Acc] end, [], Ids) end),
    {R, Expected} = timed(fun() ->
        lists:foldl(fun(K, Sum) -> {K, V} = lists:keyfind(K, 1, Filled), Sum + V end, 0, Ids)
    end),
    {U, Updated} = timed(fun() ->
        lists:foldl(fun(K, L) -> lists:keyreplace(K, 1, L, {K, K + 1}) end, Filled, Ids)
    end),
    {T, ExpectedUpdated} = timed(fun() -> lists:foldl(fun({_, V}, Sum) -> Sum + V end, 0, Updated) end),
    {D, []} = timed(fun() -> lists:foldl(fun(K, L) -> lists:keydelete(K, 1, L) end, Updated, Ids) end),
    full(I, R, U, T, D).

hash_map(N) ->
    Expected = expected(N),
    ExpectedUpdated = Expected + N,
    Ids = lists:seq(1, N),
    {I, Filled} = timed(fun() -> lists:foldl(fun(K, M) -> maps:put(K, K, M) end, #{}, Ids) end),
    {R, Expected} = timed(fun() -> lists:foldl(fun(K, Sum) -> Sum + maps:get(K, Filled) end, 0, Ids) end),
    {U, Updated} = timed(fun() -> lists:foldl(fun(K, M) -> maps:update(K, K + 1, M) end, Filled, Ids) end),
    {T, ExpectedUpdated} = timed(fun() -> lists:sum(maps:values(Updated)) end),
    {D, Empty} = timed(fun() -> lists:foldl(fun maps:remove/2, Updated, Ids) end),
    0 = map_size(Empty),
    full(I, R, U, T, D).

set(N, Module) ->
    Expected = expected(N),
    Ids = lists:seq(1, N),
    Empty = Module:new(),
    {I, Filled} = timed(fun() -> lists:foldl(fun Module:add_element/2, Empty, Ids) end),
    {R, N} = timed(fun() ->
        lists:foldl(fun(K, Count) -> case Module:is_element(K, Filled) of
            true -> Count + 1; false -> Count end
        end, 0, Ids)
    end),
    {T, Expected} = timed(fun() -> lists:sum(Module:to_list(Filled)) end),
    {D, Final} = timed(fun() -> lists:foldl(fun Module:del_element/2, Filled, Ids) end),
    0 = Module:size(Final),
    #{insert => I, read => R, traverse => T, delete => D}.

fifo(N) ->
    Expected = expected(N),
    Ids = lists:seq(1, N),
    {I, Queue} = timed(fun() -> lists:foldl(fun queue:in/2, queue:new(), Ids) end),
    {R, N} = timed(fun() ->
        lists:foldl(fun(_, Sum) -> {value, Front} = queue:peek(Queue), Sum + Front end, 0, Ids)
    end),
    {T, Expected} = timed(fun() -> lists:sum(queue:to_list(Queue)) end),
    {D, Expected} = timed(fun() -> drain_queue(N, Queue, 0) end),
    #{insert => I, read => R, traverse => T, delete => D}.

drain_queue(0, Queue, Sum) -> true = queue:is_empty(Queue), Sum;
drain_queue(Left, Queue, Sum) ->
    {{value, V}, Next} = queue:out(Queue),
    drain_queue(Left - 1, Next, Sum + V).

lifo(N) ->
    Expected = expected(N),
    Ids = lists:seq(1, N),
    {I, Stack} = timed(fun() -> lists:foldl(fun(K, L) -> [K | L] end, [], Ids) end),
    {D, Expected} = timed(fun() -> drain_stack(N, Stack, 0) end),
    #{insert => I, delete => D}.

drain_stack(0, [], Sum) -> Sum;
drain_stack(Left, [V | Tail], Sum) -> drain_stack(Left - 1, Tail, Sum + V).

table(N, Type) ->
    Expected = expected(N),
    ExpectedUpdated = Expected + N,
    Ids = lists:seq(1, N),
    Table = ets:new(crud, [Type]),
    try
        {I, ok} = timed(fun() ->
            all(1, N, fun(K) -> true = ets:insert(Table, {<<K:64>>, <<K:64>>}) end)
        end),
        {R, Expected} = timed(fun() ->
            lists:foldl(fun(K, Sum) ->
                <<V:64>> = ets:lookup_element(Table, <<K:64>>, 2), Sum + V
            end, 0, Ids)
        end),
        {U, ok} = timed(fun() ->
            all(1, N, fun(K) -> true = ets:insert(Table, {<<K:64>>, <<(K + 1):64>>}) end)
        end),
        {T, ExpectedUpdated} = timed(fun() -> scan_table(Type, Table) end),
        {D, ok} = timed(fun() ->
            all(1, N, fun(K) -> true = ets:delete(Table, <<K:64>>) end)
        end),
        0 = ets:info(Table, size),
        full(I, R, U, T, D)
    after
        ets:delete(Table)
    end.

scan_table(set, Table) ->
    scan_pages(ets:select(Table, [{{'_', '$1'}, [], ['$1']}], 256), 0);
scan_table(ordered_set, Table) -> scan_ordered(ets:first_lookup(Table), Table, 0).

scan_pages('$end_of_table', Sum) -> Sum;
scan_pages({Values, Continue}, Sum) ->
    Page = lists:foldl(fun(<<V:64>>, Acc) -> Acc + V end, Sum, Values),
    scan_pages(ets:select(Continue), Page).

scan_ordered('$end_of_table', _Table, Sum) -> Sum;
scan_ordered({Key, [{Key, <<V:64>>}]}, Table, Sum) ->
    scan_ordered(ets:next_lookup(Table, Key), Table, Sum + V).

atomic(N) ->
    Expected = expected(N),
    ExpectedUpdated = Expected + N,
    Ids = lists:seq(1, N),
    Counters = atomics:new(N, [{signed, false}]),
    Sum = fun() -> lists:foldl(fun(K, Acc) -> Acc + atomics:get(Counters, K) end, 0, Ids) end,
    {I, ok} = timed(fun() -> all(1, N, fun(K) -> atomics:put(Counters, K, K) end) end),
    {R, Expected} = timed(Sum),
    {U, ok} = timed(fun() -> all(1, N, fun(K) -> atomics:add(Counters, K, 1) end) end),
    {T, ExpectedUpdated} = timed(Sum),
    #{insert => I, read => R, update => U, traverse => T}.

process_dict(N) ->
    Expected = expected(N),
    ExpectedUpdated = Expected + N,
    Ids = lists:seq(1, N),
    {I, ok} = timed(fun() -> all(1, N, fun(K) -> undefined = put(<<K:64>>, <<K:64>>) end) end),
    {R, Expected} = timed(fun() ->
        lists:foldl(fun(K, Sum) -> <<V:64>> = get(<<K:64>>), Sum + V end, 0, Ids)
    end),
    {U, ok} = timed(fun() -> all(1, N, fun(K) -> <<K:64>> = put(<<K:64>>, <<(K + 1):64>>) end) end),
    {T, ExpectedUpdated} = timed(fun() ->
        lists:sum([V || {<<_:64>>, <<V:64>>} <- get()])
    end),
    {D, ok} = timed(fun() -> all(1, N, fun(K) -> <<_:64>> = erase(<<K:64>>) end) end),
    full(I, R, U, T, D).

%% Use the high-resolution clock for individual phases on Windows as well.
timed(Fun) ->
    Start = os:perf_counter(nanosecond),
    Result = Fun(),
    {os:perf_counter(nanosecond) - Start, Result}.
