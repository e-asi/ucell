-module(tcGL).

-behavior(gen_server).
-compile([export_all]).

%% 三目元算符
-define(CASE(Cond, Then, That), case Cond of true -> Then; _ -> That end).
-define(CASE(Expr, Expect, Then, ExprRet, That), case Expr of Expect -> Then; ExprRet -> That end).

%% IF-DO表达式
-define(IF(IFTure, DoThat), (IFTure) andalso (DoThat)).

%% EXPORT API
-export([
	start/0
]).

-export([init/1, handle_call/3, handle_cast/2, handle_info/2, terminate/2, code_change/3]).
-define(SERVER, ?MODULE).
-record(state, {}).

-define(ERR, io:format).

test_lock() ->
	eGLock:lockApply(rand:uniform(1000000), fun ?MODULE:test/0, []),
	eGLock:lockApply([rand:uniform(1000000), rand:uniform(1000000), rand:uniform(1000000)], fun ?MODULE:test/0, []),
	test_lock().

ttt(Key) ->
	eGLock:tryLock(Key),
	eGLock:releaseLock(Key).

tcall(IsFile)  ->
	talllock(IsFile),
	tallsrv(IsFile).

talllock(IsFile) ->
	ttt(1),
	{{Y, M, D}, {H, Mi, _}} = calendar:local_time(),
	FileName = lists:flatten(io_lib:format("tcGL_lcok_~4..0B~2..0B~2..0B_~2..0B~2..0B.txt", [Y, M, D, H, Mi])),
	IsFile andalso utTc:toFile(FileName),
	tlock(),

	[
		begin
			tlock(ProCnt)
		end || ProCnt <-  [2, 4, 8, 16, 32, 64, 128, 256, 512, 1024]
	],
	IsFile andalso utTc:toShell(),
	ok.

tallsrv(IsFile) ->
	ensure_server_started(),
	{{Y, M, D}, {H, Mi, _}} = calendar:local_time(),
	FileName = lists:flatten(io_lib:format("tcGL_srv_~4..0B~2..0B~2..0B_~2..0B~2..0B.txt", [Y, M, D, H, Mi])),
	IsFile andalso utTc:toFile(FileName),
	tsrv(),
	[
		begin
			tsrv(ProCnt)
		end || ProCnt <-  [2, 4, 8, 16, 32, 64, 128, 256, 512, 1024]
	],
	IsFile andalso utTc:toShell(),
	ok.

tlock() ->
	io:format("~n========== eGLock lock tests ==========~n"),
	utTc:tc(10000, tcGL, ttt, [1]),
	utTc:tc(10000, tcGL, ttt2, []),
	utTc:tc(10000, tcGL, ttt4, []),
	utTc:tc(10000, tcGL, ttt8, []),
	utTc:tc(10000, tcGL, ttt16, []),
	utTc:tc(10000, tcGL, ttt32, []),
	utTc:tc(10000, tcGL, ttt64, []),
	ok.

tsrv() ->
	io:format("~n========== gen_server serialize tests ==========~n"),
	utTc:tc(10000, tcGL, ttsrv, [1]),
	utTc:tc(10000, tcGL, ttsrv2, []),
	utTc:tc(10000, tcGL, ttsrv4, []),
	utTc:tc(10000, tcGL, ttsrv8, []),
	utTc:tc(10000, tcGL, ttsrv16, []),
	utTc:tc(10000, tcGL, ttsrv32, []),
	utTc:tc(10000, tcGL, ttsrv64, []),
	ok.

tlock(ProCnt) ->
	io:format("~n========== eGLock lock tests ProcCnt=~p ==========~n", [ProCnt]),
	utTc:tc(ProCnt, 10000, tcGL, ttt, [1]),
	utTc:tc(ProCnt, 10000, tcGL, ttt2, []),
	utTc:tc(ProCnt, 10000, tcGL, ttt4, []),
	utTc:tc(ProCnt, 10000, tcGL, ttt8, []),
	utTc:tc(ProCnt, 10000, tcGL, ttt16, []),
	utTc:tc(ProCnt, 10000, tcGL, ttt32, []),
	utTc:tc(ProCnt, 10000, tcGL, ttt64, []),
	ok.

tsrv(ProCnt) ->
	io:format("~n========== gen_server serialize tests ProcCnt=~p ==========~n", [ProCnt]),
	utTc:tc(ProCnt, 10000, tcGL, ttsrv, [1]),
	utTc:tc(ProCnt, 10000, tcGL, ttsrv2, []),
	utTc:tc(ProCnt, 10000, tcGL, ttsrv4, []),
	utTc:tc(ProCnt, 10000, tcGL, ttsrv8, []),
	utTc:tc(ProCnt, 10000, tcGL, ttsrv16, []),
	utTc:tc(ProCnt, 10000, tcGL, ttsrv32, []),
	utTc:tc(ProCnt, 10000, tcGL, ttsrv64, []),
	ok.

lock() -> eGLock:lockApply(erlang:unique_integer(), fun ?MODULE:test/0, []).
lock(Args1, Args2) -> eGLock:lockApply(erlang:unique_integer(), fun test/2, [Args1, Args2]).

test() -> ok.
test(Args1, Args2) -> {ok, Args1, Args2}.

call() -> gen_server:call(tcGL, erlang:unique_integer()).

tadd2() ->
	Key = erlang:phash2(self(), 150),
	tadd2(Key).
tadd2(Key) ->
	gen_server:call(tcGL, {tadd, Key, erlang:phash2(self(), 100)}).

crole(RoleId) ->
	eGLock:txn({role, RoleId}, fun(Args, DdData) ->
		io:format("IMY*********** ~p ~p~n", [DdData, Args]),
		[{RoleIdx, RoleInfo}] = DdData,
		case RoleInfo of
			undefined ->
				{alterTab, ooo, [{RoleIdx, {RoleId, {1, role_info}}}]};
			_ ->
				throw(has_role)
		end
	end, [{RoleId, xxx}]).

cbuild_db([_RoleId, _Points, BuildId] = Args, DbData) ->
	io:format("IMY*********** ~p ~p~n", [DbData, Args]),
	[{_RoleIdx, RoleInfo} | PointDbs] = DbData,
	?IF(RoleInfo == undefined, throw(no_role)),
	%% 检查点位是否有建筑
	NewPoints = [?CASE(PointState, undefined, {PointIdx, {element(2, PointIdx), RoleInfo, BuildId}}, Thing, throw({point_has_thing, PointIdx, Thing})) || {PointIdx, PointState} <- PointDbs],
	io:format("IMY*********** ~p ~n", [NewPoints]),
	{alterTab, ok, NewPoints}.

cbuild(RoleId, Points, BuildId) ->
	PointsDb = [{point, OnePoint} || OnePoint <- Points],
	eGLock:txn([{role, RoleId}] ++ PointsDb, fun tcGL:cbuild_db/2, [RoleId, Points, BuildId]).

tadd() ->
	Key = erlang:phash2(self(), 150),
	eGLock:txn({monster, Key, {Key, #{}}}, fun(_Args, DdData) ->
		[{MonsterIdx, {_, Monster}}] = DdData,
		Index = erlang:phash2(self(), 100),
		CurV = maps:get(Index, Monster, 0),
		{alterTab, ooo, [{MonsterIdx, {Key, Monster#{Index => CurV + 1}}}]}
	end, []).

tadd(Key) ->
	eGLock:txn({monster, Key, {Key, #{}}}, fun(_Args, DdData) ->
		% [{MonsterIdx, {_, Monster}}] = DdData,
		% Index = erlang:phash2(self(), 100),
		% CurV = maps:get(Index, Monster, 0),
		% {alterTab, ooo, [{MonsterIdx, {Key, Monster#{Index => CurV + 1}}}]}
	ok
	end, []).

ttts(Keys) ->
	eGLock:tryLock(Keys),
	eGLock:releaseLock(Keys).

ttt2() ->
	Keys = [1, 2],
	eGLock:tryLock(Keys),
	eGLock:releaseLock(Keys).

ttt4() ->
	Keys = [1, 2, 3, 4],
	eGLock:tryLock(Keys),
	eGLock:releaseLock(Keys).

ttt8() ->
	Keys = [1, 2, 3, 4, 5, 6, 7, 8],
	eGLock:tryLock(Keys),
	eGLock:releaseLock(Keys).

ttt16() ->
	Keys = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
	eGLock:tryLock(Keys),
	eGLock:releaseLock(Keys).

ttt32() ->
	Keys = [
		1, 2, 3, 4, 5, 6, 7, 8,
		9, 10, 11, 12, 13, 14, 15, 16,
		17, 18, 19, 20, 21, 22, 23, 24,
		25, 26, 27, 28, 29, 30, 31, 32
	],
	eGLock:tryLock(Keys),
	eGLock:releaseLock(Keys).

ttt64() ->
	Keys = [
		1, 2, 3, 4, 5, 6, 7, 8,
		9, 10, 11, 12, 13, 14, 15, 16,
		17, 18, 19, 20, 21, 22, 23, 24,
		25, 26, 27, 28, 29, 30, 31, 32,
		33, 34, 35, 36, 37, 38, 39, 40,
		41, 42, 43, 44, 45, 46, 47, 48,
		49, 50, 51, 52, 53, 54, 55, 56,
		57, 58, 59, 60, 61, 62, 63, 64
	],
	eGLock:tryLock(Keys),
	eGLock:releaseLock(Keys).

ttsrv(Key) ->
	gen_server:call(?SERVER, {ttsrv, Key}, infinity).

ttsrv2() ->
	Keys = [1, 2],
	gen_server:call(?SERVER, {ttsrv, Keys}, infinity).

ttsrv4() ->
	Keys = [1, 2, 3, 4],
	gen_server:call(?SERVER, {ttsrv, Keys}, infinity).

ttsrv8() ->
	Keys = [1, 2, 3, 4, 5, 6, 7, 8],
	gen_server:call(?SERVER, {ttsrv, Keys}, infinity).

ttsrv16() ->
	Keys = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
	gen_server:call(?SERVER, {ttsrv, Keys}, infinity).

ttsrv32() ->
	Keys = [
		1, 2, 3, 4, 5, 6, 7, 8,
		9, 10, 11, 12, 13, 14, 15, 16,
		17, 18, 19, 20, 21, 22, 23, 24,
		25, 26, 27, 28, 29, 30, 31, 32
	],
	gen_server:call(?SERVER, {ttsrv, Keys}, infinity).

ttsrv64() ->
	Keys = [
		1, 2, 3, 4, 5, 6, 7, 8,
		9, 10, 11, 12, 13, 14, 15, 16,
		17, 18, 19, 20, 21, 22, 23, 24,
		25, 26, 27, 28, 29, 30, 31, 32,
		33, 34, 35, 36, 37, 38, 39, 40,
		41, 42, 43, 44, 45, 46, 47, 48,
		49, 50, 51, 52, 53, 54, 55, 56,
		57, 58, 59, 60, 61, 62, 63, 64
	],
	gen_server:call(?SERVER, {ttsrv, Keys}, infinity).

%% ********************************************  API *******************************************************************
start() ->
	gen_server:start({local, ?SERVER}, ?MODULE, [], []).

%% ********************************************  callback **************************************************************
init(_Args) ->
	ets:new(role, [public, named_table]),
	ets:new(point, [public, named_table]),
	ets:new(alliance, [public, named_table]),
	ets:new(monster, [public, named_table]),
	ets:new(resource, [public, named_table]),
	ets:new(build, [public, named_table]),
	{ok, #state{}}.

handle_call({tadd, Key, Index}, _FROM, State) ->
	case ets:lookup(monster, Key) of
		[] ->
			ets:insert(monster, {Key, #{Index => 1}});
		[{_, Monster}] ->
			CurV = maps:get(Index, Monster, 0),
			ets:insert(monster, {Key, Monster#{Index => CurV + 1}})
	end,
	{reply, ok, State};
handle_call({ttsrv, _Keys}, _FROM, State) ->
	{reply, ok, State};
handle_call(_Msg, _FROM, State) ->
	test(),
	{reply, ok, State}.

%% 默认匹配
handle_cast(_Msg, State) ->
	{noreply, State}.

handle_info(_Msg, State) ->
	{noreply, State}.

terminate(_Reason, _State) ->
	ok.

code_change(_OldVsn, State, _Extra) ->
	{ok, State}.

%% ****************************************************** logic ********************************************************

%% =====================
%% Comprehensive Tests
%% =====================

-define(DEFAULT_KEYS, 1000).
-define(DEFAULT_CONCURRENCY, 8).
-define(LOCK_SLOTS, 2097152).

run_all_tests() ->
	ensure_server_started(),
	Tests = [
		{single_lock, fun test_single_lock/0},
		{batch_lock_dedup, fun test_batch_lock_dedup/0},
		%% lockGet coverage
		{lock_get_noneTab, fun test_lockGet_noneTab/0},
		{lock_get_ets, fun test_lockGet_ets/0},
		%% lockApply coverage
		{lock_apply_throw, fun test_lockApply_throw/0},
		{get_lock_pid, fun test_getLockPid_api/0},
		{lock_apply_single, fun test_lockApply_single/0},
		{lock_apply_batch, fun test_lockApply_batch/0},
		%% txn coverage
		{txn_single, fun test_txn_single/0},
		{txn_multi, fun test_txn_multi/0},
		{txn_flow, fun test_txn_flow/0},
		{dead_pid_cleanup, fun test_dead_pid_cleanup/0},
		{concurrency_stress, fun test_concurrency_stress/0}
	],
	Results = [run_one(Name, Fun) || {Name, Fun} <- Tests],
	io:format("~n=== eGLock Test Summary ===~n"),
	[io:format("~p -> ~p~n", [Name, Res]) || {Name, Res} <- Results],
	io:format("============================~n"),
	{ok, Results}.

run_one(Name, Fun) ->
	{TimeUs, Res} = timer:tc(fun() -> safe_call(Fun) end),
	{Name, {Res, TimeUs div 1000}}.

safe_call(Fun) ->
	try Fun() of
		all_ok -> ok;
		ok -> ok;
		Other -> Other
	catch C:R -> {error, {C, R}} end.

ensure_server_started() ->
	case whereis(?SERVER) of
		undefined -> start();
		_ -> ok
	end.

mk_key(Tag) -> {Tag, erlang:unique_integer([monotonic, positive]), make_ref()}.

%% ---- Test: Single Lock ----
test_single_lock() ->
	Key = mk_key(single_lock),
	%% Acquire
	ok = case eGLock:tryLock(Key, 50) of
		true -> ok;
		lockTimeout -> {error, cannot_lock_initial}
	end,
	%% Owner check
	{_, Pid} = eGLock:getLockPid(Key),
	ok = case Pid =:= self() of true -> ok; _ -> {error, wrong_owner} end,
	%% Contention from another process should timeout
	Parent = self(),
	_ = spawn(fun() -> Parent ! {contend, eGLock:tryLock(Key, 10)} end),
	Res = receive {contend, R} -> R after 100 -> timeout end,
	ok = case Res of lockTimeout -> ok; _ -> {error, contention_should_timeout} end,
	%% Release and ensure others can acquire
	eGLock:releaseLock(Key),
	_ = spawn(fun() -> Parent ! {post_release, eGLock:tryLock(Key, 50), eGLock:releaseLock(Key)} end),
	Res2 = receive {post_release, R2, _} -> R2 after 100 -> timeout end,
	ok = case Res2 of true -> ok; _ -> {error, post_release_should_succeed} end,
	all_ok.

%% ---- Test: Batch Lock with Duplicates ----
test_batch_lock_dedup() ->
	K1 = mk_key(batch1), K2 = mk_key(batch2), K3 = mk_key(batch3),
	Keys = [K2, K1, K2, K3, K1],
	ok = case eGLock:tryLock(Keys, 100) of
		true -> ok;
		lockTimeout -> {error, batch_lock_failed}
	end,
	%% Owner check for uniques
	Uniques = lists:usort(Keys),
	Owners = [eGLock:getLockPid(K) || K <- Uniques],
	ok = case lists:all(fun({_Key, P}) -> P =:= self() end, Owners) of true -> ok; _ -> {error, wrong_owner_batch} end,
	eGLock:releaseLock(Keys),
	all_ok.

%% ---- Test: getLockPid API ----
test_getLockPid_api() ->
	K1 = mk_key(getpid_single),
	true = eGLock:tryLock(K1, 50),
	{K1, P1} = eGLock:getLockPid(K1),
	ok = case P1 =:= self() of true -> ok; _ -> {error, getpid_single_wrong} end,
	eGLock:releaseLock(K1),
	Keys = [mk_key(getpid_batch1), mk_key(getpid_batch2)],
	true = eGLock:tryLock(Keys, 50),
	Pairs = eGLock:getLockPid(Keys),
	ok = case lists:all(fun({_, Pid}) -> Pid =:= self() end, Pairs) of true -> ok; _ -> {error, getpid_list_wrong} end,
	eGLock:releaseLock(Keys),
	all_ok.

%% ---- Test: lockApply ensures release ----
test_lockApply_single() ->
	K = mk_key(lockapply_single),
	ok = eGLock:lockApply(K, fun() -> ok end, []),
	%% After lockApply, lock must be released
	ok = case eGLock:tryLock(K, 50) of
		true -> eGLock:releaseLock(K), ok;
		lockTimeout -> {error, lock_not_released_single}
	end,
	all_ok.

test_lockApply_batch() ->
	Keys = [mk_key(lockapply_b1), mk_key(lockapply_b2), mk_key(lockapply_b1)],
	ok = eGLock:lockApply(Keys, fun() -> ok end, []),
	ok = case eGLock:tryLock(Keys, 50) of
		true -> eGLock:releaseLock(Keys), ok;
		lockTimeout -> {error, lock_not_released_batch}
	end,
	all_ok.

%% ---- Test: lockApply with throw ----
test_lockApply_throw() ->
	K = mk_key(lockapply_throw),
	Ret = eGLock:lockApply(K, fun() -> throw({oops, K}) end, []),
	ok = case Ret of {oops, K} -> ok; _ -> {error, lockapply_throw_ret_wrong} end,
	ok = case eGLock:tryLock(K, 50) of
		true -> eGLock:releaseLock(K), ok;
		lockTimeout -> {error, lockapply_throw_not_released}
	end,
	all_ok.

%% ---- Test: txn flow using tcGL helpers ----
test_txn_flow() ->
	RoleId = mk_key(role),
	[P1, P2] = Points = [mk_key(point1), mk_key(point2)],
	BuildId = mk_key(build),
	%% Ensure role creation path
	ok = try crole(RoleId) of
		_ -> ok
	catch _:has_role -> ok end,
	%% Build on points
	ok = cbuild(RoleId, Points, BuildId),
	%% Verify ETS writes occurred
	ok = case [ets:lookup(point, P) || P <- Points] of
		[[{P1, {RoleId, {1, role_info}}, BuildId}], [{P2, {RoleId, {1, role_info}}, BuildId}]] -> ok;
		Other -> {error, {txn_points_not_written, Other}}
	end,
	all_ok.

%% ---- Test: txn single (ETS) ----
test_txn_single() ->
	K = mk_key(txn_single),
	Fun = fun(_Args, _EtsVals) -> {alterTab, ok, [{{resource, K}, {K, 777}}]} end,
	Ret = eGLock:txn({resource, K}, Fun, []),
	ok = case Ret of ok -> ok; _ -> {error, txn_single_ret_wrong} end,
	ok = case ets:lookup(resource, K) of
		[{K, 777}] -> ok;
		Other -> {error, {txn_single_write_wrong, Other}}
	end,
	all_ok.

%% ---- Test: txn multi (ETS) ----
test_txn_multi() ->
	K1 = mk_key(txn_multi1), K2 = mk_key(txn_multi2),
	Fun = fun(_Args, _EtsVals) -> {alterTab, ok, [{{resource, K1}, {K1, 1}}, {{resource, K2}, {K2, 2}}]} end,
	Ret = eGLock:txn([{resource, K1}, {resource, K2}], Fun, []),
	ok = case Ret of ok -> ok; _ -> {error, txn_multi_ret_wrong} end,
	ok = case {ets:lookup(resource, K1), ets:lookup(resource, K2)} of
		{[{K1, 1}], [{K2, 2}]} -> ok;
		Other -> {error, {txn_multi_write_wrong, Other}}
	end,
	all_ok.

%% ---- Test: dead owner cleanup (using ca variant) ----
test_dead_pid_cleanup() ->
	K = mk_key(dead_pid),
	KeyIx = erlang:phash2(K, ?LOCK_SLOTS),
	Mon = erlang:monitor(process, spawn(fun() -> true = eNifLock:tryLock(KeyIx) end)),
	ok = receive {'DOWN', Mon, process, _, _} -> ok after 200 -> {error, holder_not_dead} end,
	ok = case eGLock:tryLock(K, 100) of
		true -> eGLock:releaseLock(K), ok;
		lockTimeout -> {error, dead_pid_cleanup_failed}
	end,
	all_ok.

%% ---- Test: lockGet noneTab + DefValue/DefFun ----
test_lockGet_noneTab() ->
	K = mk_key(lockget_none),
	[{_K1, V1}] = eGLock:lockGet({noneTab, K}),
	ok = case V1 of undefined -> ok; _ -> {error, lockget_none_wrong} end,
	[{_K2, V2}] = eGLock:lockGet({noneTab, K, 42}),
	ok = case V2 of 42 -> ok; _ -> {error, lockget_def_int_wrong} end,
	[{_K3, V3}] = eGLock:lockGet({noneTab, K, {fun lists:sum/1, [[1, 2, 3]]}}),
	ok = case V3 of 6 -> ok; _ -> {error, lockget_def_fun_wrong} end,
	all_ok.

%% ---- Test: lockGet ETS table ----
test_lockGet_ets() ->
	K = mk_key(lockget_ets),
	ets:insert(resource, {K, foo}),
	[{_K1, V1}] = eGLock:lockGet({resource, K}),
	ok = case V1 of {K, foo} -> ok; _ -> {error, lockget_ets_wrong} end,
	all_ok.

%% ---- Test: concurrency stress (short) ----
test_concurrency_stress() ->
	Concurrency = ?DEFAULT_CONCURRENCY,
	ItersPer = 300,
	Key = mk_key(concurrency_counter),
	Parent = self(),
	Workers = [spawn(fun() ->
		lists:foreach(fun(I) ->
			ok = eGLock:txn({resource, Key, {Key, 0}}, fun(_Args, [{{resource, CounterKey}, {CounterKey, Value}}]) ->
				{alterTab, ok, [{{resource, CounterKey}, {CounterKey, Value + 1}}]}
			end, [], 50)
		end, lists:seq(1, ItersPer)),
		Parent ! {done, self()}
	end) || _ <- lists:seq(1, Concurrency)],
	WorkerResults = [receive {done, _} -> ok after 5000 -> timeout end || _ <- Workers],
	ok = case lists:all(fun(Result) -> Result =:= ok end, WorkerResults) of true -> ok; _ -> {error, {worker_timeout, WorkerResults}} end,
	Expected = Concurrency * ItersPer,
	ok = case ets:lookup(resource, Key) of
		[{Key, Expected}] -> ok;
		Other -> {error, {counter_mismatch, Expected, Other}}
	end,
	all_ok.