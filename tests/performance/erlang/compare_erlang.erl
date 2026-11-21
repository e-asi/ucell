-module(compare_erlang).
-export([local/0,tcp_server/2,counter/1,remote/0]).

counter(Total)->
    receive
        {call,From,Ref,Value}->
            Next=Total+Value,From!{reply,Ref,Next},counter(Next);
        stop->ok
    end.

option(Key,Default)->
    case lists:dropwhile(fun(X)->X=/=Key end,init:get_plain_arguments()) of
        [_,Value|_]->list_to_integer(Value);
        _->Default
    end.

phase(Pid,Milliseconds,Expected)->
    Until=os:perf_counter(nanosecond)+Milliseconds*1000000,
    phase_loop(Pid,Until,Expected,0,[]).
phase_loop(Pid,Until,Expected,Count,Samples)->
    case os:perf_counter(nanosecond)<Until of
        false->{Expected,Count,Samples};
        true->
            Ref=make_ref(),Start=os:perf_counter(nanosecond),
            Pid!{call,self(),Ref,1},
            Next=Expected+1,
            receive {reply,Ref,Next}->ok after 10000->error(reply_timeout) end,
            Elapsed=os:perf_counter(nanosecond)-Start,
            phase_loop(Pid,Until,Next,Count+1,[Elapsed|Samples])
    end.

quantile(Sorted,Count,Percent)->
    lists:nth(max(1,(Count*Percent+99)div 100),Sorted)/1000.

trial(Pid,Kind,Trial)->
    {Expected,_,_}=phase(Pid,option("--warmup-ms",300),0),
    Start=os:perf_counter(nanosecond),
    {_,Count,Samples}=phase(Pid,option("--duration-ms",2000),Expected),
    Seconds=(os:perf_counter(nanosecond)-Start)/1000000000,
    Sorted=lists:sort(Samples),
    io:format("{\"kind\":\"actor\",\"language\":\"erlang\",\"case\":\"~s\",\"trial\":~B,\"window\":1,\"completed\":~B,\"wall_seconds\":~.6f,\"rpc_per_second\":~.3f,\"p50_us\":~.3f,\"p95_us\":~.3f,\"p99_us\":~.3f,\"otp\":\"~s\",\"emu\":\"~s\"}~n",
        [Kind,Trial,Count,Seconds,Count/Seconds,quantile(Sorted,Count,50),
         quantile(Sorted,Count,95),quantile(Sorted,Count,99),
         erlang:system_info(otp_release),erlang:system_info(emu_flavor)]).

local()->
    lists:foreach(fun(Trial)->
        Pid=spawn_link(?MODULE,counter,[0]),
        trial(Pid,"local-process",Trial),Pid!stop
    end,lists:seq(1,option("--trials",3))),
    halt(0).

%% Business messages use ordinary Erlang distribution. standard_io is only
%% the peer's administrative boot/stop channel and is outside timed phases.
remote()->
    BeamDir=filename:dirname(code:which(?MODULE)),
    {ok,Peer,Node}=peer:start_link(#{name=>peer:random_name("ucell_compare"),
        host=>"127.0.0.1",longnames=>true,
        connection=>standard_io,args=>["-setcookie","ucell_comparison_only","-pa",BeamDir],
        wait_boot=>20000}),
    try
        true=net_kernel:connect_node(Node),
        lists:foreach(fun(Trial)->
            Pid=spawn_link(Node,?MODULE,counter,[0]),
            trial(Pid,"remote-distribution",Trial),Pid!stop
        end,lists:seq(1,option("--trials",3)))
    after peer:stop(Peer) end,
    halt(0).

key()->binary:copy(<<81>>,32).
decode(Payload,false)->Payload;
decode(Packet,true) when byte_size(Packet)>=32->
    Size=byte_size(Packet)-32,
    <<Payload:Size/binary,Tag:32/binary>>=Packet,
    Expected=crypto:mac(hmac,sha256,key(),[<<(byte_size(Packet)):32/big>>,Payload]),
    true=crypto:hash_equals(Expected,Tag),Payload.
encode(Payload,false)->[<<(byte_size(Payload)):32/big>>,Payload];
encode(Payload,true)->
    Header = <<(byte_size(Payload)+32):32/big>>,
    [Header,Payload,crypto:mac(hmac,sha256,key(),[Header,Payload])].

frames(<<Length:32/big,Rest/binary>>,Batch,Mac,Out,Count)
        when byte_size(Rest)>=Length,Count<Batch->
    true=(Length>=8 andalso Length=<1024*1024),
    <<Packet:Length/binary,Tail/binary>>=Rest,
    Payload=decode(Packet,Mac),
    frames(Tail,Batch,Mac,[encode(Payload,Mac)|Out],Count+1);
frames(Rest,_,_,Out,_)->{lists:reverse(Out),Rest}.

echo(Socket,Buffer,Batch,Mac)->
    {Out,Rest}=frames(Buffer,Batch,Mac,[],0),
    case Out of
        []->
            case gen_tcp:recv(Socket,0,10000) of
                {ok,Data}->echo(Socket,<<Rest/binary,Data/binary>>,Batch,Mac);
                {error,closed}->ok;
                Other->error(Other)
            end;
        _->ok=gen_tcp:send(Socket,Out),echo(Socket,Rest,Batch,Mac)
    end.

acceptor(Listen,Batch,Mac)->
    case gen_tcp:accept(Listen) of
        {ok,Socket}->
            Worker=spawn(fun()->receive {socket,S}->echo(S,<<>>,Batch,Mac) end end),
            ok=gen_tcp:controlling_process(Socket,Worker),Worker!{socket,Socket},
            acceptor(Listen,Batch,Mac);
        {error,closed}->ok
    end.

tcp_server(Batch,Mac)->
    {ok,_}=application:ensure_all_started(crypto),
    {ok,Listen}=gen_tcp:listen(0,[binary,{packet,raw},{active,false},
        {nodelay,true},{reuseaddr,true},{buffer,65536},{ip,{127,0,0,1}}]),
    {ok,{_,Port}}=inet:sockname(Listen),
    io:format("PORT ~B~n",[Port]),
    spawn_link(fun()->acceptor(Listen,Batch,Mac) end),
    _=io:get_line(""),gen_tcp:close(Listen),halt(0).
