-module(system_info).
-compile([export_all, nowarn_unused_function, nowarn_unused_vars, nowarn_export_all]).

%% 获取完整的系统信息
get_system_info() ->
    io:format("==========================================~n"),
    io:format("           系统信息报告~n"),
    io:format("==========================================~n"),
    
    get_basic_info(),
    get_memory_info(),
    get_process_info(),
    get_scheduler_info(),
    get_statistics_info(),
    
    io:format("==========================================~n").

%% 获取基本信息
get_basic_info() ->
    io:format("~n[基本信息]~n"),
    io:format("OTP版本: ~p~n", [erlang:system_info(otp_release)]),
    io:format("系统版本: ~p~n", [erlang:system_info(system_version)]),
    io:format("系统架构: ~p~n", [erlang:system_info(system_architecture)]),
    io:format("字大小: ~p 字节~n", [erlang:system_info(wordsize)]),
    io:format("多时间戳计数器支持: ~p~n", [erlang:system_info(multi_time_warp)]),
    io:format("线程支持: ~p~n", [erlang:system_info(threads)]).

%% 获取内存信息
get_memory_info() ->
    io:format("~n[内存信息]~n"),
    Memory = erlang:memory(),
    lists:foreach(fun({Type, Size}) ->
        io:format("~p: ~p 字节 (~p MB)~n", [Type, Size, Size div (1024*1024)])
    end, Memory).

%% 获取进程信息
get_process_info() ->
    io:format("~n[进程信息]~n"),
    io:format("当前进程数: ~p~n", [erlang:system_info(process_count)]),
    io:format("进程数量上限: ~p~n", [erlang:system_info(process_limit)]),
    io:format("端口数量: ~p~n", [erlang:system_info(port_count)]),
    io:format("端口数量上限: ~p~n", [erlang:system_info(port_limit)]),
    io:format("原子数量: ~p~n", [erlang:system_info(atom_count)]),
    io:format("原子数量上限: ~p~n", [erlang:system_info(atom_limit)]),
    io:format("ETS表数量: ~p~n", [erlang:system_info(ets_count)]),
    io:format("ETS表数量上限: ~p~n", [erlang:system_info(ets_limit)]).

%% 获取调度器信息
get_scheduler_info() ->
    io:format("~n[调度器信息]~n"),
    io:format("调度器数量: ~p~n", [erlang:system_info(schedulers)]),
    io:format("在线调度器数量: ~p~n", [erlang:system_info(schedulers_online)]),
    io:format("线程池大小: ~p~n", [erlang:system_info(thread_pool_size)]).

%% 获取统计信息
get_statistics_info() ->
    io:format("~n[统计信息]~n"),
    {ContextSwitches, _} = erlang:statistics(context_switches),
    io:format("上下文切换次数: ~p~n", [ContextSwitches]),
    
    {GCs, WordsReclaimed, _} = erlang:statistics(garbage_collection),
    io:format("垃圾回收次数: ~p~n", [GCs]),
    io:format("回收的字数: ~p~n", [WordsReclaimed]),
    
    {_, RunTime} = erlang:statistics(runtime),
    io:format("运行时间: ~p 毫秒~n", [RunTime]),
    
    {_, WallClockTime} = erlang:statistics(wall_clock),
    io:format("墙上时钟时间: ~p 毫秒~n", [WallClockTime]).