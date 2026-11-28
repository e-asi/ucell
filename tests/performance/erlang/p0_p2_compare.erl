%% P0/P2 comparisons against the UCell VM.
%%
%% Rules this module follows, because the earlier table did not:
%%   1. Pin the scheduler count to the VM worker count. OTP defaults to one
%%      scheduler per core, so an unpinned run compares 32 schedulers against
%%      4 workers. Use `erl +S 4:4 -noshell -pa . -eval "p0_p2_compare:main()."`.
%%   2. Repeat every measurement and publish the median, never a single run.
%%   3. Publish the clock resolution next to latency percentiles. On OTP 17
%%      `monotonic_time(nanosecond)` can be quantised far above 1 ns, which
%%      turns a "P99" into a single tick count.
%%   4. Publish the send phase separately (`send_ms`) so it can be compared
%%      with the VM's `senders_ms`, not only with total wall time.
-module(p0_p2_compare).
-export([main/0]).

main() ->
    Schedulers = erlang:system_info(schedulers_online),
    io:format(
        "{\"runtime\":\"erlang\",\"context\":\"p0_p2\",\"schedulers\":~p,\"clock_resolution_ns\":~p}~n",
        [Schedulers, clock_resolution()]
    ),
    bench_p0_internal_send_burst(8, 20000, 5),
    bench_p0_deep_ref_selective(5000, 2000, 5),
    bench_p2_ets_crash_storm(200, 3),
    bench_p0_million_actors(1000000),
    halt(0).

%% Smallest non-zero step the monotonic clock can report.
clock_resolution() ->
    lists:foldl(
        fun(_, Acc) ->
            T0 = erlang:monotonic_time(nanosecond),
            T1 = wait_tick(T0),
            min(Acc, T1 - T0)
        end,
        1 bsl 40,
        lists:seq(1, 2000)
    ).

wait_tick(T0) ->
    case erlang:monotonic_time(nanosecond) of
        T0 -> wait_tick(T0);
        T1 -> T1
    end.

%% P0-1: Pure in-BEAM process-to-process `!` send burst.
%% The sender is timed on its own, mirroring the VM's `senders_ms`.
sink_loop(Total) ->
    receive
        {push, V} -> sink_loop(Total + V);
        {total, From, Ref} -> From ! {Ref, Total}, ok
    end.

blast_send(_Target, 0) -> ok;
blast_send(Target, N) ->
    Target ! {push, 1},
    blast_send(Target, N - 1).

run_send_burst(Pairs, PerPair) ->
    Sinks = [spawn(fun() -> sink_loop(0) end) || _ <- lists:seq(1, Pairs)],
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Senders = [spawn(fun() ->
        S0 = erlang:monotonic_time(nanosecond),
        blast_send(S, PerPair),
        S1 = erlang:monotonic_time(nanosecond),
        Parent ! {sent, self(), S1 - S0}
    end) || S <- Sinks],
    SendNs = lists:max([receive {sent, P, D} -> D end || P <- Senders]),
    Sum = lists:sum([begin
        Ref = make_ref(),
        S ! {total, self(), Ref},
        receive {Ref, V} -> V end
    end || S <- Sinks]),
    T2 = erlang:monotonic_time(nanosecond),
    Total = Pairs * PerPair,
    Total = Sum,
    #{wall_ns => T2 - T0, send_ns => SendNs}.

bench_p0_internal_send_burst(Pairs, PerPair, Reps) ->
    Samples = [run_send_burst(Pairs, PerPair) || _ <- lists:seq(1, Reps)],
    Wall = median([maps:get(wall_ns, S) || S <- Samples]),
    Send = median([maps:get(send_ns, S) || S <- Samples]),
    Total = Pairs * PerPair,
    io:format(
        "{\"runtime\":\"erlang\",\"bench\":\"p0_internal_send_burst\",\"pairs\":~p,"
        "\"per_pair\":~p,\"msgs\":~p,\"reps\":~p,\"wall_ms\":~.3f,\"send_ms\":~.3f,"
        "\"per_send_ns\":~.1f,\"msgs_per_sec\":~.1f}~n",
        [Pairs, PerPair, Total, Reps, Wall / 1.0e6, Send / 1.0e6, Send / PerPair,
         Total / (Wall / 1.0e9)]
    ).

%% P0-3: Deep mailbox (5,000 unrelated queued messages) selective receive.
%% Passing the Ref through a helper defeats the compiler's recv_mark/recv_set
%% optimisation so the dynamic-Ref cost is what gets measured.
receive_dynamic_ref(TargetRef) ->
    receive
        {TargetRef, Val} -> Val
    end.

run_deep_ref_selective(Depth, Queries) ->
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
    #{wall_ns => T1 - T0, lats => Lats}.

bench_p0_deep_ref_selective(Depth, Queries, Reps) ->
    Samples = [run_deep_ref_selective(Depth, Queries) || _ <- lists:seq(1, Reps)],
    Wall = median([maps:get(wall_ns, S) || S <- Samples]),
    Lats = lists:sort([L || S <- Samples, L <- maps:get(lats, S)]),
    io:format(
        "{\"runtime\":\"erlang\",\"bench\":\"p0_deep_ref_selective\",\"depth\":~p,"
        "\"queries\":~p,\"reps\":~p,\"wall_ms\":~.3f,\"ops_per_sec\":~.1f,"
        "\"p50_us\":~.3f,\"p95_us\":~.3f,\"p99_us\":~.3f}~n",
        [Depth, Queries, Reps, Wall / 1.0e6, Queries / (Wall / 1.0e9),
         pct(Lats, 50), pct(Lats, 95), pct(Lats, 99)]
    ).

drain_noise(0) -> ok;
drain_noise(N) ->
    receive {noise, _, _} -> drain_noise(N - 1) end.

%% P2-1: 200 ETS owners create a table + 64 rows and are killed while the
%% player keeps ticking. ETS is the closest BEAM analogue of the VM table.
player_loop(Score) ->
    receive
        {tick, From, Ref, V} ->
            Next = Score + V,
            From ! {Ref, Next},
            player_loop(Next);
        stop -> ok
    end.

run_ets_crash_storm(Owners) ->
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
    #{wall_ns => T1 - T0, lats => Lats}.

bench_p2_ets_crash_storm(Owners, Reps) ->
    Samples = [run_ets_crash_storm(Owners) || _ <- lists:seq(1, Reps)],
    Wall = median([maps:get(wall_ns, S) || S <- Samples]),
    Lats = lists:sort([L || S <- Samples, L <- maps:get(lats, S)]),
    io:format(
        "{\"runtime\":\"erlang\",\"bench\":\"p2_table_crash_storm\",\"owners_retired\":~p,"
        "\"reps\":~p,\"player_ops\":~p,\"wall_ms\":~.3f,\"player_p50_us\":~.3f,"
        "\"player_p95_us\":~.3f,\"player_p99_us\":~.3f}~n",
        [Owners, Reps, length(Lats), Wall / 1.0e6, pct(Lats, 50), pct(Lats, 95), pct(Lats, 99)]
    ).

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

%% P0-2: 1,000,000 processes.
%% `erlang:memory(total)` is the emulator's own allocation total, not process
%% RSS, so it must never be compared against an OS RSS delta without a note.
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
    io:format(
        "{\"runtime\":\"erlang\",\"bench\":\"p0_million_actors\",\"actors\":~p,"
        "\"wall_ms\":~.3f,\"spawns_per_sec\":~.1f,\"beam_memory_delta_bytes\":~p,"
        "\"bytes_per_actor\":~.1f,\"wake_10k_ms\":~.3f}~n",
        [Count, (T1 - T0) / 1.0e6, Count / ((T1 - T0) / 1.0e9), Delta,
         Delta / Count, (TW1 - TW0) / 1.0e6]
    ),
    lists:foreach(fun(P) -> P ! stop end, Pids).

median([]) -> 0;
median(Values) ->
    Sorted = lists:sort(Values),
    lists:nth((length(Sorted) + 1) div 2, Sorted).

pct([], _) -> 0.0;
pct(Sorted, P) ->
    Len = length(Sorted),
    Idx = min(Len, max(1, (Len * P + 99) div 100)),
    lists:nth(Idx, Sorted) / 1000.0.
