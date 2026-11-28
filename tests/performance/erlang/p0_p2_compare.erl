-module(p0_p2_compare).
-export([main/0]).

main() ->
    bench_p0_internal_send_burst(8, 20000),
    bench_p0_deep_ref_selective(5000, 2000),
    bench_p2_ets_crash_storm(200),
    bench_p0_million_actors(1000000),
    halt(0).

%% P0-1: Pure in-BEAM process-to-process `!` send burst
sink_loop(Total) ->
    receive
        {push, V} -> sink_loop(Total + V);
        {total, From, Ref} -> From ! {Ref, Total}, ok
    end.

blast_send(_Target, 0) -> ok;
blast_send(Target, N) ->
    Target ! {push, 1},
    blast_send(Target, N - 1).

bench_p0_internal_send_burst(Pairs, PerPair) ->
    TotalMsgs = Pairs * PerPair,
    Sinks = [spawn(fun() -> sink_loop(0) end) || _ <- lists:seq(1, Pairs)],
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Senders = [spawn(fun() ->
        blast_send(S, PerPair),
        Parent ! {sent, self()}
    end) || S <- Sinks],
    lists:foreach(fun(P) -> receive {sent, P} -> ok end end, Senders),
    Sum = lists:sum([begin
        Ref = make_ref(),
        S ! {total, self(), Ref},
        receive {Ref, V} -> V end
    end || S <- Sinks]),
    T1 = erlang:monotonic_time(nanosecond),
    TotalMsgs = Sum,
    WallMs = (T1 - T0) / 1.0e6,
    MsgsPerSec = TotalMsgs / ((T1 - T0) / 1.0e9),
    io:format("{\"runtime\":\"erlang\",\"bench\":\"p0_internal_send_burst\",\"workers\":4,\"pairs\":~p,\"msgs\":~p,\"wall_ms\":~.3f,\"msgs_per_sec\":~.1f}~n",
        [Pairs, TotalMsgs, WallMs, MsgsPerSec]).

%% P0-3: Deep mailbox (5,000 unrelated queued messages) selective receive
%% Note: Passing Ref into a helper prevents the BEAM compiler's local
%% recv_mark/recv_set optimization, reflecting real dynamic Ref receive cost.
receive_dynamic_ref(TargetRef) ->
    receive
        {TargetRef, Val} -> Val
    end.

bench_p0_deep_ref_selective(Depth, Queries) ->
    Self = self(),
    lists:foreach(fun(I) -> Self ! {noise, make_ref(), I} end, lists:seq(1, Depth)),
    T0 = erlang:monotonic_time(nanosecond),
    Lats = [begin
        Ref = make_ref(),
        Self ! {Ref, 999000 + I},
        S0 = erlang:monotonic_time(nanosecond),
        Val = receive_dynamic_ref(Ref),
        Lat = erlang:monotonic_time(nanosecond) - S0,
        true = (Val =:= 999000 + I),
        Lat
    end || I <- lists:seq(0, Queries - 1)],
    T1 = erlang:monotonic_time(nanosecond),
    drain_noise(Depth),
    Sorted = lists:sort(Lats),
    WallMs = (T1 - T0) / 1.0e6,
    OpsPerSec = Queries / ((T1 - T0) / 1.0e9),
    io:format("{\"runtime\":\"erlang\",\"bench\":\"p0_deep_ref_selective\",\"depth\":~p,\"queries\":~p,\"wall_ms\":~.3f,\"ops_per_sec\":~.1f,\"p50_us\":~.3f,\"p95_us\":~.3f,\"p99_us\":~.3f}~n",
        [Depth, Queries, WallMs, OpsPerSec, pct(Sorted, 50), pct(Sorted, 95), pct(Sorted, 99)]).

drain_noise(0) -> ok;
drain_noise(N) ->
    receive {noise, _, _} -> drain_noise(N - 1) end.

%% P2-1: 200 ETS owners create tables + 64 rows and exit while Player ticks run
player_loop(Score) ->
    receive
        {tick, From, Ref, V} ->
            Next = Score + V,
            From ! {Ref, Next},
            player_loop(Next);
        stop -> ok
    end.

bench_p2_ets_crash_storm(Owners) ->
    Player = spawn(fun() -> player_loop(0) end),
    StopRef = atomics:new(1, []),
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Storm = spawn(fun() ->
        lists:foreach(fun(_) ->
            P = spawn(fun() ->
                T = ets:new(tmp, [set, public]),
                lists:foreach(fun(I) -> ets:insert(T, {I, <<"payload-data-0123456789">>}) end, lists:seq(0, 63)),
                receive done -> ok end
            end),
            exit(P, kill)
        end, lists:seq(1, Owners)),
        atomics:put(StopRef, 1, 1),
        Parent ! storm_done
    end),
    _ = Storm,
    Lats = player_tick_loop(Player, StopRef, []),
    receive storm_done -> ok end,
    T1 = erlang:monotonic_time(nanosecond),
    Player ! stop,
    Sorted = lists:sort(Lats),
    io:format("{\"runtime\":\"erlang\",\"bench\":\"p2_table_crash_storm\",\"workers\":4,\"owners_retired\":~p,\"player_ops\":~p,\"wall_ms\":~.3f,\"player_p50_us\":~.3f,\"player_p95_us\":~.3f,\"player_p99_us\":~.3f}~n",
        [Owners, length(Sorted), (T1 - T0) / 1.0e6, pct(Sorted, 50), pct(Sorted, 95), pct(Sorted, 99)]).

player_tick_loop(Player, StopRef, Acc) ->
    case atomics:get(StopRef, 1) of
        0 ->
            S0 = erlang:monotonic_time(nanosecond),
            Ref = make_ref(),
            Player ! {tick, self(), Ref, 1},
            receive {Ref, _} -> ok end,
            Lat = erlang:monotonic_time(nanosecond) - S0,
            player_tick_loop(Player, StopRef, [Lat | Acc]);
        _ -> Acc
    end.

%% P0-2: 1,000,000 Erlang processes spawn + memory + 10k wakeup
idle_loop() ->
    receive
        {set, _V} -> idle_loop();
        {get, From, Ref} -> From ! {Ref, 1}, idle_loop();
        stop -> ok
    end.

spawn_n(0, Acc) -> Acc;
spawn_n(N, Acc) ->
    P = spawn(fun idle_loop/0),
    spawn_n(N - 1, [P | Acc]).

bench_p0_million_actors(Count) ->
    erlang:garbage_collect(),
    TotalBefore = erlang:memory(total),
    T0 = erlang:monotonic_time(nanosecond),
    Pids = spawn_n(Count, []),
    T1 = erlang:monotonic_time(nanosecond),
    TotalAfter = erlang:memory(total),
    Delta = max(0, TotalAfter - TotalBefore),
    Arr = list_to_tuple(Pids),
    WakeCount = 10000,
    Stride = Count div WakeCount,
    TW0 = erlang:monotonic_time(nanosecond),
    lists:foreach(fun(I) ->
        P = element(I * Stride + 1, Arr),
        P ! {set, I}
    end, lists:seq(0, WakeCount - 1)),
    LastP = element((WakeCount - 1) * Stride + 1, Arr),
    Ref = make_ref(),
    LastP ! {get, self(), Ref},
    receive {Ref, _} -> ok end,
    TW1 = erlang:monotonic_time(nanosecond),
    io:format("{\"runtime\":\"erlang\",\"bench\":\"p0_million_actors\",\"actors\":~p,\"wall_ms\":~.3f,\"spawns_per_sec\":~.1f,\"rss_delta_bytes\":~p,\"bytes_per_actor\":~.1f,\"wake_10k_ms\":~.3f}~n",
        [Count, (T1 - T0) / 1.0e6, Count / ((T1 - T0) / 1.0e9), Delta, Delta / Count, (TW1 - TW0) / 1.0e6]),
    lists:foreach(fun(P) -> P ! stop end, Pids).

pct([], _) -> 0.0;
pct(Sorted, P) ->
    Len = length(Sorted),
    Idx = min(Len, max(1, (Len * P + 99) div 100)),
    lists:nth(Idx, Sorted) / 1000.0.
