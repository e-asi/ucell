-module(scale_compare).
-export([main/0]).

main() ->
    bench_spawn_100k(100000),
    bench_concurrent("scalar_u64", 16, 3000,
        fun() -> counter_loop(0) end,
        fun(I) -> (I rem 7) + 1 end),
    Bin4k = binary:copy(<<16#5A>>, 4096),
    bench_concurrent("binary_4k", 16, 2000,
        fun() -> bin_loop() end,
        fun(_) -> Bin4k end),
    Vec64 = lists:seq(0, 63),
    bench_concurrent("struct_vec64", 16, 1500,
        fun() -> packet_loop() end,
        fun(I) -> {packet, I, Vec64} end),
    Map16 = maps:from_list([{list_to_binary("k" ++ integer_to_list(K)), K * 3 + 1} || K <- lists:seq(0, 15)]),
    bench_concurrent("map_16", 16, 1500,
        fun() -> map_loop() end,
        fun(_) -> Map16 end),
    bench_ets_leaderboard(8, 2000),
    halt(0).

idle_loop() ->
    receive
        stop -> ok
    end.

bench_spawn_100k(Count) ->
    erlang:garbage_collect(),
    MemBefore = erlang:memory(processes),
    TotalBefore = erlang:memory(total),
    T0 = erlang:monotonic_time(nanosecond),
    Pids = spawn_n(Count, []),
    T1 = erlang:monotonic_time(nanosecond),
    MemAfter = erlang:memory(processes),
    TotalAfter = erlang:memory(total),
    DeltaProc = max(0, MemAfter - MemBefore),
    DeltaTotal = max(0, TotalAfter - TotalBefore),
    WallMs = (T1 - T0) / 1.0e6,
    SpawnsPerSec = Count / ((T1 - T0) / 1.0e9),
    BytesPerProc = DeltaProc / Count,
    BytesPerTotal = DeltaTotal / Count,
    io:format("{\"runtime\":\"erlang\",\"bench\":\"spawn_100k\",\"actors\":~p,\"wall_ms\":~.3f,\"spawns_per_sec\":~.1f,\"proc_mem_delta_bytes\":~p,\"total_mem_delta_bytes\":~p,\"bytes_per_actor\":~.1f,\"total_bytes_per_actor\":~.1f}~n",
        [Count, WallMs, SpawnsPerSec, DeltaProc, DeltaTotal, BytesPerProc, BytesPerTotal]),
    lists:foreach(fun(P) -> P ! stop end, Pids).

spawn_n(0, Acc) -> Acc;
spawn_n(N, Acc) ->
    P = spawn(fun idle_loop/0),
    spawn_n(N - 1, [P | Acc]).

counter_loop(Total) ->
    receive
        {call, From, Ref, V} ->
            Next = Total + V,
            From ! {Ref, Next},
            counter_loop(Next);
        stop -> ok
    end.

bin_loop() ->
    receive
        {call, From, Ref, B} ->
            Res = byte_size(B) + binary:first(B) + binary:last(B),
            From ! {Ref, Res},
            bin_loop();
        stop -> ok
    end.

packet_loop() ->
    receive
        {call, From, Ref, {packet, Id, Items}} ->
            Res = Id + lists:sum(Items),
            From ! {Ref, Res},
            packet_loop();
        stop -> ok
    end.

map_loop() ->
    receive
        {call, From, Ref, M} ->
            Res = maps:get(<<"k0">>, M, 0) + maps:get(<<"k5">>, M, 0) + maps:get(<<"k10">>, M, 0) + maps:get(<<"k15">>, M, 0),
            From ! {Ref, Res},
            map_loop();
        stop -> ok
    end.

call_proc(Pid, Arg) ->
    Ref = make_ref(),
    Pid ! {call, self(), Ref, Arg},
    receive {Ref, Val} -> Val end.

bench_concurrent(Name, ActorCount, CallsPerActor, SpawnFun, MakeArg) ->
    Actors = [spawn(SpawnFun) || _ <- lists:seq(1, ActorCount)],
    lists:foreach(fun(A) -> _ = call_proc(A, MakeArg(0)) end, Actors),
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Workers = [spawn(fun() ->
        Lats = [begin
            S0 = erlang:monotonic_time(nanosecond),
            _ = call_proc(A, MakeArg(Idx * CallsPerActor + I)),
            erlang:monotonic_time(nanosecond) - S0
        end || I <- lists:seq(0, CallsPerActor - 1)],
        Parent ! {done, self(), Lats}
    end) || {Idx, A} <- lists:zip(lists:seq(0, ActorCount - 1), Actors)],
    AllLats = lists:append([receive {done, W, L} -> L end || W <- Workers]),
    T1 = erlang:monotonic_time(nanosecond),
    lists:foreach(fun(A) -> A ! stop end, Actors),
    Sorted = lists:sort(AllLats),
    Ops = ActorCount * CallsPerActor,
    WallMs = (T1 - T0) / 1.0e6,
    OpsPerSec = Ops / ((T1 - T0) / 1.0e9),
    io:format("{\"runtime\":\"erlang\",\"bench\":\"~s\",\"workers\":4,\"actors\":~p,\"ops\":~p,\"wall_ms\":~.3f,\"ops_per_sec\":~.1f,\"p50_us\":~.3f,\"p95_us\":~.3f,\"p99_us\":~.3f}~n",
        [Name, ActorCount, Ops, WallMs, OpsPerSec, pct(Sorted, 50), pct(Sorted, 95), pct(Sorted, 99)]).

bench_ets_leaderboard(Players, CallsPerPlayer) ->
    Tab = ets:new(leaderboard, [set, public, {read_concurrency, true}]),
    ets:insert(Tab, {1, <<"init">>}),
    StopRef = atomics:new(1, []),
    Writer = spawn(fun() -> ets_writer(Tab, StopRef, 0) end),
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Readers = [spawn(fun() ->
        Lats = [begin
            S0 = erlang:monotonic_time(nanosecond),
            [{1, Bytes}] = ets:lookup(Tab, 1),
            _ = byte_size(Bytes),
            erlang:monotonic_time(nanosecond) - S0
        end || _ <- lists:seq(1, CallsPerPlayer)],
        Parent ! {done, self(), Lats}
    end) || _ <- lists:seq(1, Players)],
    AllLats = lists:append([receive {done, R, L} -> L end || R <- Readers]),
    T1 = erlang:monotonic_time(nanosecond),
    atomics:put(StopRef, 1, 1),
    Writer ! stop,
    ets:delete(Tab),
    Sorted = lists:sort(AllLats),
    Ops = Players * CallsPerPlayer,
    WallMs = (T1 - T0) / 1.0e6,
    OpsPerSec = Ops / ((T1 - T0) / 1.0e9),
    io:format("{\"runtime\":\"erlang\",\"bench\":\"table_leaderboard\",\"workers\":4,\"actors\":~p,\"ops\":~p,\"wall_ms\":~.3f,\"ops_per_sec\":~.1f,\"p50_us\":~.3f,\"p95_us\":~.3f,\"p99_us\":~.3f}~n",
        [Players + 1, Ops, WallMs, OpsPerSec, pct(Sorted, 50), pct(Sorted, 95), pct(Sorted, 99)]).

ets_writer(Tab, StopRef, Round) ->
    case atomics:get(StopRef, 1) of
        0 ->
            Snap = binary:copy(<<(Round rem 251)>>, 1024),
            ets:insert(Tab, {1, Snap}),
            ets_writer(Tab, StopRef, Round + 1);
        _ -> ok
    end.

pct(Sorted, P) ->
    Len = length(Sorted),
    Idx = min(Len, max(1, (Len * P + 99) div 100)),
    lists:nth(Idx, Sorted) / 1000.0.
