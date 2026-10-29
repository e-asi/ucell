# Timer cancellation and native DLL/SO destructor lock ordering

TimerService now moves cancelled/shutdown callback captures OUT of the
timer state mutex before dropping them. A native callback capture may own
a PinnedCallback/CodeImage and its destructor might re-enter a runtime or
schedule/cancel another timer. Dropping these captures under the service
lock could deadlock and block an upgrade from reclaiming old native code.

Timer IDs now use checked atomic fetch_update, rejecting exhaustion
rather than wrapping and eventually reusing an old cancellation ID.

The worker already executes expired actions outside its state mutex,
and catch_unwind prevents a callback panic from killing the timer thread.
Tests exercise callback-capture drop reentrancy. No tests were executed
during this source-only development stage.
