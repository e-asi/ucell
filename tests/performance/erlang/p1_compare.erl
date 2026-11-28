%% P1 comparisons against the UCell VM.
%%
%% Rules this module follows, because the earlier table did not:
%%   1. Pin the scheduler count to the VM worker count:
%%      `erl +S 4:4 -noshell -pa . -eval "p1_compare:main()."`
%%   2. Report `clock_resolution_ns`. On OTP 17 `monotonic_time(nanosecond)`
%%      is quantised (102400 ns on the reference machine), so a single-tick
%%      "P99" must never be published as a latency measurement. The mean
%%      latency comes from window wall time / completed pings instead.
%%   3. A refc binary (`byte_size > 64`) is passed by reference, so 64 KiB and
%%      256 KiB cost the same per op. `payload_rate_mib_s` is therefore a
%%      payload rate, not a memory bandwidth, and must not be compared with a
%%      copy throughput.
%%   4. Repeat every measurement and publish the median.
-module(p1_compare).
-export([main/0]).

main() ->
    Schedulers = erlang:system_info(schedulers_online),
    io:format(
        "{\"runtime\":\"erlang\",\"context\":\"p1\",\"schedulers\":~p,\"clock_resolution_ns\":~p}~n",
        [Schedulers, clock_resolution()]
    ),
    bench_p1_preemption(Schedulers, 3),
    bench_p1_large_payload(64 * 1024, 4000, 3),
    bench_p1_large_payload(256 * 1024, 2000, 3),
    halt(0).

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

%% P1-1: Heavy CPU-bound processes saturating every scheduler while a short
%% process answers pings. Latency is derived from the window, not from a
%% quantised per-op clock read.
crunch(0, X) -> X;
crunch(I, X) ->
    Next = (((X band 4294967295) * 1664525 + 1013904223) band 16#FFFFFFFFFFFFFFFF) bxor (X bsr 7),
    crunch(I - 1, Next).

heavy_loop(Acc) ->
    receive
        {crunch, From, Ref, Iters, Seed} ->
            X = crunch(Iters, Seed),
            From ! {Ref, X},
            heavy_loop(Acc bxor X);
        stop -> ok
    end.

short_loop(Hits) ->
    receive
        {ping, From, Ref, V} ->
            Next = Hits + 1,
            From ! {Ref, Next + V},
            short_loop(Next);
        stop -> ok
    end.

run_preemption(Workers, WindowMs) ->
    HeavyCount = Workers * 2,
    Heavies = [spawn(fun() -> heavy_loop(0) end) || _ <- lists:seq(1, HeavyCount)],
    Short = spawn(fun() -> short_loop(0) end),
    StopRef = atomics:new(1, []),
    LongCounter = atomics:new(1, []),
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Drivers = [spawn(fun() ->
        heavy_driver(H, Idx + 37, StopRef, LongCounter),
        Parent ! {driver_done, self()}
    end) || {Idx, H} <- lists:zip(lists:seq(0, HeavyCount - 1), Heavies)],
    timer:sleep(100),
    ProbeEnd = erlang:monotonic_time(nanosecond) + WindowMs * 1000000,
    {Pings, LatSum, LatMax, Lats} = probe_short(Short, ProbeEnd, 1, 0, 0, 0, []),
    atomics:put(StopRef, 1, 1),
    lists:foreach(fun(D) -> receive {driver_done, D} -> ok end end, Drivers),
    T1 = erlang:monotonic_time(nanosecond),
    lists:foreach(fun(H) -> H ! stop end, Heavies),
    Short ! stop,
    LongOps = atomics:get(LongCounter, 1),
    ObservedNs = T1 - T0,
    #{long_ops => LongOps, long_ops_per_sec => LongOps / (ObservedNs / 1.0e9),
      pings => Pings, lat_sum => LatSum, lat_max => LatMax, lats => Lats,
      observed_ns => ObservedNs}.

bench_p1_preemption(Workers, Reps) ->
    Samples = [run_preemption(Workers, 1200) || _ <- lists:seq(1, Reps)],
    LongOps = median([maps:get(long_ops, S) || S <- Samples]),
    LongRate = median([maps:get(long_ops_per_sec, S) || S <- Samples]),
    Pings = median([maps:get(pings, S) || S <- Samples]),
    LatSum = lists:sum([maps:get(lat_sum, S) || S <- Samples]),
    LatCount = lists:sum([maps:get(pings, S) || S <- Samples]),
    LatMax = lists:max([maps:get(lat_max, S) || S <- Samples]),
    Lats = lists:sort([L || S <- Samples, L <- maps:get(lats, S)]),
    Observed = median([maps:get(observed_ns, S) || S <- Samples]),
    io:format(
        "{\"runtime\":\"erlang\",\"bench\":\"p1_preemption_p99\",\"workers\":~p,"
        "\"long_ops\":~p,\"long_ops_per_sec\":~.1f,\"short_samples\":~p,"
        "\"short_mean_us\":~.3f,\"short_max_us\":~.3f,\"short_p50_us\":~.3f,"
        "\"short_p95_us\":~.3f,\"short_p99_us\":~.3f,\"window_ms\":~.3f}~n",
        [Workers, LongOps, LongRate, Pings,
         LatSum / 1000.0 / max(1, LatCount), LatMax / 1000.0,
         pct(Lats, 50), pct(Lats, 95), pct(Lats, 99), Observed / 1.0e6]
    ).

heavy_driver(H, Seed, StopRef, Counter) ->
    case atomics:get(StopRef, 1) of
        0 ->
            Ref = make_ref(),
            H ! {crunch, self(), Ref, 8192, Seed},
            receive {Ref, _} -> ok end,
            atomics:add(Counter, 1, 1),
            heavy_driver(H, Seed + 1, StopRef, Counter);
        _ -> ok
    end.

probe_short(Short, EndNs, Seq, Count, Sum, Max, Acc) ->
    case erlang:monotonic_time(nanosecond) < EndNs of
        true ->
            S0 = erlang:monotonic_time(nanosecond),
            Ref = make_ref(),
            Short ! {ping, self(), Ref, Seq},
            receive {Ref, _} -> ok end,
            Lat = erlang:monotonic_time(nanosecond) - S0,
            timer:sleep(2),
            probe_short(Short, EndNs, Seq + 1, Count + 1, Sum + Lat, max(Max, Lat), [Lat | Acc]);
        false -> {Count, Sum, Max, Acc}
    end.

%% P1-2: High-frequency large payload (64 KiB & 256 KiB binary) handoff.
%% `byte_size(Buf) > 64` makes both sizes refc binaries, so the handoff is O(1)
%% in the payload and the measured cost is the round trip.
recv_bin_loop(Bytes) ->
    receive
        {ingest, From, Ref, Buf} ->
            N = byte_size(Buf),
            Res = N + binary:first(Buf) + binary:last(Buf),
            From ! {Ref, Res},
            recv_bin_loop(Bytes + N);
        stop -> ok
    end.

relay_loop(_Target, _Buf, 0, Acc) -> Acc;
relay_loop(Target, Buf, N, Acc) ->
    Ref = make_ref(),
    Target ! {ingest, self(), Ref, Buf},
    Val = receive {Ref, V} -> V end,
    relay_loop(Target, Buf, N - 1, Acc + Val).

run_large_payload(PayloadBytes, Iters) ->
    Pairs = 4,
    PerPair = Iters div Pairs,
    Receivers = [spawn(fun() -> recv_bin_loop(0) end) || _ <- lists:seq(1, Pairs)],
    Buf = binary:copy(<<16#A5>>, PayloadBytes),
    MemBefore = erlang:memory(total),
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Relays = [spawn(fun() ->
        Sum = relay_loop(R, Buf, PerPair, 0),
        Parent ! {relay_done, self(), Sum}
    end) || R <- Receivers],
    Expected = PerPair * (PayloadBytes + 16#A5 + 16#A5),
    lists:foreach(fun(P) -> receive {relay_done, P, Expected} -> ok; {relay_done, P, Other} -> error({relay_total_mismatch, Other}) after 30000 -> error(relay_timeout) end end, Relays),
    T1 = erlang:monotonic_time(nanosecond),
    MemAfter = erlang:memory(total),
    lists:foreach(fun(R) -> R ! stop end, Receivers),
    #{wall_ns => T1 - T0, ops => Pairs * PerPair,
      mem_delta => max(0, MemAfter - MemBefore)}.

bench_p1_large_payload(PayloadBytes, Iters, Reps) ->
    Samples = [run_large_payload(PayloadBytes, Iters) || _ <- lists:seq(1, Reps)],
    Wall = median([maps:get(wall_ns, S) || S <- Samples]),
    Ops = median([maps:get(ops, S) || S <- Samples]),
    Mem = median([maps:get(mem_delta, S) || S <- Samples]),
    WallSec = Wall / 1.0e9,
    io:format(
        "{\"runtime\":\"erlang\",\"bench\":\"p1_large_payload_~pk\",\"payload_bytes\":~p,"
        "\"ops\":~p,\"reps\":~p,\"wall_ms\":~.3f,\"ops_per_sec\":~.1f,"
        "\"aggregate_us_per_completed_op\":~.3f,\"payload_rate_mib_s\":~.1f,"
        "\"beam_memory_delta_bytes\":~p}~n",
        [PayloadBytes div 1024, PayloadBytes, Ops, Reps, WallSec * 1000.0,
         Ops / WallSec, WallSec * 1.0e6 / Ops,
         (Ops * PayloadBytes) / (1024.0 * 1024.0) / WallSec, Mem]
    ).

median([]) -> 0;
median(Values) ->
    Sorted = lists:sort(Values),
    lists:nth((length(Sorted) + 1) div 2, Sorted).

pct([], _) -> 0.0;
pct(Sorted, P) ->
    Len = length(Sorted),
    Idx = min(Len, max(1, (Len * P + 99) div 100)),
    lists:nth(Idx, Sorted) / 1000.0.
