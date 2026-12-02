-module(ets_compare).
-export([main/0]).

main() ->
    try
        [ModeArg, KindArg, CountArg, WorkersArg] = init:get_plain_arguments(),
        Mode = list_to_existing_atom(ModeArg),
        Kind = list_to_existing_atom(KindArg),
        Count = list_to_integer(CountArg),
        Workers = list_to_integer(WorkersArg),
        true = Workers =:= erlang:system_info(schedulers_online),
        Type = case Kind of ordered -> ordered_set; duplicate -> duplicate_bag;
                            typed -> set; _ -> Kind end,
        Options = case Workers of
            1 -> [];
            _ -> [{read_concurrency, true}, {write_concurrency, auto}]
        end,
        bench = ets:new(bench, [Type, public, named_table | Options]),
        T = ets:whereis(bench),
        case Mode of
            hot -> hot_bag(T, Count);
            batch -> batch(T, Count);
            ops -> operations(T, Count);
            _ -> crud(Mode, Kind, T, Count, Workers)
        end,
        true = ets:delete(T),
        erlang:halt(0)
    catch Class:Reason:Stack ->
        io:format(standard_error, "~p:~p ~p~n", [Class, Reason, Stack]),
        erlang:halt(1)
    end.

%% The Windows driver samples the BEAM process, then acknowledges outside timed work.
snapshot(Stage, T) ->
    Bytes = ets:info(T, memory) * erlang:system_info(wordsize),
    io:format("memory ~s ~s ~B~n", [Stage, os:getpid(), Bytes]),
    "ok" = string:trim(io:get_line("")).

emit(Phase, Started, N) ->
    Seconds = (os:perf_counter(nanosecond) - Started) / 1.0e9,
    io:format("~s~n", [json:encode(#{phase => Phase, operations => N, seconds => Seconds,
                                     mops => N / Seconds / 1.0e6})]).

crud(Mode, Kind, T, Count, N) ->
    Actors = [spawn_link(fun() -> actor(Mode, Kind, T) end) || _ <- lists:seq(1, N)],
    Lanes = [{Pid, I * Count div N, (I + 1) * Count div N}
             || {Pid, I} <- lists:zip(Actors, lists:seq(0, N - 1))],
    snapshot("base", T),
    lists:foreach(fun({Op, Phase}) ->
        Parent = self(),
        Ref = make_ref(),
        Started = os:perf_counter(nanosecond),
        [case Mode of
             native -> Pid ! {Parent, Ref, Op, A, B};
             managed -> spawn_link(fun() ->
                 chunks(Pid, Op, A, B),
                 Parent ! Ref
             end)
         end || {Pid, A, B} <- Lanes],
        [receive Ref -> ok end || _ <- Actors],
        emit(Phase, Started, Count),
        Expected = case Op of delete -> 0; _ -> Count end,
        Expected = ets:info(T, size),
        case Op of insert -> snapshot("full", T); _ -> ok end
    end, [{insert, 'Insert'}, {read, 'Read'}, {update, 'Update'},
          {verify, 'Verify'}, {delete, 'Delete'}]).

chunks(_, _, B, B) -> ok;
chunks(Pid, Op, A, B) ->
    End = min(A + 64, B),
    Ref = make_ref(),
    Pid ! {self(), Ref, Op, A, End},
    receive Ref -> chunks(Pid, Op, End, B) end.

actor(Mode, Kind, Table) ->
    receive {From, Ref, Op, A, B} ->
        T = case Mode of managed -> ets:whereis(bench); native -> Table end,
        rows(Kind, Op, Mode, T, A, B),
        From ! Ref,
        actor(Mode, Kind, Table)
    end.

rows(_, _, _, _, B, B) -> ok;
%% Managed Set uses the same exact-width integer read and verification as .cer.
rows(set, Op, managed, T, I, B) ->
    K = <<I:64/big>>,
    case Op of
        insert -> true = ets:insert(T, {K, K});
        read ->
            [{K, <<Word:64/big>>}] = ets:lookup(T, K),
            true = Word =:= I;
        update -> true = ets:insert(T, {K, <<(I + 16777217):64/big>>});
        verify ->
            [{K, <<Word:64/big>>}] = ets:lookup(T, K),
            true = Word =:= I + 16777217;
        delete -> true = ets:delete(T, K)
    end,
    rows(set, Op, managed, T, I + 1, B);
rows(Kind, Op, Mode, T, I, B) ->
    J = case Mode of native -> I bxor 16#ffffffffffffffff;
                     managed -> I + 16777217 end,
    V = case Op of insert -> I; read -> I; _ -> J end,
    case Kind of
        typed -> set_op(T, Op, I, V);
        K when K =:= bag; K =:= duplicate ->
            Group = <<(I div 8):64>>,
            bag_op(T, Op, Group, I, <<V:64>>);
        _ -> set_op(T, Op, <<I:64>>, <<V:64>>)
    end,
    rows(Kind, Op, Mode, T, I + 1, B).

set_op(T, Op, K, V) when Op =:= insert; Op =:= update -> true = ets:insert(T, {K, V});
set_op(T, delete, K, _) -> true = ets:delete(T, K);
set_op(T, _, K, V) -> [{K, V}] = ets:lookup(T, K).

bag_op(T, insert, K, _, V) -> true = ets:insert(T, {K, V});
bag_op(T, delete, K, _, V) -> true = ets:delete_object(T, {K, V});
bag_op(T, update, K, I, V) ->
    true = ets:delete_object(T, {K, <<I:64>>}),
    true = ets:insert(T, {K, V});
bag_op(T, _, K, _, V) -> true = lists:member({K, V}, ets:lookup(T, K)).

hot_bag(T, N) ->
    repeat(N, fun(I) -> true = ets:insert(T, {<<"hot">>, <<I:64>>}) end),
    N = ets:info(T, size),
    Started = os:perf_counter(nanosecond),
    repeat(N, fun(I) -> true = ets:delete_object(T, {<<"hot">>, <<I:64>>}) end),
    emit('Delete', Started, N),
    0 = ets:info(T, size).

repeat(N, Fun) -> repeat(0, N, Fun).
repeat(N, N, _) -> ok;
repeat(I, N, Fun) -> Fun(I), repeat(I + 1, N, Fun).

batch(T, N) ->
    Pid = spawn_link(fun() -> batch_actor(T) end),
    snapshot("base", T),
    Started = os:perf_counter(nanosecond),
    batches(Pid, 0, N),
    emit('Insert', Started, N),
    N = ets:info(T, size),
    [begin K = <<I:64>>, [{K,K}] = ets:lookup(T, K) end || I <- [0, N div 2, N-1]],
    snapshot("full", T),
    true = ets:delete_all_objects(T),
    0 = ets:info(T, size).

batches(_, N, N) -> ok;
batches(Pid, A, N) ->
    End = min(N, A + 256),
    Objects = [begin K = <<I:64>>, {K,K} end || I <- lists:seq(A, End - 1)],
    Pid ! {self(), Objects},
    receive {Pid, ok} -> batches(Pid, End, N) end.

batch_actor(T) ->
    receive {From, Objects} ->
        true = ets:insert(T, Objects),
        From ! {self(), ok},
        batch_actor(T)
    end.

operations(T, N) ->
    true = ets:insert(T, {<<0:64>>, 0}),
    Start1 = os:perf_counter(nanosecond),
    repeat(N, fun(I) ->
        Expected = I + 1,
        Expected = ets:update_counter(T, <<0:64>>, 1)
    end),
    emit('Counter', Start1, N),
    Fill = fun(Tab) ->
        repeat(N, fun(I) -> K = <<I:64>>, true = ets:insert(Tab, {K,K}) end)
    end,
    Fill(T),
    Start2 = os:perf_counter(nanosecond),
    Sum = N * (N - 1) div 2,
    {N, Sum} = scan(ets:select(T, [{'_', [], ['$_']}], 256), 0, 0),
    emit('Scan', Start2, N),
    true = ets:delete_all_objects(T),

    O = ets:new(walk, [ordered_set]),
    Fill(O),
    Start3 = os:perf_counter(nanosecond),
    N = walk(O, ets:first_lookup(O), 0),
    emit('OrderedWalk', Start3, N),
    true = ets:delete(O),

    B = ets:new(grouped, [bag]),
    repeat(N, fun(I) ->
        Object = {<<(I div 8):64>>, <<I:64>>},
        true = ets:insert(B, Object), true = ets:insert(B, Object)
    end),
    N = ets:info(B, size),
    Groups = (N + 7) div 8,
    Start4 = os:perf_counter(nanosecond),
    repeat(Groups, fun(G) ->
        Count = min(8, N - G * 8),
        Count = length(ets:lookup(B, <<G:64>>))
    end),
    emit('BagLookup', Start4, Groups),
    true = ets:delete(B),

    D = ets:new(duplicates, [duplicate_bag]),
    Start5 = os:perf_counter(nanosecond),
    repeat(N, fun(I) -> K = <<(I div 8):64>>, true = ets:insert(D, {K,K}) end),
    N = ets:info(D, size),
    emit('DuplicateInsert', Start5, N),
    repeat(Groups, fun(G) -> K = <<G:64>>, true = ets:delete_object(D, {K,K}) end),
    0 = ets:info(D, size),
    true = ets:delete(D).

scan('$end_of_table', Count, Sum) -> {Count, Sum};
scan({Rows, Cursor}, Count, Sum) ->
    NextSum = lists:foldl(fun({<<I:64>>, <<I:64>>}, Acc) -> Acc + I end, Sum, Rows),
    scan(ets:select(Cursor), Count + length(Rows), NextSum).

walk(_, '$end_of_table', I) -> I;
walk(T, {K, [{K,K}]}, I) ->
    <<I:64>> = K,
    walk(T, ets:next_lookup(T, K), I + 1).
