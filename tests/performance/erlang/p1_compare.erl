-module(p1_compare).
-export([main/0]).

main() ->
    bench_p1_preemption_p99(4),
    bench_p1_large_payload(64 * 1024, 4000),
    bench_p1_large_payload(256 * 1024, 2000),
    halt(0).

%% P1-1: Heavy CPU-bound processes saturating 4 schedulers while Short process handles pings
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

bench_p1_preemption_p99(Workers) ->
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
    ProbeEnd = erlang:monotonic_time(nanosecond) + 1200000000,
    Lats = probe_short(Short, ProbeEnd, 1, []),
    atomics:put(StopRef, 1, 1),
    lists:foreach(fun(D) -> receive {driver_done, D} -> ok end end, Drivers),
    T1 = erlang:monotonic_time(nanosecond),
    lists:foreach(fun(H) -> H ! stop end, Heavies),
    Short ! stop,
    LongOps = atomics:get(LongCounter, 1),
    Sorted = lists:sort(Lats),
    io:format("{\"runtime\":\"erlang\",\"bench\":\"p1_preemption_p99\",\"workers\":~p,\"long_ops\":~p,\"long_ops_per_sec\":~.1f,\"short_samples\":~p,\"short_p50_us\":~.3f,\"short_p95_us\":~.3f,\"short_p99_us\":~.3f}~n",
        [Workers, LongOps, LongOps / ((T1 - T0) / 1.0e9), length(Sorted), pct(Sorted, 50), pct(Sorted, 95), pct(Sorted, 99)]).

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

probe_short(Short, EndNs, Seq, Acc) ->
    case erlang:monotonic_time(nanosecond) < EndNs of
        true ->
            S0 = erlang:monotonic_time(nanosecond),
            Ref = make_ref(),
            Short ! {ping, self(), Ref, Seq},
            receive {Ref, _} -> ok end,
            Lat = erlang:monotonic_time(nanosecond) - S0,
            timer:sleep(2),
            probe_short(Short, EndNs, Seq + 1, [Lat | Acc]);
        false -> Acc
    end.

%% P1-2: High-frequency large payload (64 KiB & 256 KiB Binary) cross-process handoff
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

bench_p1_large_payload(PayloadBytes, Iters) ->
    Pairs = 4,
    PerPair = Iters div Pairs,
    Receivers = [spawn(fun() -> recv_bin_loop(0) end) || _ <- lists:seq(1, Pairs)],
    Buf = binary:copy(<<16#A5>>, PayloadBytes),
    MemBefore = erlang:memory(total),
    Parent = self(),
    T0 = erlang:monotonic_time(nanosecond),
    Relays = [spawn(fun() ->
        _ = relay_loop(R, Buf, PerPair, 0),
        Parent ! {relay_done, self()}
    end) || R <- Receivers],
    lists:foreach(fun(P) -> receive {relay_done, P} -> ok end end, Relays),
    T1 = erlang:monotonic_time(nanosecond),
    MemAfter = erlang:memory(total),
    lists:foreach(fun(R) -> R ! stop end, Receivers),
    TotalOps = Pairs * PerPair,
    WallSec = (T1 - T0) / 1.0e9,
    MbPerSec = (TotalOps * PayloadBytes) / (1024.0 * 1024.0) / WallSec,
    io:format("{\"runtime\":\"erlang\",\"bench\":\"p1_large_payload_~pk\",\"workers\":4,\"payload_bytes\":~p,\"ops\":~p,\"wall_ms\":~.3f,\"ops_per_sec\":~.1f,\"mb_per_sec\":~.1f,\"rss_delta_bytes\":~p}~n",
        [PayloadBytes div 1024, PayloadBytes, TotalOps, WallSec * 1000.0, TotalOps / WallSec, MbPerSec, max(0, MemAfter - MemBefore)]).

pct([], _) -> 0.0;
pct(Sorted, P) ->
    Len = length(Sorted),
    Idx = min(Len, max(1, (Len * P + 99) div 100)),
    lists:nth(Idx, Sorted) / 1000.0.
