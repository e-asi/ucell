-module(test_crash).
-compile([export_all, nowarn_unused_function, nowarn_unused_vars, nowarn_export_all]).

test() ->
    io:format("Testing utTc:tmc with testCrash function~n"),
    % 测试进程崩溃处理
    utTc:tmc(5, 1, utTc, testCrash, []),
    io:format("Test completed~n").