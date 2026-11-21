-module(hosted_bench).
-export([main/0]).

work(0, _, Sum) -> Sum;
work(N, X, Sum) ->
    Next = (X * 48271 + 1) rem 65521,
    Added = case Next rem 4 of
        0 -> Next;
        1 -> Next + 1;
        2 -> Next div 3;
        _ -> Next + 7
    end,
    work(N - 1, Next, Sum + Added).

actor(Completed) ->
    receive
        {work, From, Ref, N, Seed} ->
            From ! {Ref, work(N, Seed, 0)},
            actor(Completed + 1);
        {completed, From, Ref} ->
            From ! {Ref, Completed},
            actor(Completed);
        stop -> ok
    end.

request(Pid, N, Answers, I) ->
    Index = I rem tuple_size(Answers),
    Ref = make_ref(),
    Start = erlang:monotonic_time(nanosecond),
    Pid ! {work, self(), Ref, N, 37 + Index},
    Expected = element(Index + 1, Answers),
    receive
        {Ref, Expected} -> erlang:monotonic_time(nanosecond) - Start;
        {Ref, Other} -> error({unexpected_reply, Expected, Other, N})
    after 10000 -> error(timeout)
    end.

main() ->
    [NArg, CountArg] = init:get_plain_arguments(),
    N = list_to_integer(NArg),
    Count = list_to_integer(CountArg),
    Answers = list_to_tuple([work(N, Seed, 0) || Seed <- lists:seq(37, 59)]),
    Pid = spawn(fun() -> actor(0) end),
    lists:foreach(fun(I) -> request(Pid, N, Answers, I) end, lists:seq(0, 31)),
    Start = erlang:monotonic_time(nanosecond),
    Latencies = [request(Pid, N, Answers, I) || I <- lists:seq(0, Count - 1)],
    Wall = erlang:monotonic_time(nanosecond) - Start,
    Ref = make_ref(),
    Pid ! {completed, self(), Ref},
    Completed = Count + 32,
    receive {Ref, Completed} -> ok after 10000 -> error(state_mismatch) end,
    Pid ! stop,
    Sorted = lists:sort(Latencies),
    P = fun(Percent) -> lists:nth((Percent * Count + 99) div 100, Sorted) / 1000 end,
    io:format("erlang_actor,~B,~B,~.3f,~.3f,~.3f,~.3f~n",
              [N, Count, Count * 1000000000 / Wall, P(50), P(95), P(99)]),
    halt().
