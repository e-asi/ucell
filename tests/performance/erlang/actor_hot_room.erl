-module(actor_hot_room).
-export([run/4,run_paced/4]).

run(Producers, Messages, Mode, Latency) ->
  0 = Messages rem Producers,
  Parent = self(),
  Room = spawn_opt(fun() -> room(Parent, Producers, 0) end, [{message_queue_data, Mode}]),
  {message_queue_data, Mode} = process_info(Room, message_queue_data),
  Each = Messages div Producers,
  Senders = [spawn(fun() -> sender(Parent, Room, Each) end) || _ <- lists:seq(1, Producers)],
  Start = erlang:monotonic_time(nanosecond),
  lists:foreach(fun(S) -> S ! go end, Senders),
  Probe = case Latency of true -> spawn(fun() -> probe(Parent, Room, []) end); false -> none end,
  lists:foreach(fun(S) -> receive {sent,S} -> ok after 30000 -> error(sender_timeout) end end, Senders),
  Sent = erlang:monotonic_time(nanosecond) - Start,
  lists:foreach(fun(S) -> S ! mark end, Senders),
  receive {done, Messages} -> ok;
          {done, Wrong} -> error({wrong_count, Wrong})
  after 30000 -> error(room_timeout) end,
  Elapsed = erlang:monotonic_time(nanosecond) - Start,
  Samples = case Probe of
       none -> [];
       _ -> Probe ! stop, receive {samples, L} -> L after 30000 -> error(probe_timeout) end
  end,
  Room ! stop,
  SamplesStr=lists:join(",",[integer_to_list(S) || S <- Samples]),
  io:format("{\"runtime\":\"otp\",\"queue\":\"~s\",\"producers\":~p,\"messages\":~p,\"wall_ms\":~.6f,\"sender_ms\":~.6f,\"msgs_per_sec\":~.3f,\"probe_ns\":[~s]}~n",
       [Mode, Producers, Messages, Elapsed/1000000, Sent/1000000, Messages*1000000000/Elapsed, SamplesStr]).

sender(Parent, Room, Count) ->
  receive go -> ok end,
  blast(Room,Count),
  Parent ! {sent,self()},
  receive mark -> Room ! done end.
blast(_,0) -> ok;
blast(Room,N) -> Room ! {push,1}, blast(Room,N-1).
room(Parent,Left,Total) ->
  receive
    {push,V} -> room(Parent,Left,Total+V);
    done when Left=:=1 -> Parent ! {done,Total}, room(Parent,0,Total);
    done when Left>1 -> room(Parent,Left-1,Total);
    {ping,From,Ref} -> From ! {Ref,7}, room(Parent,Left,Total);
    stop -> ok
  end.
probe(Parent,Room,Acc) ->
  receive stop -> Parent ! {samples,lists:reverse(Acc)}
  after 0 ->
    Ref=make_ref(), T=erlang:monotonic_time(nanosecond),
    Room ! {ping,self(),Ref},
    receive {Ref,7} -> ok after 30000 -> error(ping_timeout) end,
    D=erlang:monotonic_time(nanosecond)-T,
    receive stop -> Parent ! {samples,lists:reverse([D|Acc])}
    after 1 -> probe(Parent,Room,[D|Acc]) end
  end.

%% Fixed producer pulse every 5 ms; query latency is measured relative to
%% the planned 2 ms slot, even when a prior response delays submission.
run_paced(Producers, Messages, Mode, Chunk) ->
  Each=Messages div Producers, 0=Each rem Chunk, Ticks=Each div Chunk,
  Parent=self(),
  Room=spawn_opt(fun() -> room(Parent,Producers,0) end,[{message_queue_data,Mode}]),
  Senders=[spawn(fun()->paced_sender(Parent,Room,Chunk,Ticks) end)||_<-lists:seq(1,Producers)],
  Start=erlang:monotonic_time(nanosecond)+30000000,
  Probe=spawn(fun()->Parent!{samples,planned_probe(Room,Start,Start+Ticks*5000000,[])} end),
  lists:foreach(fun(S)->S!{start,Start} end,Senders),
  Late=lists:append([receive {sent,S,L}->L after 30000->error(sender_timeout) end||S<-Senders]),
  Sent=erlang:monotonic_time(nanosecond)-Start,
  lists:foreach(fun(S)->S!mark end,Senders),
  receive {done,Messages}->ok;{done,Wrong}->error({wrong_count,Wrong}) after 30000->error(room_timeout) end,
  Elapsed=erlang:monotonic_time(nanosecond)-Start,
  Samples=receive {samples,L2}->L2 after 30000->error({probe_timeout,Probe}) end,
  Room ! stop,
  io:format("{\"runtime\":\"otp\",\"queue\":\"~s\",\"producers\":~p,\"messages\":~p,\"wall_ms\":~.6f,\"sender_ms\":~.6f,\"msgs_per_sec\":~.3f,\"probe_ns\":[~s],\"pace_late_ns\":[~s]}~n",
    [Mode,Producers,Messages,Elapsed/1000000,Sent/1000000,Messages*1000000000/Elapsed,nums(Samples),nums(Late)]).
nums(L)->lists:join(",",[integer_to_list(N)||N<-L]).
paced_sender(Parent,Room,Chunk,Ticks)->
  receive {start,Start}->
     Late=paced_send(Room,Chunk,Ticks,Start,[]),
     Parent!{sent,self(),Late}
  end,
  receive mark -> Room!done end.
paced_send(_,_,0,_,Acc)->lists:reverse(Acc);
paced_send(Room,Chunk,N,At,Acc)->
  wait_until(At), Late=erlang:monotonic_time(nanosecond)-At,
  blast(Room,Chunk),paced_send(Room,Chunk,N-1,At+5000000,[Late|Acc]).
planned_probe(_,At,End,Acc) when At>=End->lists:reverse(Acc);
planned_probe(Room,At,End,Acc)->
  wait_until(At),Ref=make_ref(),Room!{ping,self(),Ref},
  receive {Ref,7}->ok after 30000->error(ping_timeout) end,
  planned_probe(Room,At+2000000,End,[erlang:monotonic_time(nanosecond)-At|Acc]).
wait_until(At)->
  D=At-erlang:monotonic_time(nanosecond),
  if D=<0->ok; true-> receive after (D+999999) div 1000000->ok end end.
