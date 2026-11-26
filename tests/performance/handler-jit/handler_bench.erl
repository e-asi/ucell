%% Run with +S W:W. The short Actor receives messages independently of the long Actors.
%% Each reply carries server-side timestamps; the client separately records wall latency.
-module(handler_bench).
-export([main/0]).

now_ns() -> os:perf_counter(nanosecond).

%% Keep the default workload tail-recursive. work/3 is also the independent reply oracle.
work(0, _, Sum) -> Sum;
work(N, X, Sum) ->
    Y = (X * 48271 + 1) rem 65521,
    V = case Y rem 4 of 0 -> Y; 1 -> Y + 1; 2 -> Y div 3; _ -> Y + 7 end,
    work(N - 1, Y, Sum + V).

-ifdef(YIELD_EVERY_8).
%% Insert one explicit yield between consecutive eight-iteration chunks, 1023 per long call.
cooperate(0, _, Sum) -> Sum;
cooperate(N, X, Sum) ->
    K = min(8, N),
    {Y, Total} = chunk(K, X, Sum),
    case N - K of
        0 -> Total;
        Left -> erlang:yield(), cooperate(Left, Y, Total)
    end.
chunk(0, X, Sum) -> {X, Sum};
chunk(K, X, Sum) ->
    Y = (X * 48271 + 1) rem 65521,
    V = case Y rem 4 of 0 -> Y; 1 -> Y + 1; 2 -> Y div 3; _ -> Y + 7 end,
    chunk(K - 1, Y, Sum + V).
-define(PAYLOAD(N,S), cooperate(N,S,0)).
-else.
-define(PAYLOAD(N,S), work(N,S,0)).
-endif.

actor(Count) ->
    receive
        {call, From, I, N, Seed, Sent} ->
            T = now_ns(),
            V = ?PAYLOAD(N,Seed),
            E = now_ns(),
            From ! {reply, I, V, T, E, Sent},
            actor(Count + 1);
        stop -> ok
    end.

send_long(P, I) -> P ! {call, self(), I, 8192, 37 + I rem 23, 0}.

%% Refill the four outstanding calls, check every reply and count completions in [Start,End).
pump(P, I, Pending, C, Start, End, Answers, Main, Id) ->
    receive
        {reply, J, V, _, Done, _} ->
            V = element(J rem 23 + 1, Answers),
            Count = case Done >= Start andalso Done < End of true -> C+1; false -> C end,
            case now_ns() < End of
                true -> send_long(P, I), pump(P,I+1,Pending,Count,Start,End,Answers,Main,Id);
                false when Pending > 1 -> pump(P,I,Pending-1,Count,Start,End,Answers,Main,Id);
                false -> Main ! {count,Id,Count}
            end
    end.

%% Receive replies concurrently with the open-loop sender and drain outstanding short replies.
collect(S, Short, K) ->
    receive
        {reply,I,V,T,E,Sent} ->
            V = work(8,37+I rem 23,0),
            ok = gen_tcp:send(S,io_lib:format("R ~B ~B ~B ~B~n",[I,T-Sent,E-Sent,V])),
            collect(S,Short,K+1);
        {finish,Main,K} -> Main ! collected;
        {finish,Main,N} -> last(S,Short,K,N,Main)
    end.
last(_, _, N, N, Main) -> Main ! collected;
last(S, Pid, K, N, Main) ->
    receive
        {reply,I,V,T,E,Sent} ->
            V = work(8,37+I rem 23,0),
            ok = gen_tcp:send(S,io_lib:format("R ~B ~B ~B ~B~n",[I,T-Sent,E-Sent,V])),
            last(S,Pid,K+1,N,Main)
    end.
read(S, P, Col, N) ->
    {ok, Line} = gen_tcp:recv(S,0,30000),
    case string:trim(Line) of
        "END" -> Col ! {finish,self(),N}, receive collected -> ok end;
        Text ->
            I = list_to_integer(Text),
            Seed = 37 + I rem 23,
            P ! {call,Col,I,8,Seed,now_ns()},
            read(S,P,Col,N+1)
    end.

main() ->
    [B] = init:get_plain_arguments(), Bg = list_to_integer(B), Self = self(),
    Short = spawn_link(fun() -> actor(0) end),
    Ps = [spawn_link(fun() -> actor(0) end) || _ <- lists:seq(1,Bg)],
    Answers = list_to_tuple([work(8192,S,0) || S <- lists:seq(37,59)]),
    lists:foreach(fun(P) ->
        P ! {call,Self,0,8192,37,0},
        receive {reply,0,V,_,_,_} -> V=element(1,Answers) end
    end, [Short|Ps]),
    {ok,L} = gen_tcp:listen(0,[{ip,{127,0,0,1}},{active,false},{packet,line},{nodelay,true},{reuseaddr,true}]),
    {ok,Port} = inet:port(L), io:format("~B~n",[Port]),
    {ok,S} = gen_tcp:accept(L), {ok,"GO\n"} = gen_tcp:recv(S,0),
    Start = now_ns() + 300000000, End = Start + 1400000000,
    lists:foreach(fun({P,Id}) ->
        spawn_link(fun() ->
            lists:foreach(fun(J) -> send_long(P,J) end,lists:seq(0,3)),
            pump(P,4,4,0,Start,End,Answers,Self,Id)
        end)
    end, lists:zip(Ps,lists:seq(1,Bg))),
    Col = spawn_link(fun() -> collect(S,Short,0) end),
    ok = gen_tcp:send(S,"OK\n"), read(S,Short,Col,0),
    lists:foreach(fun(_) ->
        receive {count,I,C} -> ok=gen_tcp:send(S,io_lib:format("C ~B ~B~n",[I-1,C])) end
    end, Ps),
    ok = gen_tcp:send(S,"DONE\n"), gen_tcp:close(S), halt(0).
