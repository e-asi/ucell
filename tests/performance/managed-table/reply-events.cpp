// Extract scheduler events for the benchmark's thread IDs, in raw QPC ticks.
#include <windows.h>
#include <evntrace.h>
#include <evntcons.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <unordered_set>

namespace {
const GUID thread_provider =
    {0x3d6fa8d1, 0xfe05, 0x11d0, {0x9d, 0xda, 0, 0xc0, 0x4f, 0xd7, 0xba, 0x7c}};
constexpr BYTE context_switch = 36;
constexpr BYTE ready_thread = 50;

void WINAPI collect(EVENT_RECORD* record) {
    const auto& header = record->EventHeader;
    if (!IsEqualGUID(header.ProviderId, thread_provider)) {
        return;
    }
    const auto& threads = *static_cast<const std::unordered_set<ULONG>*>(record->UserContext);
    const auto* data = static_cast<const BYTE*>(record->UserData);
    const auto tick = header.TimeStamp.QuadPart;
    if (header.EventDescriptor.Opcode == ready_thread && record->UserDataLength >= 4) {
        ULONG target;
        std::memcpy(&target, data, 4);
        if (threads.count(target)) {
            std::printf("ready,%lld,%lu,%lu,%u\n", tick, target, header.ThreadId,
                        unsigned(record->BufferContext.ProcessorNumber));
        }
    }
    if (header.EventDescriptor.Opcode == context_switch && record->UserDataLength >= 15) {
        ULONG next, previous;
        std::memcpy(&next, data, 4);
        std::memcpy(&previous, data + 4, 4);
        if (threads.count(next) || threads.count(previous)) {
            std::printf("switch,%lld,%lu,%lu,%u,%u\n", tick, next, previous,
                        unsigned(record->BufferContext.ProcessorNumber), unsigned(data[14]));
        }
    }
}
}

int wmain(int argc, wchar_t** argv) {
    if (argc < 3) {
        std::fputs("usage: reply-events TRACE.etl TID [TID ...]\n", stderr);
        return 2;
    }
    std::unordered_set<ULONG> threads;
    for (int i = 2; i < argc; ++i) {
        threads.insert(std::wcstoul(argv[i], nullptr, 10));
    }
    EVENT_TRACE_LOGFILEW trace{};
    trace.LogFileName = argv[1];
    trace.ProcessTraceMode = PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    trace.EventRecordCallback = collect;
    trace.Context = &threads;
    auto handle = OpenTraceW(&trace);
    if (handle == INVALID_PROCESSTRACE_HANDLE) {
        std::fprintf(stderr, "OpenTrace failed (%lu)\n", GetLastError());
        return 1;
    }
    std::printf("qpc,%lld\n", trace.LogfileHeader.PerfFreq.QuadPart);
    const auto result = ProcessTrace(&handle, 1, nullptr, nullptr);
    CloseTrace(handle);
    if (result != ERROR_SUCCESS || trace.LogfileHeader.EventsLost || trace.LogfileHeader.BuffersLost) {
        std::fprintf(stderr, "trace processing rc=%lu events_lost=%lu buffers_lost=%lu\n",
                     result, trace.LogfileHeader.EventsLost, trace.LogfileHeader.BuffersLost);
        return 1;
    }
    return 0;
}
