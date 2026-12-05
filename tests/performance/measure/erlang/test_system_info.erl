-module(test_system_info).
-compile([export_all, nowarn_unused_function, nowarn_unused_vars, nowarn_export_all]).

test() ->
    io:format("获取系统配置信息示例~n"),
    system_info:get_system_info(),
    io:format("测试完成~n").